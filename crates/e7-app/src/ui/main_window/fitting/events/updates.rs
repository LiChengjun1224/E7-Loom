use super::*;

impl ShopBotApp {
    pub(super) fn on_failed(&mut self, job: Job) -> Task<Message> {
        let state = &mut self.fitting;
        // 这里只处理工作线程异常。普通业务错误由对应完成事件处理。
        match job {
            Job::Load => state.loading = false,
            Job::Catalog => state.checking = false,
            Job::CheckApp => state.app_checking = false,
            Job::Download => state.cancel_update(),
            Job::Source(request) => {
                if request != state.request {
                    return Task::none();
                }
                state.opening = false;
                state.polling = false;
            }
            Job::Solve(revision) => {
                state.running = false;
                state.batch.pending_single_undo = None;
                state.status.clear();
                if revision != state.revision {
                    return Task::none();
                }
            }
            Job::Capture => state.capture_busy = false,
            Job::Cloud => {
                state.cloud_stage = cloud::Stage::Idle;
                state.cloud_confirm = false;
            }
        }
        state.notify(Notice::Failure, "操作未完成，请重试");
        Task::none()
    }

    pub(super) fn on_load(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.loading || state.catalog.is_some() {
            return Task::none();
        }
        state.loading = true;
        background(Job::Load, || Event::Loaded(Catalog::load().map(Arc::new)))
    }

    pub(super) fn on_loaded(&mut self, result: Result<Arc<Catalog>, String>) -> Task<Message> {
        let state = &mut self.fitting;
        state.loading = false;
        match result {
            Ok(catalog) => {
                state.catalog = Some(catalog);
                state.prefs = gear::prefs::HeroPrefStore::load();
                if let Some(e) = state.prefs.load_error.clone() {
                    state.notify(Notice::Failure, e);
                }
                state.migrate_active_scope();
                let saved_limit = Source::load_plan_limit();
                state.plan_limit = saved_limit;
                state.plan_limit_input = saved_limit.to_string();
                state.borrow_lock_on_install = Source::load_borrow_lock_on_install();
                state.library.invalidate_matches();
                state.focus_imported_hero();
                state.load_pref_for_current();
                state.invalidate();
                let library =
                    state.source.get_or_insert_with(Source::restore).library && !state.opening;
                let check = self.gear_event(Event::Check(false));
                return if self.page == Page::Library || library {
                    Task::batch([self.open_library(), check])
                } else {
                    check
                };
            }
            Err(message) => {
                state.status = message.clone();
                state.notify(Notice::Failure, message);
            }
        }
        Task::none()
    }

    pub(super) fn on_check(&mut self, force: bool) -> Task<Message> {
        let state = &mut self.fitting;
        let catalog = if force || state.catalog.as_ref().is_some_and(|db| db.due()) {
            state.sync(None)
        } else {
            Task::none()
        };
        if force {
            let app = self.gear_event(Event::CheckApp(true));
            return Task::batch([catalog, app]);
        }
        catalog
    }

    pub(super) fn on_check_app(&mut self, manual: bool) -> Task<Message> {
        let state = &mut self.fitting;
        if state.app_checking || state.update_progress.is_some() {
            return Task::none();
        }
        state.app_checking = true;
        background(Job::CheckApp, move || {
            Event::AppChecked(manual, crate::app_update::check_latest())
        })
    }

    pub(super) fn on_app_checked(
        &mut self,
        manual: bool,
        result: Result<Option<crate::app_update::ReleaseInfo>, String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        state.app_checking = false;
        match result {
            Ok(Some(release)) => {
                let tag = release.tag.clone();
                let message = if release.can_self_update() {
                    format!("发现新版本 {tag}，点击「更新 {tag}」即可应用内更新")
                } else {
                    format!("发现新版本 {tag}，点击「下载 {tag}」前往 GitHub 下载")
                };
                state.available_update = Some(release);
                state.notify(Notice::Warning, message);
            }
            Ok(None) => {
                state.available_update = None;
                if manual {
                    state.notify(
                        Notice::Success,
                        format!("当前已是最新版本 v{}", crate::app_update::CURRENT_VERSION),
                    );
                }
            }
            Err(error) => {
                if manual {
                    state.notify(Notice::Failure, format!("检查软件更新失败：{error}"));
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_apply_update(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if let Some(progress) = &state.update_progress {
            if progress.phase() != crate::app_update::Phase::Verifying {
                progress.cancel();
            }
            return Task::none();
        }
        let Some(release) = state.available_update.clone() else {
            return Task::none();
        };
        if !release.can_self_update() {
            match crate::app_update::open_releases_page(&release.html_url) {
                Ok(()) => state.notify(
                    Notice::Success,
                    "已打开 GitHub 下载页面（便携版请手动下载替换）",
                ),
                Err(error) => state.notify(Notice::Failure, error),
            }
            return Task::none();
        }
        if self.is_running
            || self.preview_busy
            || self.export_busy
            || self.fitting.busy_for_restart()
        {
            self.fitting
                .notify(Notice::Warning, "请先停止当前任务或操作，再安装更新");
            return Task::none();
        }
        let progress = Arc::new(crate::app_update::DownloadProgress::new());
        let worker_progress = Arc::clone(&progress);
        self.fitting.update_progress = Some(progress);
        self.fitting.notify(
            Notice::Warning,
            format!("正在下载 {}（再次点击按钮可取消并保留进度）", release.tag),
        );
        background(Job::Download, move || {
            Event::UpdateReady(crate::app_update::download_and_verify(
                &release,
                worker_progress,
            ))
        })
    }

    pub(super) fn on_update_ready(
        &mut self,
        result: Result<PathBuf, crate::app_update::DownloadError>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        let Some(progress) = state.update_progress.take() else {
            return Task::none();
        };
        let result = if progress.is_cancelled() {
            Err(crate::app_update::DownloadError::Cancelled)
        } else {
            result
        };
        let path = match result {
            Ok(path) => path,
            Err(crate::app_update::DownloadError::Cancelled) => {
                state.notify(Notice::Warning, "已取消下载，下次点击可断点续传");
                return Task::none();
            }
            Err(crate::app_update::DownloadError::Failed(error)) => {
                state.notify(Notice::Failure, error);
                return Task::none();
            }
        };
        if self.is_running
            || self.preview_busy
            || self.export_busy
            || self.fitting.busy_for_restart()
        {
            self.fitting.notify(
                Notice::Warning,
                "安装包已校验就绪，请先停止当前任务后再点击更新",
            );
            return Task::none();
        }
        if let Err(error) = crate::app_update::launch_installer(&path) {
            self.fitting.notify(Notice::Failure, error);
            return Task::none();
        }
        self.fitting.stop_hotspot();
        self.request_stop();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            std::process::exit(0);
        });
        iced::exit::<Message>()
    }

    pub(super) fn on_updated(
        &mut self,
        result: Result<(Arc<Catalog>, String), String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        state.checking = false;
        match result {
            Ok((catalog, note)) => {
                let previous = state.current().cloned();
                state.notify(Notice::Success, note);
                state.library.refresh_catalog(&catalog);
                state.external_heroes.take();
                state.catalog = Some(catalog);
                state.picker.invalidate();
                state.sync_instance(previous.as_ref().and_then(|hero| hero.instance.as_deref()));
                if previous.as_ref() != state.current() {
                    state.invalidate();
                }
            }
            Err(error) => state.notify(Notice::Failure, error),
        }
        Task::none()
    }
}
