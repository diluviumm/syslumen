use super::*;

/// True when the list is scrolled to (or within one row of) the bottom, so
/// follow mode may keep jumping to the newest event.
pub(super) fn near_bottom(offset_y: f32, max_y: f32, row: f32) -> bool {
    offset_y + row >= max_y
}

impl SyslumenApp {
    /// Whether the events list is at the bottom right now.
    pub(super) fn at_bottom(&self) -> bool {
        let state = self.ui.scroll_handle.0.borrow();
        let row = state
            .last_item_size
            .map(|size| size.item.height)
            .unwrap_or_else(|| px(1.0));
        near_bottom(
            state.base_handle.offset().y.into(),
            state.base_handle.max_offset().y.into(),
            row.into(),
        )
    }

    pub(super) fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.session.follow = !self.session.follow;
        self.session.follow_generation += 1;
        if self.session.follow {
            match self.session.follow_path.clone() {
                Some(path) => self.start_follow(path, cx),
                None => {
                    self.session.follow = false;
                    self.session.error = Some(AppError::Follow(
                        "Open a trace file first to follow it.".to_owned(),
                    ));
                }
            }
        }
        cx.notify();
    }

    /// Makes the trace end on a complete line for incremental appending: the
    /// tail after the last newline is taken out of the parse (so it is not
    /// counted twice when it completes) but stays in the text, so the bytes
    /// are still there when it does.
    pub(super) fn trim_partial_line(&mut self) {
        let text = self.session.trace.text.as_str();
        if text.is_empty() || text.ends_with('\n') {
            return;
        }
        let boundary = text.rfind('\n').map(|index| index + 1).unwrap_or(0);
        let head = text[..boundary].to_owned();
        let tail = text[boundary..].to_owned();
        let mut reparsed = syslumen::model::parse(&head);
        if let TraceText::Owned(owned) = &mut reparsed.text {
            owned.push_str(&tail);
        }
        self.update_trace(reparsed);
    }

    pub(super) fn start_follow(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(trace) = Arc::get_mut(&mut self.session.trace)
            && matches!(&trace.text, TraceText::Mapped(_))
        {
            // A mapped file cannot grow in place: copy it once so appended
            // bytes can be parsed incrementally.
            let owned = trace.text.as_str().to_owned();
            trace.text = TraceText::Owned(owned);
        }
        self.trim_partial_line();
        let len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        self.session.last_len = len;
        self.session.follow_state =
            Some(AppendState::from_trace(&self.session.trace, len as usize));
        self.session.follow_generation += 1;
        self.spawn_follow(path, cx);
    }

    pub(super) fn spawn_follow(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let generation = self.session.follow_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let state = this.update(cx, |this, _| {
                    (this.session.follow && this.session.follow_generation == generation)
                        .then_some(this.session.last_len)
                });
                let Ok(Some(last_len)) = state else {
                    break;
                };

                let read_path = path.clone();
                let len = cx
                    .background_executor()
                    .spawn(async move {
                        std::fs::metadata(&read_path)
                            .map(|meta| meta.len())
                            .unwrap_or(0)
                    })
                    .await;
                if len == last_len {
                    continue;
                }

                let shrunk = len < last_len;
                let read_path = path.clone();
                let bytes = if shrunk {
                    Vec::new()
                } else {
                    cx.background_executor()
                        .spawn(async move {
                            use std::io::{Read, Seek, SeekFrom};
                            let mut file = std::fs::File::open(&read_path)?;
                            file.seek(SeekFrom::Start(last_len))?;
                            let mut buffer = Vec::new();
                            file.read_to_end(&mut buffer)?;
                            Ok::<_, std::io::Error>(buffer)
                        })
                        .await
                        .unwrap_or_default()
                };
                let valid = match std::str::from_utf8(&bytes) {
                    Ok(_) => bytes.len(),
                    Err(err) => err.valid_up_to(),
                };
                if !shrunk && valid == 0 {
                    continue;
                }
                let chunk = std::str::from_utf8(&bytes[..valid])
                    .unwrap_or_default()
                    .to_owned();
                let consumed = valid as u64;

                let outcome = this
                    .update(cx, |this, cx| {
                        if !(this.session.follow && this.session.follow_generation == generation) {
                            return None;
                        }
                        if !shrunk && this.append_live_chunk(&chunk) {
                            crate::log::debug(format_args!(
                                "follow: parsed {} new bytes",
                                consumed
                            ));
                            this.session.last_len += consumed;
                            // Keep jumping to the newest event only while
                            // the user is at the bottom; scrolling up
                            // pauses the jump and reading resumes.
                            if !this.session.visible.is_empty() && this.at_bottom() {
                                this.ui.scroll_handle.scroll_to_item(
                                    this.session.visible.len() - 1,
                                    ScrollStrategy::Bottom,
                                );
                            }
                            cx.notify();
                            return Some(true);
                        }
                        Some(false)
                    })
                    .unwrap_or(None);
                match outcome {
                    None => break,
                    Some(true) => continue,
                    Some(false) => {}
                }

                // Fallback: the file shrank or the trace cannot grow in place.
                crate::log::debug(format_args!("follow: full reload of {} bytes", len));
                let read_path = path.clone();
                let parsed = cx
                    .background_executor()
                    .spawn(async move { syslumen::model::parse_file(&read_path) })
                    .await;
                let Ok(trace) = parsed else {
                    continue;
                };
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.session.follow && this.session.follow_generation == generation {
                            this.session.last_len = len;
                            this.update_trace(trace);
                            this.trim_partial_line();
                            this.session.follow_state =
                                Some(AppendState::from_trace(&this.session.trace, len as usize));
                            if !this.session.visible.is_empty() && this.at_bottom() {
                                this.ui.scroll_handle.scroll_to_item(
                                    this.session.visible.len() - 1,
                                    ScrollStrategy::Bottom,
                                );
                            }
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Appends one decoded chunk to the open trace and refreshes the views.
    /// Returns whether anything was parsed. Shared by file follow and stdin.
    pub(super) fn append_live_chunk(&mut self, chunk: &str) -> bool {
        let events_before = self.session.trace.events.len();
        let mut appended = false;
        if let Some(trace) = Arc::get_mut(&mut self.session.trace)
            && matches!(&trace.text, TraceText::Owned(_))
        {
            if self.session.follow_state.is_none() {
                self.session.follow_state = Some(AppendState::from_trace(
                    trace,
                    self.session.last_len as usize,
                ));
            }
            if let Some(state) = self.session.follow_state.as_mut() {
                appended = trace.append(chunk, state);
            }
        }
        if appended {
            if let Some(max) = self.session.trace.events[events_before..]
                .iter()
                .map(|event| event.t_ns)
                .max()
            {
                self.session.t_max = self.session.t_max.max(max);
            }
            if self.can_extend_visible() {
                self.extend_visible(events_before);
            } else {
                self.apply_filter();
            }
            self.extend_summary(events_before);
            self.extend_insights(events_before);
        }
        appended
    }

    /// Attaches a stdin stream (from the GUI entry point) and follows it.
    pub fn follow_stdin(&mut self, rx: std::sync::mpsc::Receiver<String>, cx: &mut Context<Self>) {
        self.session.stdin_rx = Some(rx);
        self.start_stdin_follow(cx);
    }

    /// Follows stdin: chunks arrive from the reader thread and are appended
    /// like a growing file until the pipe closes.
    pub(super) fn start_stdin_follow(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.session.stdin_rx.take() else {
            return;
        };
        self.session.stdin_streaming = true;
        self.trim_partial_line();
        let len = self.session.trace.text.as_str().len();
        self.session.last_len = len as u64;
        self.session.follow_state = Some(AppendState::from_trace(&self.session.trace, len));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let mut chunks = Vec::new();
                let mut ended = false;
                loop {
                    match rx.try_recv() {
                        Ok(chunk) => chunks.push(chunk),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            ended = true;
                            break;
                        }
                    }
                }
                let keep_going = this.update(cx, |this, cx| {
                    if !this.session.stdin_streaming {
                        return false;
                    }
                    let mut appended = false;
                    for chunk in &chunks {
                        appended |= this.append_live_chunk(chunk);
                        this.session.last_len += chunk.len() as u64;
                    }
                    if appended {
                        if !this.session.visible.is_empty() && this.at_bottom() {
                            this.ui.scroll_handle.scroll_to_item(
                                this.session.visible.len() - 1,
                                ScrollStrategy::Bottom,
                            );
                        }
                        cx.notify();
                    }
                    !ended
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
            this.update(cx, |this, _| this.session.stdin_streaming = false)
                .ok();
        })
        .detach();
    }
}
