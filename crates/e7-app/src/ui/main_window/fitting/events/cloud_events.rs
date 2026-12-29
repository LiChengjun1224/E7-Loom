use super::*;

impl ShopBotApp {
    pub(super) fn on_cloud_open(&mut self) -> Task<Message> {
        let open = self.show_panel(Panel::CloudSync);
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle {
            return open;
        }
        let (email, stamp) = gear::cloud::account().unzip();
        state.cloud = email;
        state.cloud_note.clear();
        let Some(stamp) = stamp.flatten() else {
            state.cloud_summary = None;
            return open;
        };
        if state
            .cloud_summary
            .as_ref()
            .is_some_and(|(cached, _)| cached == &stamp)
        {
            return open;
        }
        state.cloud_summary = None;
        state.cloud_stage = cloud::Stage::Reading;
        let current = state
            .inventory
            .clone()
            .filter(|_| state.stamp.as_ref() == Some(&stamp));
        Task::batch([
            open,
            background(Job::Cloud, move || {
                let data = current.map_or_else(|| Inventory::load(&stamp.path).map(Arc::new), Ok);
                Event::CloudSummary(data.map(|inv| {
                    (
                        stamp,
                        Arc::new(gear::baili::Summary::from_items(&inv.items)),
                    )
                }))
            }),
        ])
    }

    pub(super) fn on_cloud_summary(
        &mut self,
        result: Result<(Stamp, Arc<gear::baili::Summary>), String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        state.cloud_stage = cloud::Stage::Idle;
        match result {
            Ok(data) => state.cloud_summary = Some(data),
            Err(error) => state.cloud_note = error,
        }
        Task::none()
    }

    pub(super) fn on_cloud_send_code(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle
            || state.code_seconds(Instant::now()) > 0
            || state.cloud_email.trim().is_empty()
        {
            return Task::none();
        }
        let email = state.cloud_email.clone();
        state.cloud_stage = cloud::Stage::Code;
        state.cloud_note.clear();
        background(Job::Cloud, move || {
            Event::CloudCodeSent(gear::cloud::send_code(&email))
        })
    }

    pub(super) fn on_cloud_code_sent(&mut self, result: Result<(), String>) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Code {
            return Task::none();
        }
        state.cloud_stage = cloud::Stage::Idle;
        match result {
            Ok(()) => {
                state.cloud_code_until = Some(Instant::now() + Duration::from_secs(30));
                state.cloud_note = "验证码已发送，请查收邮箱（含垃圾邮件）".into();
            }
            Err(error) => {
                state.cloud_note.clone_from(&error);
                state.notify(Notice::Failure, error);
            }
        }
        Task::none()
    }

    pub(super) fn on_cloud_login(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle {
            return Task::none();
        }
        let email = state.cloud_email.clone();
        let code = state.cloud_code.clone();
        state.cloud_stage = cloud::Stage::Login;
        state.cloud_confirm = false;
        state.cloud_note.clear();
        background(Job::Cloud, move || {
            Event::CloudLoggedIn(gear::cloud::login(&email, &code))
        })
    }

    pub(super) fn on_cloud_ask_sync(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle {
            return Task::none();
        }
        if state.cloud.is_none() {
            state.notify(Notice::Warning, "请先登录百里账号");
            return Task::none();
        }
        if state.catalog.is_none() {
            state.notify(Notice::Warning, "英雄图鉴尚未加载完成，请稍后再同步");
            return Task::none();
        }
        state.cloud_confirm = true;
        Task::none()
    }

    pub(super) fn on_cloud_sync(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle {
            return Task::none();
        }
        if state.cloud.is_none() {
            state.notify(Notice::Warning, "请先登录百里账号");
            return Task::none();
        }
        let Some(catalog) = state.catalog.clone() else {
            state.cloud_confirm = false;
            state.notify(Notice::Warning, "英雄图鉴尚未加载完成，请稍后再同步");
            return Task::none();
        };
        state.cloud_confirm = false;
        state.cloud_stage = cloud::Stage::Sync;
        state.cloud_note.clear();
        let previous = state
            .using_library_source()
            .then(|| state.library.active.clone())
            .flatten();
        background(Job::Cloud, move || {
            let result = (|| {
                let (report, synced) =
                    gear::cloud::sync_inventory(previous.as_deref(), catalog.as_ref())?;
                Ok((report, Arc::new(synced)))
            })();
            Event::CloudSynced(result)
        })
    }

    pub(super) fn on_cloud_synced(
        &mut self,
        result: Result<(gear::capture::Report, Arc<gear::vault::CloudSyncResult>), String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        state.cloud_stage = cloud::Stage::Idle;
        match result {
            Ok((report, synced)) => {
                let kept_copies = synced.kept_copies;
                let removed_units = synced.removed_units;
                let unequipped = synced.unequipped_pieces;
                let stored = synced.stored_units;
                let stored_items = synced.stored_items;
                let entries = synced.entries.clone();
                let snapshot = Arc::new(synced.snapshot.clone());
                state.request += 1;
                state.polling = false;
                state.opening = false;
                state.changes.clear();
                state.source_error.clear();
                if let Err(error) = gear::sync::Source::library().remember() {
                    state.source_error = error;
                }
                state.library.entries = entries;
                state.library.active = Some(snapshot.clone());
                state.library.preview = None;
                state.library.initialized = true;
                state.library.reset_transient();
                let reset = state.library.reset_view();
                if matches!(self.panel, Some(Panel::Vault | Panel::BatchRefine)) {
                    self.panel = None;
                }
                state.source = Some(Source::library());
                state.batch = Default::default();
                state.inventory = snapshot.inventory.clone();
                state.sync_mcp_inventory();
                state.external_heroes.take();
                state.picker.invalidate();
                state.stamp = Stamp::read(&report.path);
                state.cloud_summary = state.stamp.clone().zip(
                    snapshot
                        .inventory
                        .as_deref()
                        .map(|inv| Arc::new(gear::baili::Summary::from_items(&inv.items))),
                );
                state.hero.clear();
                state.instance = None;
                state.focus_imported_hero();
                state.load_pref_for_current();
                state.invalidate();
                state.status = format!("资源库 · {}", snapshot.entry.name);
                let mut message = format!(
                    "云同步完成 · 英雄 {} · 装备 {} · 神器 {} · 配装 {} 套 · 保留副本 {} 套",
                    snapshot.heroes.len(),
                    snapshot.indices.len(),
                    snapshot.artifacts.len(),
                    snapshot.plans.len(),
                    kept_copies
                );
                if removed_units > 0 {
                    message.push_str(&format!(" · 删除本地 {removed_units} 个"));
                }
                if unequipped > 0 {
                    message.push_str(&format!("（卸下装备 {unequipped} 件）"));
                }
                if stored > 0 {
                    message.push_str(&format!(" · 库存英雄 {stored} 个"));
                }
                if stored_items > 0 {
                    message.push_str(&format!(" · 库存装备 {stored_items} 件"));
                }
                if !report.notes.is_empty() {
                    message.push_str(" · ");
                    message.push_str(&report.notes.join("、"));
                }
                state.cloud_note.clone_from(&message);
                state.notify(
                    if report.skipped > 0 || !report.notes.is_empty() {
                        Notice::Warning
                    } else {
                        Notice::Success
                    },
                    message,
                );
                return reset;
            }
            Err(error) => {
                state.cloud = gear::cloud::account().map(|(email, _)| email);
                state.cloud_note.clone_from(&error);
                state.notify(Notice::Failure, error);
            }
        }
        Task::none()
    }

    pub(super) fn on_cloud_logout(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.cloud_stage != cloud::Stage::Idle {
            return Task::none();
        }
        state.cloud_confirm = false;
        state.cloud_stage = cloud::Stage::Logout;
        state.cloud_note.clear();
        background(Job::Cloud, || Event::CloudLoggedOut(gear::cloud::logout()))
    }

    pub(super) fn on_cloud_logged_out(&mut self, result: Result<(), String>) -> Task<Message> {
        let state = &mut self.fitting;
        state.cloud_stage = cloud::Stage::Idle;
        match result {
            Ok(()) => {
                state.cloud = None;
                state.cloud_summary = None;
                state.cloud_code.clear();
            }
            Err(error) => {
                state.cloud = gear::cloud::account().map(|(email, _)| email);
                if state.cloud.is_none() {
                    state.cloud_summary = None;
                    state.cloud_code.clear();
                }
                state.cloud_note = error;
            }
        }
        Task::none()
    }
}
