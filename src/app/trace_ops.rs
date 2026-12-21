use super::*;

impl SyslumenApp {
    pub(super) fn open_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        // Opening a file ends any stdin stream: its bytes belong to the old
        // trace.
        self.session.stdin_streaming = false;
        let total_size: u64 = paths
            .iter()
            .filter_map(|path| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum();
        if total_size > u32::MAX as u64 {
            self.session.error = Some(AppError::File {
                action: "Cannot open",
                path: format!("{} files", paths.len()),
                message: format!(
                    "the combined trace is {:.1} GB; spans are 32-bit, so at most 4 GB can be merged",
                    total_size as f64 / 1e9
                ),
            });
            cx.notify();
            return;
        }
        if total_size > MEMORY_WARNING_BYTES {
            self.session.pending_open = Some((paths.to_vec(), total_size));
            cx.notify();
            return;
        }
        self.open_paths_now(paths, cx);
    }

    pub(super) fn merge_paths_now(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut texts = vec![self.session.trace.text.as_str().to_owned()];
        for path in paths {
            match std::fs::read(path) {
                Ok(bytes) => texts.push(String::from_utf8_lossy(&bytes).into_owned()),
                Err(err) => {
                    self.session.error = Some(AppError::File {
                        action: "Could not merge",
                        path: path.display().to_string(),
                        message: err.to_string(),
                    });
                    cx.notify();
                    return;
                }
            }
        }
        let combined: u64 = texts.iter().map(|text| text.len() as u64).sum();
        if combined > u32::MAX as u64 {
            self.session.error = Some(AppError::File {
                action: "Cannot merge",
                path: format!("{} files", paths.len()),
                message: "the combined trace is over the 4 GB span limit".to_owned(),
            });
            cx.notify();
            return;
        }
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let trace = syslumen::model::parse_many(&refs);
        // Record where each merged file starts in the combined text: the
        // merge concatenates in order, adding a newline when one is missing.
        let mut sources = std::mem::take(&mut self.session.sources);
        let mut offset = texts[0].len() as u32;
        if !texts[0].ends_with('\n') {
            offset += 1;
        }
        for (text, path) in texts[1..].iter().zip(paths) {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("trace")
                .to_owned();
            sources.push((offset, name));
            offset += text.len() as u32;
            if !text.ends_with('\n') {
                offset += 1;
            }
        }
        self.session.sources = sources;
        let added = paths
            .iter()
            .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
            .collect::<Vec<_>>()
            .join(" + ");
        self.session.label = format!("{} + {}", self.session.label, added).into();
        self.update_trace(trace);
        cx.notify();
    }

    pub(super) fn open_paths_now(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let paths = paths.to_vec();
        crate::log::info(format_args!(
            "opening {} file(s): {}",
            paths.len(),
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        self.session.loading = true;
        self.session.error = None;
        let control = Arc::new(syslumen::model::ParseControl::new());
        self.session.parse_control = Some(control.clone());
        cx.notify();
        // Keep the progress readout fresh while the parse runs. Bounded, so a
        // wedged parse cannot spin forever.
        let polled = control.clone();
        cx.spawn(async move |this, cx| {
            for _ in 0..1200 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let Some(control) = this.session.parse_control.as_ref() else {
                            return false;
                        };
                        if !Arc::ptr_eq(&polled, control) {
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let read_paths = paths.clone();
            let read_control = control.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    if read_paths.len() == 1 {
                        let name = read_paths[0]
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("trace")
                            .to_owned();
                        syslumen::model::parse_file_with_control(&read_paths[0], &read_control)
                            .map(|trace| trace.map(|trace| (trace, vec![(0u32, name)])))
                    } else {
                        let mut texts = Vec::with_capacity(read_paths.len());
                        for path in &read_paths {
                            let bytes = std::fs::read(path)?;
                            texts.push(String::from_utf8_lossy(&bytes).into_owned());
                        }
                        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
                        let trace = syslumen::model::parse_many(&refs);
                        // The merge concatenates the texts in this order,
                        // adding a newline after a text that lacks one.
                        let mut sources = Vec::with_capacity(texts.len());
                        let mut offset = 0u32;
                        for (text, path) in texts.iter().zip(&read_paths) {
                            let name = path
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("trace")
                                .to_owned();
                            sources.push((offset, name));
                            offset += text.len() as u32;
                            if !text.ends_with('\n') {
                                offset += 1;
                            }
                        }
                        Ok::<_, std::io::Error>(Some((trace, sources)))
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.session.loading = false;
                this.session.parse_control = None;
                match loaded {
                    Ok(Some((trace, sources))) => {
                        this.session.sources = sources;
                        let label = paths
                            .iter()
                            .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
                            .collect::<Vec<_>>()
                            .join(" + ");
                        crate::log::info(format_args!(
                            "loaded {} events from {label}",
                            trace.events.len()
                        ));
                        this.load_trace(trace, label.into());
                        this.restore_bookmarks(&paths[0].display().to_string());
                        this.restore_notes(&paths[0].display().to_string());
                        this.session.source_stamp = trace_ops::file_stamp(&paths[0]);
                        this.session.reload_pending = false;
                        if let Some(top) = this
                            .ui
                            .settings
                            .window
                            .scroll_for(&paths[0].display().to_string())
                        {
                            this.ui
                                .scroll_handle
                                .scroll_to_item(top, ScrollStrategy::Center);
                            this.ui.last_scroll = top;
                        }
                        this.ui.settings.window.last_file = Some(paths[0].display().to_string());
                        for path in &paths {
                            this.ui
                                .settings
                                .window
                                .remember_recent(&path.display().to_string());
                        }
                        this.ui.settings.save();
                        this.session.follow_path = if paths.len() == 1 {
                            Some(paths[0].clone())
                        } else {
                            None
                        };
                        this.session.last_len = this
                            .session
                            .follow_path
                            .as_ref()
                            .and_then(|path| std::fs::metadata(path).ok())
                            .map(|meta| meta.len())
                            .unwrap_or(0);
                        if this.session.follow
                            && let Some(path) = this.session.follow_path.clone()
                        {
                            this.session.follow_generation += 1;
                            this.spawn_follow(path, cx);
                        }
                    }
                    Ok(None) => this.set_status("Open cancelled.", cx),
                    Err(err) => {
                        this.session.error = Some(AppError::File {
                            action: "Could not open",
                            path: paths[0].display().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The progress bar and cancel button shown while a trace is opening.
    pub(super) fn render_loading(
        &mut self,
        control: Arc<syslumen::model::ParseControl>,
        entity: Entity<Self>,
    ) -> AnyElement {
        let (done, total) = control.progress();
        let fraction = if total == 0 {
            0.0
        } else {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(border()))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(border()))
                    .child(
                        div()
                            .h_full()
                            .bg(rgb(accent()))
                            .flex_grow(fraction.max(0.001)),
                    )
                    .child(div().h_full().flex_grow((1.0 - fraction).max(0.001))),
            )
            .child(
                div()
                    .w(px(96.))
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!("opening {:.0}%", fraction * 100.0)),
            )
            .child(
                activate_button(
                    div()
                        .id("cancel-open")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity,
                    true,
                    move |this, cx| {
                        if let Some(control) = &this.session.parse_control {
                            control.cancel();
                        }
                        this.set_status("Cancelling the open...", cx);
                    },
                )
                .child("cancel"),
            )
            .into_any_element()
    }

    pub(super) fn load_trace(&mut self, trace: Trace, label: SharedString) {
        self.session.label = label;
        self.session.loaded = true;
        self.session.error = None;
        self.ui.selected = None;
        self.session.query.clear();
        self.session.errors_only = false;
        self.session.min_duration_index = 0;
        self.ui.zoom = 1.0;
        self.ui.pan = 0.5;
        self.update_trace(trace);
    }

    pub(super) fn portal_error(err: &ashpd::Error) -> Option<String> {
        match err {
            ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => None,
            other => Some(other.to_string()),
        }
    }

    /// Writes `text` to a JSON file the user picks in the save dialog.
    pub(super) fn save_json_file(
        &mut self,
        title: &'static str,
        file_name: &'static str,
        text: String,
        done_label: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let mut written = None;
            let mut error = None;
            match SelectedFiles::save_file()
                .title(title)
                .accept_label("Save")
                .current_name(file_name)
                .modal(true)
                .filter(FileFilter::new("JSON").glob("*.json"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        if let Some(uri) = files.uris().first()
                            && let Ok(url) = url::Url::parse(uri.as_str())
                            && let Ok(path) = url.to_file_path()
                        {
                            match std::fs::write(&path, &text) {
                                Ok(()) => written = Some(path),
                                Err(err) => error = Some(format!("Could not write: {err}")),
                            }
                        }
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.set_status(message, cx);
                } else if let Some(path) = written {
                    this.set_status(format!("{done_label} {}", path.display()), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_file(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut chosen: Vec<PathBuf> = Vec::new();
            let mut error = None;
            match SelectedFiles::open_file()
                .title("Open a trace file")
                .accept_label("Open")
                .modal(true)
                .multiple(true)
                .filter(FileFilter::new("Trace files").glob("*.log").glob("*.txt"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .iter()
                            .filter_map(|uri| url::Url::parse(uri.as_str()).ok())
                            .filter_map(|url| url.to_file_path().ok())
                            .collect();
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let _ = this.update(cx, |this, cx| {
                if !chosen.is_empty() {
                    this.open_paths(&chosen, cx);
                } else if let Some(message) = error {
                    this.session.error = Some(AppError::Portal(message));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn export_visible(&mut self, cx: &mut Context<Self>) {
        let format = self.ui.settings.export_format;
        let label = self.session.label.to_string();
        let trace = self.session.trace.clone();
        let indices = self.session.visible.clone();
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error: Option<AppError> = None;
            match SelectedFiles::save_file()
                .title("Export visible events")
                .accept_label("Save")
                .current_name(format.file_name())
                .modal(true)
                .filter(FileFilter::new(format.label()).glob(format.glob()))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .first()
                            .and_then(|uri| url::Url::parse(uri.as_str()).ok())
                            .and_then(|url| url.to_file_path().ok());
                    }
                    Err(err) => error = Self::portal_error(&err).map(AppError::Portal),
                },
                Err(err) => error = Self::portal_error(&err).map(AppError::Portal),
            }
            let mut written = None;
            if let Some(path) = &chosen {
                let write_path = path.clone();
                let label = label.clone();
                let trace = trace.clone();
                let task_indices = indices.clone();
                let count = indices.len();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let file = std::fs::File::create(&write_path)?;
                        let mut out = std::io::BufWriter::new(file);
                        write_export(&mut out, format, &label, &trace, &task_indices)?;
                        std::io::Write::flush(&mut out)
                    })
                    .await;
                match result {
                    Ok(()) => written = Some((path.clone(), count)),
                    Err(err) => {
                        error = Some(AppError::File {
                            action: "Could not write",
                            path: path.display().to_string(),
                            message: err.to_string(),
                        })
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.session.error = Some(message);
                    cx.notify();
                } else if let Some((path, count)) = written {
                    this.set_status(format!("Exported {count} events to {}", path.display()), cx);
                }
            });
        })
        .detach();
    }

    /// True when the visible list can simply grow instead of being rebuilt.
    pub(super) fn can_extend_visible(&self) -> bool {
        self.session.query.is_empty()
            && !self.session.errors_only
            && !self.ui.bookmarked_only
            && !self.ui.notes_only
            && self.session.time_range.is_none()
            && self
                .session
                .custom_duration
                .unwrap_or(MIN_DURATIONS[self.session.min_duration_index])
                == 0
            && self.ui.sort.is_none()
    }

    pub(super) fn extend_visible(&mut self, first_new: usize) {
        let trace = &self.session.trace;
        let text = trace.text.as_str();
        let visible = Arc::make_mut(&mut self.session.visible);
        let lanes = Arc::make_mut(&mut self.session.lanes);
        for (offset, event) in trace.events[first_new..].iter().enumerate() {
            let index = first_new + offset;
            visible.push(index as u32);
            match lanes.iter_mut().find(|lane| lane.pid == event.pid) {
                Some(lane) => {
                    if let Some(name) = exec_name(event, text) {
                        lane.name = Some(name);
                    }
                    lane.events.push(index as u32);
                }
                None => lanes.push(Lane {
                    pid: event.pid,
                    name: exec_name(event, text),
                    events: vec![index as u32],
                }),
            }
        }
        self.session.p99_ns = p99_duration(&self.session.trace);
    }

    /// Adds the new events to the summary instead of recomputing it from all.
    pub(super) fn extend_summary(&mut self, first_new: usize) {
        let mut summary = self.session.summary.clone();
        let events = &self.session.trace.events[first_new..];
        let text = self.session.trace.text.as_str();
        for event in events {
            if event.kind != EventKind::Syscall {
                continue;
            }
            let name = event.name.as_str(text);
            let failed = matches!(&event.ret, Ret::Errno(_));
            let duration = event.dur_ns.unwrap_or(0);
            summary.record_thread_name(event, text);
            summary.syscalls += 1;
            if failed {
                summary.errors += 1;
            }
            match summary.by_name.iter_mut().find(|agg| agg.name == name) {
                Some(agg) => agg.record(duration, failed),
                None => {
                    let mut agg = NameAgg::new(name.to_owned());
                    agg.record(duration, failed);
                    summary.by_name.push(agg);
                }
            }
        }
        summary
            .by_name
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        self.session.summary = summary;
    }

    /// Recomputes the summary extras from every event.
    pub(super) fn recompute_insights(&mut self) {
        self.session.slowest = Vec::new();
        self.session.slowest_waiting = Vec::new();
        self.session.errno_counts = Vec::new();
        self.extend_insights(0);
    }

    /// Adds new events to the slowest list and the errno counts.
    pub(super) fn extend_insights(&mut self, first_new: usize) {
        const SLOWEST: usize = 10;
        let mut errno: HashMap<String, usize> = self.session.errno_counts.iter().cloned().collect();
        let mut slowest = std::mem::take(&mut self.session.slowest);
        let mut slowest_waiting = std::mem::take(&mut self.session.slowest_waiting);
        for index in first_new..self.session.trace.events.len() {
            let event = &self.session.trace.events[index];
            if let Some(duration) = event.dur_ns {
                // Waiting calls get their own list: they are usually the
                // longest, but rarely the interesting ones.
                let list =
                    if insights::is_waiting(event.name.as_str(self.session.trace.text.as_str())) {
                        &mut slowest_waiting
                    } else {
                        &mut slowest
                    };
                let keep = list.len() < SLOWEST
                    || list.last().is_some_and(|&last| {
                        duration > self.session.trace.events[last as usize].dur_ns.unwrap_or(0)
                    });
                if keep {
                    list.push(index as u32);
                    list.sort_by_key(|&i| {
                        std::cmp::Reverse(self.session.trace.events[i as usize].dur_ns.unwrap_or(0))
                    });
                    list.truncate(SLOWEST);
                }
            }
            if let Ret::Errno(span) = &event.ret {
                *errno
                    .entry(span.as_str(self.session.trace.text.as_str()).to_owned())
                    .or_default() += 1;
            }
        }
        let mut errno_counts: Vec<(String, usize)> = errno.into_iter().collect();
        errno_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.session.slowest = slowest;
        self.session.slowest_waiting = slowest_waiting;
        self.session.errno_counts = errno_counts;
    }

    pub(super) fn update_trace(&mut self, trace: Trace) {
        self.session.trace_generation += 1;
        self.session.summary = trace.summary();
        self.session.p99_ns = p99_duration(&trace);
        self.session.t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        self.session.t_max = trace
            .events
            .iter()
            .map(|e| e.t_ns)
            .max()
            .unwrap_or(1)
            .max(self.session.t_min + 1);
        self.session.trace = Arc::new(trace);
        self.recompute_insights();
        if self
            .ui
            .selected
            .is_some_and(|index| index >= self.session.trace.events.len())
        {
            self.ui.selected = None;
        }
        self.apply_filter();
    }

    /// Leaves the trace view and shows the welcome screen again.
    pub(super) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.session.trace_generation += 1;
        self.session.follow = false;
        self.session.follow_generation += 1;
        self.session.follow_path = None;
        self.session.loaded = false;
        self.session.loading = false;
        self.session.error = None;
        self.ui.last_scroll = 0;
        self.session.source_display = None;
        self.session.label = "no trace open".into();
        self.session.trace = Arc::new(Trace {
            text: TraceText::Owned(String::new()),
            events: Vec::new(),
            stats: Default::default(),
            unparsed_lines: Vec::new(),
        });
        self.session.summary = Summary::default();
        self.session.slowest.clear();
        self.session.slowest_waiting.clear();
        self.session.errno_counts.clear();
        self.ui.selected = None;
        self.session.query.clear();
        self.session.errors_only = false;
        self.ui.bookmarked_only = false;
        self.ui.notes_only = false;
        self.session.min_duration_index = 0;
        self.session.time_range = None;
        self.ui.sort = None;
        self.ui.sort_secondary = None;
        self.ui.zoom = 1.0;
        self.ui.pan = 0.5;
        self.apply_filter();
        cx.notify();
    }

    /// Opens the export menu, or says why it cannot when nothing is visible.
    pub(super) fn open_export_menu(&mut self, cx: &mut Context<Self>) {
        if self.session.visible.is_empty() {
            self.set_status("Nothing to export: no event matches the filter.", cx);
            return;
        }
        self.ui.show_export_menu = true;
        cx.notify();
    }

    pub(super) fn apply_filter(&mut self) {
        if !self.session.restoring_history {
            self.record_filter_history();
        }
        let names = process_names(&self.session.trace);
        let state = FilterState {
            query: if self.session.query.starts_with('?') {
                self.session.query[1..].to_ascii_lowercase()
            } else {
                self.session.query.to_ascii_lowercase()
            },
            errors_only: self.session.errors_only,
            bookmarked_only: self.ui.bookmarked_only,
            notes_only: self.ui.notes_only,
            time_range: self.session.time_range,
            min_duration: self
                .session
                .custom_duration
                .unwrap_or(MIN_DURATIONS[self.session.min_duration_index]),
            trace_generation: self.session.trace_generation,
        };
        let text = self.session.trace.text.as_str();
        let matcher = QueryMatcher::new(&state.query);
        let bookmarks = self.ui.bookmarks.clone();
        let notes = &self.ui.notes;
        let events = &self.session.trace.events;
        // A `?` query searches without filtering: the matches are recorded
        // for n/N and the table keeps every event.
        let searching = self.session.query.starts_with('?');
        if searching {
            self.session.search_hits = events
                .iter()
                .enumerate()
                .filter(|(_, event)| matcher.matches(event, text))
                .map(|(index, _)| index as u32)
                .collect();
            self.session.search_pos = None;
        } else {
            self.session.search_hits.clear();
            self.session.search_pos = None;
        }
        let state = if searching {
            FilterState {
                query: String::new(),
                ..state
            }
        } else {
            state
        };
        // In search mode the table is not narrowed by the query.
        let table_matcher = if searching {
            QueryMatcher::new("")
        } else {
            matcher
        };
        // When the new filter can only narrow the last result, walk that
        // (usually much shorter) list instead of the whole trace.
        let refine = self
            .session
            .last_filter
            .as_ref()
            .is_some_and(|old| old.is_refined_by(&state));
        let (mut visible, lanes) = if refine {
            collect_matching(
                events,
                text,
                self.session.visible.iter().map(|&index| index as usize),
                &table_matcher,
                &state,
                &bookmarks,
                notes,
                self.session.visible.len(),
            )
        } else {
            collect_matching(
                events,
                text,
                0..events.len(),
                &table_matcher,
                &state,
                &bookmarks,
                notes,
                events.len(),
            )
        };

        let mut lanes: Vec<Lane> = lanes
            .into_iter()
            .map(|(pid, events)| Lane {
                pid,
                // A thread's own name is more specific than its process name.
                name: self
                    .session
                    .summary
                    .thread_names
                    .get(&pid)
                    .cloned()
                    .or_else(|| names.get(&pid).cloned()),
                events,
            })
            .collect();
        lanes.sort_by(|a, b| b.events.len().cmp(&a.events.len()).then(a.pid.cmp(&b.pid)));

        if self.ui.sort.is_some() || self.ui.sort_secondary.is_some() {
            let events = &self.session.trace.events;
            let text = self.session.trace.text.as_str();
            let keys: Vec<(SortColumn, bool)> = self
                .ui
                .sort
                .into_iter()
                .chain(self.ui.sort_secondary)
                .collect();
            visible.sort_by(|&a, &b| {
                let ea = &events[a as usize];
                let eb = &events[b as usize];
                for (column, ascending) in &keys {
                    let ordering = compare_events(*column, ea, eb, text);
                    let ordering = if *ascending {
                        ordering
                    } else {
                        ordering.reverse()
                    };
                    if ordering != std::cmp::Ordering::Equal {
                        return ordering;
                    }
                }
                std::cmp::Ordering::Equal
            });
        }

        self.session.visible = Arc::new(visible);
        self.session.lanes = Arc::new(lanes);
        self.session.last_filter = Some(state);
    }

    /// Shows the events that mention one futex address in the table.
    pub(super) fn filter_futex(&mut self, addr: &str) {
        self.session.query = format!("futex {addr}");
        self.apply_filter();
        self.ui.tab = Tab::Events;
    }

    /// Coalesces keystrokes so a large trace is filtered once, not per key.
    pub(super) fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.session.filter_generation += 1;
        let generation = self.session.filter_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.session.filter_generation == generation {
                    this.apply_filter();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn load_demo(&mut self, cx: &mut Context<Self>) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        self.load_trace(trace, "demo.log".into());
        cx.notify();
    }

    pub(super) fn pick_compare(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error = None;
            match SelectedFiles::open_file()
                .title("Choose a trace to compare")
                .accept_label("Compare")
                .modal(true)
                .multiple(false)
                .filter(FileFilter::new("Trace files").glob("*.log").glob("*.txt"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .first()
                            .and_then(|uri| url::Url::parse(uri.as_str()).ok())
                            .and_then(|url| url.to_file_path().ok());
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let Some(path) = chosen else {
                if let Some(message) = error {
                    let _ = this.update(cx, |this, cx| {
                        this.session.error = Some(AppError::Portal(message));
                        cx.notify();
                    });
                }
                return;
            };
            let read_path = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { syslumen::model::parse_file(&read_path) })
                .await;
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("trace")
                .to_owned();
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(trace) => {
                        this.add_compare(Arc::new(trace), label.into());
                    }
                    Err(err) => {
                        this.session.error = Some(AppError::File {
                            action: "Could not open",
                            path: path.display().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The filter inputs used by the last `apply_filter`, so a narrowing change can
/// reuse its visible list instead of rescanning the trace.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FilterState {
    query: String,
    errors_only: bool,
    bookmarked_only: bool,
    notes_only: bool,
    time_range: Option<(u64, u64)>,
    min_duration: u64,
    trace_generation: u64,
}

/// The user-facing filter values, kept so back/forward can restore them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FilterSnapshot {
    query: String,
    errors_only: bool,
    bookmarked_only: bool,
    notes_only: bool,
    time_range: Option<(u64, u64)>,
    min_duration_index: usize,
    custom_duration: Option<u64>,
    sort: Option<(SortColumn, bool)>,
    sort_secondary: Option<(SortColumn, bool)>,
}

/// Orders two events by one sort column; ties are left to the next key.
pub(super) fn compare_events(
    column: SortColumn,
    a: &Event,
    b: &Event,
    text: &str,
) -> std::cmp::Ordering {
    match column {
        SortColumn::Time => a.t_ns.cmp(&b.t_ns),
        SortColumn::Pid => a.pid.cmp(&b.pid),
        SortColumn::Syscall => a.name.as_str(text).cmp(b.name.as_str(text)),
        SortColumn::Result => ret_key(&a.ret).cmp(&ret_key(&b.ret)),
        SortColumn::Duration => a.dur_ns.unwrap_or(0).cmp(&b.dur_ns.unwrap_or(0)),
    }
}

impl SyslumenApp {
    fn record_filter_history(&mut self) {
        let snapshot = FilterSnapshot {
            query: self.session.query.clone(),
            errors_only: self.session.errors_only,
            bookmarked_only: self.ui.bookmarked_only,
            notes_only: self.ui.notes_only,
            time_range: self.session.time_range,
            min_duration_index: self.session.min_duration_index,
            custom_duration: self.session.custom_duration,
            sort: self.ui.sort,
            sort_secondary: self.ui.sort_secondary,
        };
        // A new filter after going back drops the redo entries.
        self.session
            .filter_history
            .truncate(self.session.filter_history_pos);
        if self.session.filter_history.last() != Some(&snapshot) {
            self.session.filter_history.push(snapshot);
            if self.session.filter_history.len() > 50 {
                self.session.filter_history.remove(0);
            }
        }
        self.session.filter_history_pos = self.session.filter_history.len();
    }

    pub(super) fn filter_history_back(&mut self, cx: &mut Context<Self>) {
        if self.session.filter_history_pos > 1 {
            self.session.filter_history_pos -= 1;
            self.restore_filter_history(cx);
        }
    }

    pub(super) fn filter_history_forward(&mut self, cx: &mut Context<Self>) {
        if self.session.filter_history_pos < self.session.filter_history.len() {
            self.session.filter_history_pos += 1;
            self.restore_filter_history(cx);
        }
    }

    fn restore_filter_history(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self
            .session
            .filter_history
            .get(self.session.filter_history_pos.saturating_sub(1))
            .cloned()
        else {
            return;
        };
        self.session.query = snapshot.query;
        self.session.errors_only = snapshot.errors_only;
        self.ui.bookmarked_only = snapshot.bookmarked_only;
        self.ui.notes_only = snapshot.notes_only;
        self.session.time_range = snapshot.time_range;
        self.session.min_duration_index = snapshot.min_duration_index;
        self.session.custom_duration = snapshot.custom_duration;
        self.ui.sort = snapshot.sort;
        self.ui.sort_secondary = snapshot.sort_secondary;
        self.session.restoring_history = true;
        self.apply_filter();
        self.session.restoring_history = false;
        cx.notify();
    }
}

impl FilterState {
    /// True when every event matching `self` also matches `new`. Bookmarks and
    /// notes only count while they are off in `self`: once on, the underlying
    /// sets may have changed since the last pass.
    fn is_refined_by(&self, new: &Self) -> bool {
        query_refines(&self.query, &new.query)
            && self.trace_generation == new.trace_generation
            && self.time_range == new.time_range
            && new.min_duration >= self.min_duration
            && (!self.errors_only || new.errors_only)
            && !self.bookmarked_only
            && !self.notes_only
    }
}

/// True when `new` can only match a subset of what `old` matched. Terms are
/// ANDed, so adding terms narrows, but growing a negated or regex term can
/// widen it ("-read" -> "-readx", "re:a" -> "re:a*"). Boolean syntax (`or`,
/// `not`, parentheses) can widen anything after a shared prefix ("open" ->
/// "open or read"), so it always falls back to a full rebuild.
pub(super) fn query_refines(old: &str, new: &str) -> bool {
    if old == new {
        return true;
    }
    if has_boolean_syntax(old) || has_boolean_syntax(new) {
        return false;
    }
    if !new.starts_with(old) {
        return false;
    }
    if old.is_empty() || old.chars().last().is_some_and(char::is_whitespace) {
        return true;
    }
    let last = old.split_whitespace().last().unwrap_or("");
    !last.starts_with('-') && !last.starts_with("re:")
}

fn has_boolean_syntax(query: &str) -> bool {
    query.contains(['(', ')', '|', '&'])
        || query.split_whitespace().any(|term| {
            let term = term.trim_start_matches('-');
            ["or", "and", "not"]
                .iter()
                .any(|keyword| term.eq_ignore_ascii_case(keyword))
        })
}

#[allow(clippy::too_many_arguments)]
fn collect_matching(
    events: &[Event],
    text: &str,
    candidates: impl Iterator<Item = usize>,
    matcher: &QueryMatcher,
    state: &FilterState,
    bookmarks: &HashSet<usize>,
    notes: &HashMap<usize, String>,
    capacity: usize,
) -> (Vec<u32>, HashMap<u32, Vec<u32>>) {
    let mut visible = Vec::with_capacity(capacity);
    let mut lanes: HashMap<u32, Vec<u32>> = HashMap::new();
    for index in candidates {
        let event = &events[index];
        if state.errors_only && !event.flags.contains(EventFlags::ERROR) {
            continue;
        }
        if state.bookmarked_only && !bookmarks.contains(&index) {
            continue;
        }
        if state.notes_only && !notes.contains_key(&index) {
            continue;
        }
        if let Some((start, end)) = state.time_range
            && (event.t_ns < start || event.t_ns > end)
        {
            continue;
        }
        if state.min_duration > 0 && event.dur_ns.unwrap_or(0) < state.min_duration {
            continue;
        }
        if !matcher.matches(event, text) {
            continue;
        }
        visible.push(index as u32);
        lanes.entry(event.pid).or_default().push(index as u32);
    }
    (visible, lanes)
}

/// The first argument of a call, unquoted (`"sh", [...]` -> `sh`).
pub(super) fn first_arg(args: &str) -> Option<&str> {
    let args = args.trim_start();
    if let Some(rest) = args.strip_prefix('"') {
        let mut escaped = false;
        for (index, c) in rest.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => return Some(&rest[..index]),
                _ => {}
            }
        }
        return None;
    }
    let end = args.find([',', ' ']).unwrap_or(args.len());
    (end > 0).then(|| &args[..end])
}

/// The process name of an execve event (the basename of the program).
pub(super) fn exec_name(event: &Event, text: &str) -> Option<String> {
    if event.name.as_str(text) != "execve" {
        return None;
    }
    let path = first_arg(event.args.as_str(text))?;
    Some(path.rsplit('/').next().unwrap_or(path).to_owned())
}

/// Process name per pid from the last execve seen in the trace.
pub(super) fn process_names(trace: &Trace) -> HashMap<u32, String> {
    let text = trace.text.as_str();
    let mut names = HashMap::new();
    for event in &trace.events {
        if let Some(name) = exec_name(event, text) {
            names.insert(event.pid, name);
        }
    }
    names
}

/// Runs of the same failing call (same pid, syscall and errno) repeated back
/// to back: (pid, syscall, count, first event index), longest first.
pub(super) fn retry_loops(trace: &Trace) -> Vec<(u32, String, usize, usize)> {
    const MIN_RUN: usize = 3;
    let text = trace.text.as_str();
    let mut loops = Vec::new();
    let mut key: Option<(u32, &str, &str)> = None;
    let mut count = 0usize;
    let mut start = 0usize;
    let mut flush = |key: Option<(u32, &str, &str)>, count: usize, start: usize| {
        if let Some((pid, name, _)) = key
            && count >= MIN_RUN
        {
            loops.push((pid, name.to_owned(), count, start));
        }
    };
    for (index, event) in trace.events.iter().enumerate() {
        let current = match event.ret {
            Ret::Errno(span) => Some((event.pid, event.name.as_str(text), span.as_str(text))),
            _ => None,
        };
        if current.is_some() && current == key {
            count += 1;
        } else {
            flush(key, count, start);
            key = current;
            count = 1;
            start = index;
        }
    }
    flush(key, count, start);
    loops.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    loops.truncate(20);
    loops
}

/// Syscalls that spend their time waiting rather than working.
fn is_blocking(name: &str) -> bool {
    matches!(
        name,
        "futex"
            | "poll"
            | "ppoll"
            | "select"
            | "pselect6"
            | "epoll_wait"
            | "epoll_pwait"
            | "epoll_pwait2"
            | "nanosleep"
            | "clock_nanosleep"
            | "wait4"
            | "waitid"
            | "pause"
    )
}

/// Total time spent blocked (waiting) versus working, in nanoseconds.
pub(super) fn wall_time(trace: &Trace) -> (u64, u64) {
    let text = trace.text.as_str();
    let mut blocked = 0u64;
    let mut working = 0u64;
    for event in &trace.events {
        let Some(duration) = event.dur_ns else {
            continue;
        };
        if is_blocking(event.name.as_str(text)) {
            blocked = blocked.saturating_add(duration);
        } else {
            working = working.saturating_add(duration);
        }
    }
    (blocked, working)
}

/// Size and mtime (seconds) of a file, for change detection.
pub(super) fn file_stamp(path: &std::path::Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    Some((meta.len(), modified))
}

/// Splits a call's argument list on top-level commas (quotes, parens and
/// brackets are respected).
fn top_level_tokens(args: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut depth = 0i32;
    let mut in_quote = false;
    let mut escape = false;
    let mut start = 0;
    for (index, c) in args.char_indices() {
        match c {
            _ if escape => escape = false,
            '\\' if in_quote => escape = true,
            '"' => in_quote = !in_quote,
            '(' | '[' | '{' if !in_quote => depth += 1,
            ')' | ']' | '}' if !in_quote => depth -= 1,
            ',' if !in_quote && depth == 0 => {
                tokens.push(args[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    tokens.push(args[start..].trim());
    tokens.retain(|token| !token.is_empty());
    tokens
}

/// Decodes a numeric open(2) flags value into its `O_*` names.
pub(super) fn decode_open_flags(value: u64) -> String {
    const FLAGS: &[(u64, &str)] = &[
        (0o100, "O_CREAT"),
        (0o200, "O_EXCL"),
        (0o400, "O_NOCTTY"),
        (0o1000, "O_TRUNC"),
        (0o2000, "O_APPEND"),
        (0o4000, "O_NONBLOCK"),
        (0o10000, "O_DSYNC"),
        (0o40000, "O_DIRECT"),
        (0o100000, "O_LARGEFILE"),
        (0o200000, "O_DIRECTORY"),
        (0o400000, "O_NOFOLLOW"),
        (0o2000000, "O_CLOEXEC"),
        (0o10000000, "O_PATH"),
        (0o20000000, "O_TMPFILE"),
    ];
    let mut parts = vec![
        match value & 0o3 {
            0 => "O_RDONLY",
            1 => "O_WRONLY",
            _ => "O_RDWR",
        }
        .to_owned(),
    ];
    let mut rest = value & !0o3;
    if rest & 0o4010000 == 0o4010000 {
        parts.push("O_SYNC".to_owned());
        rest &= !0o4010000;
    }
    for (bit, name) in FLAGS {
        if rest & bit == *bit {
            parts.push((*name).to_owned());
            rest &= !bit;
        }
    }
    if rest != 0 {
        parts.push(format!("0x{rest:x}"));
    }
    parts.join("|")
}

/// The decoded `open`/`openat` flags of a call, when they were numeric.
pub(super) fn decoded_flags(name: &str, args: &str) -> Option<String> {
    if !matches!(name, "open" | "openat") {
        return None;
    }
    let tokens = top_level_tokens(args);
    let index = if name == "openat" { 2 } else { 1 };
    let token = tokens.get(index)?;
    let value = match token.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => token.parse::<u64>().ok()?,
    };
    Some(decode_open_flags(value))
}

/// Decodes a signal number into its name.
pub(super) fn decode_signal(value: i64) -> Option<String> {
    const SIGNALS: &[(i64, &str)] = &[
        (1, "SIGHUP"),
        (2, "SIGINT"),
        (3, "SIGQUIT"),
        (4, "SIGILL"),
        (5, "SIGTRAP"),
        (6, "SIGABRT"),
        (7, "SIGBUS"),
        (8, "SIGFPE"),
        (9, "SIGKILL"),
        (10, "SIGUSR1"),
        (11, "SIGSEGV"),
        (12, "SIGUSR2"),
        (13, "SIGPIPE"),
        (14, "SIGALRM"),
        (15, "SIGTERM"),
        (16, "SIGSTKFLT"),
        (17, "SIGCHLD"),
        (18, "SIGCONT"),
        (19, "SIGSTOP"),
        (20, "SIGTSTP"),
        (21, "SIGTTIN"),
        (22, "SIGTTOU"),
        (23, "SIGURG"),
        (24, "SIGXCPU"),
        (25, "SIGXFSZ"),
        (26, "SIGVTALRM"),
        (27, "SIGPROF"),
        (28, "SIGWINCH"),
        (29, "SIGIO"),
        (30, "SIGPWR"),
        (31, "SIGSYS"),
    ];
    if value == 0 {
        return None; // kill(pid, 0) only checks that the process exists
    }
    if let Some((_, name)) = SIGNALS.iter().find(|(number, _)| *number == value) {
        return Some((*name).to_owned());
    }
    (32..=64)
        .contains(&value)
        .then(|| format!("SIGRT+{}", value - 32))
}

/// The decoded signal argument of a signal-sending call, when numeric.
pub(super) fn decoded_signal(name: &str, args: &str) -> Option<String> {
    let tokens = top_level_tokens(args);
    let index = match name {
        "kill" | "tkill" | "rt_sigqueueinfo" | "pidfd_send_signal" => 1,
        "tgkill" => 2,
        _ => return None,
    };
    let token = tokens.get(index)?;
    let value: i64 = match token.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => token.parse().ok()?,
    };
    decode_signal(value)
}

/// The decoded access(2) mode, when it was printed as a number.
pub(super) fn decoded_access_mode(name: &str, args: &str) -> Option<String> {
    let tokens = top_level_tokens(args);
    let index = match name {
        "access" => 1,
        "faccessat" | "faccessat2" => 2,
        _ => return None,
    };
    let mode: u64 = tokens.get(index)?.parse().ok()?;
    if mode > 7 {
        return None;
    }
    let mut parts = Vec::new();
    if mode & 4 != 0 {
        parts.push("R_OK");
    }
    if mode & 2 != 0 {
        parts.push("W_OK");
    }
    if mode & 1 != 0 {
        parts.push("X_OK");
    }
    if parts.is_empty() {
        parts.push("F_OK");
    }
    Some(parts.join("|"))
}

/// The extra decoded fields the detail pane shows for a call.
pub(super) fn decoded_extras(name: &str, args: &str) -> Vec<(&'static str, String)> {
    let mut extras = Vec::new();
    if let Some(flags) = decoded_flags(name, args) {
        extras.push(("Flags decoded", flags));
    }
    if let Some(signal) = decoded_signal(name, args) {
        extras.push(("Signal decoded", signal));
    }
    if let Some(mode) = decoded_access_mode(name, args) {
        extras.push(("Mode decoded", mode));
    }
    extras
}

/// The name of the merged source file that contains a byte offset.
pub(super) fn source_name(sources: &[(u32, String)], offset: u32) -> Option<&str> {
    let position = sources.partition_point(|(start, _)| *start <= offset);
    position
        .checked_sub(1)
        .and_then(|index| sources.get(index))
        .map(|(_, name)| name.as_str())
}

/// The first absolute path argument of a call, if any.
pub(super) fn first_path_arg(args: &str) -> Option<&str> {
    let mut rest = args;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let end = after.find('"')?;
        let candidate = &after[..end];
        if candidate.starts_with('/') {
            return Some(candidate);
        }
        rest = &after[end + 1..];
    }
    None
}

/// The 99th percentile of the event durations, sampled for huge traces so
/// the cost stays flat.
pub(super) fn p99_duration(trace: &Trace) -> u64 {
    let stride = (trace.events.len() / 100_000).max(1);
    let mut durations: Vec<u64> = trace
        .events
        .iter()
        .step_by(stride)
        .filter_map(|event| event.dur_ns)
        .collect();
    if durations.is_empty() {
        return 0;
    }
    durations.sort_unstable();
    let index = ((durations.len() as f64 * 0.99) as usize).min(durations.len() - 1);
    durations[index]
}

/// Total time and call count per executable (from the last execve per pid),
/// heaviest first.
pub(super) fn time_per_executable(trace: &Trace) -> Vec<(String, u64, usize)> {
    let names = process_names(trace);
    let mut totals: HashMap<String, (u64, usize)> = HashMap::new();
    for event in &trace.events {
        let Some(name) = names.get(&event.pid) else {
            continue;
        };
        let entry = totals.entry(name.clone()).or_default();
        entry.0 = entry.0.saturating_add(event.dur_ns.unwrap_or(0));
        entry.1 += 1;
    }
    let mut rows: Vec<(String, u64, usize)> = totals
        .into_iter()
        .map(|(name, (total, calls))| (name, total, calls))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rows
}
