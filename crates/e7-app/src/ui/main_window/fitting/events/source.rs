use super::*;

impl ShopBotApp {
    pub(super) fn on_poll(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.opening
            || state.polling
            || state.library.busy
            || state.importing_capture()
            || self.panel.is_some()
        {
            return Task::none();
        }
        let source = state.source.get_or_insert_with(Source::restore).clone();
        if source.library {
            if state.library.initialized {
                return Task::none();
            }
            return self.open_library();
        }
        if source.paused || state.inventory.is_some() && state.snapshot_label().is_some() {
            return Task::none();
        }
        state.read_source(source, false)
    }

    pub(super) fn on_automatic(&mut self, enabled: bool) -> Task<Message> {
        let state = &mut self.fitting;
        if state.using_library_source()
            || state.snapshot_label().is_some()
            || state.opening
            || state.library.busy
        {
            return Task::none();
        }
        state.request += 1;
        state.polling = false;
        state.opening = false;
        let source = state.source.get_or_insert_with(Source::restore);
        source.paused = !enabled;
        state.source_error = source.remember().err().unwrap_or_default();
        self.gear_event(Event::Poll)
    }

    pub(super) fn on_default_source(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.opening || state.library.busy {
            return Task::none();
        }
        state.read_source(Source::default(), true)
    }

    pub(super) fn on_browse(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.opening || state.library.busy {
            return Task::none();
        }
        state.request += 1;
        state.polling = false;
        state.opening = true;
        let request = state.request;
        background(Job::Source(request), move || {
            Event::Picked(request, gear::browse(false))
        })
    }

    pub(super) fn on_picked(&mut self, request: u64, path: Option<PathBuf>) -> Task<Message> {
        let state = &mut self.fitting;
        if request != state.request {
            return Task::none();
        }
        self.gear_event(Event::File(path))
    }

    pub(super) fn on_file(&mut self, path: Option<PathBuf>) -> Task<Message> {
        let state = &mut self.fitting;
        state.opening = false;
        let Some(path) = path else {
            return Task::none();
        };
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
        {
            return state.sync(Some(path));
        }
        if path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("pcap") || ext.eq_ignore_ascii_case("pcapng")
        }) {
            if state.sniff.is_some() || state.library.busy {
                return Task::none();
            }
            state.capture_busy = true;
            return background(Job::Capture, move || {
                Event::CaptureDone(gear::capture::finish_capture(&path, "pcap-file"))
            });
        }
        match Source::selected(path) {
            Ok(source) => state.read_source(source, true),
            Err(error) => {
                if self.page == Page::Library {
                    state.source_error = error;
                } else {
                    state.notify(Notice::Failure, error);
                }
                Task::none()
            }
        }
    }

    pub(super) fn on_imported(
        &mut self,
        request: u64,
        failed: gear::sync::FailedExports,
        source: Source,
        result: Result<Option<Update>, String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        if request != state.request {
            return Task::none();
        }
        state.polling = false;
        state.failed_exports = failed;
        let manual = state.opening;
        state.opening = false;
        match result {
            Ok(None) => state.source_error.clear(),
            Ok(Some(Update { stamp, inventory })) => {
                if self.panel == Some(Panel::CloudSync) && stamp.path == gear::cloud::output_path()
                {
                    state.cloud_summary = Some((
                        stamp.clone(),
                        Arc::new(gear::baili::Summary::from_items(&inventory.items)),
                    ));
                }
                let same = state
                    .inventory
                    .as_ref()
                    .is_some_and(|old| old.path == inventory.path && old.same_loadout(&inventory));
                state.source_error.clear();
                match gear::mcp::switch_inventory(&inventory) {
                    Ok(shared) => state.shared = shared,
                    Err(error) => {
                        state.source_error = error;
                        return Task::none();
                    }
                }
                if manual && self.page == Page::Library && state.managing_sources() {
                    self.close_library_facets();
                    self.fitting.close_source_manager();
                    self.page = Page::Gear;
                }
                let state = &mut self.fitting;
                let previous_scope = state.pref_scope();
                if state.source.as_ref() != Some(&source) {
                    if let Err(error) = source.remember() {
                        state.source_error = error;
                    }
                    state.source = Some(source);
                }
                if same {
                    if manual {
                        state.notify(Notice::Success, "装备已是最新，无需重新载入");
                    }
                    state.stamp = Some(stamp);
                    if !state.using_library_source() {
                        return self.library_event(library::Command::Refresh);
                    }
                    return Task::none();
                }
                let first = state.inventory.is_none();
                state.changes = state
                    .inventory
                    .as_ref()
                    .and_then(|old| inventory.changes(old))
                    .unwrap_or_default();
                state.status = if state.changes.is_empty() {
                    format!(
                        "{} · 已载入{}",
                        local_hhmmss(),
                        state.snapshot_label().unwrap_or("外部文件")
                    )
                } else {
                    state.changes.clone()
                };
                state.stamp = Some(stamp);
                let preferred = state.current().and_then(|hero| hero.instance.clone());
                state.picker.invalidate();
                state.external_heroes.take();
                if manual && state.notice_deadline().is_none() {
                    state.notify(
                        Notice::Success,
                        format!("已载入 {} 件装备", inventory.items.len()),
                    );
                }
                state.batch = Default::default();
                state.library.reset_transient();
                if matches!(self.panel, Some(Panel::Vault | Panel::BatchRefine)) {
                    self.panel = None;
                }
                state.inventory = Some(inventory);
                let owned: std::collections::HashSet<String> =
                    state.owned_ids().iter().cloned().collect();
                state
                    .picker
                    .selected
                    .retain(|id| owned.contains(id.as_str()));
                if state.picker.selected.is_empty() {
                    state.picker.only_selected = false;
                }
                if first && !state.adjusted || state.current().is_none() {
                    state.focus_imported_hero();
                    state.load_pref_for_current();
                    state.invalidate();
                } else {
                    state.sync_instance(preferred.as_deref());
                    if previous_scope != state.pref_scope()
                        || state.current().and_then(|h| h.instance.clone()) != preferred
                    {
                        state.load_pref_for_current();
                    }
                    state.invalidate();
                }
                if !state.using_library_source() {
                    return self.library_event(library::Command::Refresh);
                }
                return Task::none();
            }
            Err(message)
                if state.source.as_ref() != Some(&source) && self.page != Page::Library =>
            {
                state.notify(Notice::Failure, message);
            }
            Err(message) => state.source_error = message,
        }
        Task::none()
    }

    pub(super) fn on_sniff_toggle(&mut self) -> Task<Message> {
        let state = &mut self.fitting;
        if state.importing_capture() || state.opening || state.library.busy {
            return Task::none();
        }
        if let Some(sniffer) = state.sniff.take() {
            state.capture_busy = true;
            return background(Job::Capture, move || {
                Event::CaptureDone(gear::capture::finish_sniff(sniffer))
            });
        }
        match gear::capture::Sniffer::start() {
            Ok(sniffer) => {
                state.status = "正在采集游戏流量，请登录游戏进入大厅".into();
                state.sniff = Some(sniffer);
            }
            Err(error) => state.notify(Notice::Failure, error),
        }
        Task::none()
    }

    pub(super) fn on_capture_done(
        &mut self,
        result: Result<gear::capture::Report, String>,
    ) -> Task<Message> {
        let state = &mut self.fitting;
        state.capture_busy = false;
        state.status.clear();
        state.import_report("采集", result)
    }
}
