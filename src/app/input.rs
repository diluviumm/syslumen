use super::*;

/// Rows a Page Up / Page Down jump moves the selection.
const PAGE_ROWS: usize = 20;

impl SyslumenApp {
    pub(super) fn on_note_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.note_buffer.pop();
            }
            "escape" => {
                self.note_buffer = self
                    .selected
                    .and_then(|index| self.notes.get(&index).cloned())
                    .unwrap_or_default();
                self.note_focused = false;
                window.focus(&self.root_focus, cx);
            }
            "enter" => {
                self.note_focused = false;
                self.save_note(cx);
            }
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.note_buffer.push_str(&pasted);
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.note_buffer.push_str(text);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn on_settings_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "backspace" => {
                self.settings_search.pop();
            }
            _ => {
                if let Some(text) = &event.keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.settings_search.push_str(text);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn on_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((start_x, start_width)) = self.resizing_pane {
            let delta = event.position.x.as_f32() - start_x;
            self.settings.table.detail_width = (start_width - delta).clamp(220.0, 720.0);
            cx.notify();
            return;
        }
        let Some((index, last_x)) = self.resizing else {
            return;
        };
        let window_width = window.bounds().size.width.as_f32();
        // Normalize first so a drag always matches what is on screen.
        let (fitted, fitted_args) = fit_columns(
            self.settings.table.column_widths,
            self.settings.table.args_width,
            window_width,
            &self.settings.table.visible_columns(),
        );
        self.settings.table.column_widths = fitted;
        self.settings.table.args_width = fitted_args;
        let x = event.position.x.as_f32();
        let limit = column_limit(
            window_width,
            &self.settings.table.column_widths,
            self.settings.table.args_width,
            index,
            &self.settings.table.visible_columns(),
        );
        self.resize_by(index, x - last_x, Some(limit));
        self.resizing = Some((index, x));
        cx.notify();
    }

    pub(super) fn on_root_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A brush whose release landed outside the chart is dropped here.
        self.timeline_brush.set(None);
        if self.resizing.take().is_some() || self.resizing_pane.take().is_some() {
            self.settings.save();
            cx.notify();
        }
    }

    pub(super) fn on_timeline_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut dirty = false;
        if let Some((anchor, _)) = self.timeline_brush.get() {
            self.timeline_brush
                .set(Some((anchor, event.position.x.as_f32())));
            dirty = true;
        }
        let hovered = self.hovered_at(event.position);
        if hovered != self.hovered {
            self.hovered = hovered;
            dirty = true;
        }
        if dirty {
            cx.notify();
        }
    }

    pub(super) fn on_timeline_click(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (left, width, _, _) = self.timeline_geometry.get();
        if width <= 0.0 {
            return;
        }
        let x = event.position.x.as_f32();
        if x < left || x > left + width {
            return;
        }
        // Nothing is applied yet: a drag brushes a range, a click selects.
        self.timeline_brush.set(Some((x, x)));
        cx.notify();
    }

    pub(super) fn on_timeline_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((anchor, _)) = self.timeline_brush.take() else {
            return;
        };
        let x = event.position.x.as_f32();
        let (left, width, start, end) = self.timeline_geometry.get();
        if let Some((from, to)) = timeline::brush_range(left, width, start, end, anchor, x) {
            self.time_range = Some((from, to));
            self.apply_filter();
            cx.notify();
            return;
        }
        // Too short to be a brush: treat it as a click on the nearest event.
        if width <= 0.0 || x < left || x > left + width {
            return;
        }
        let fraction = ((x - left) / width) as f64;
        let time = start + fraction * (end - start);
        if let Some(index) = self.nearest_event(time) {
            self.selected = Some(index);
            self.note_buffer = self.notes.get(&index).cloned().unwrap_or_default();
            self.tab = Tab::Events;
            cx.notify();
        }
    }

    /// Selects one event by its index in the trace, keeping the note buffer in
    /// sync. Used by clicks and by keyboard focus entering the table.
    pub(super) fn select_event(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = Some(index);
        self.copied = false;
        self.note_buffer = self.notes.get(&index).cloned().unwrap_or_default();
        cx.notify();
    }

    /// Cycles a column through ascending, descending and off. With shift the
    /// column becomes the secondary key instead of the primary one.
    pub(super) fn cycle_sort(&mut self, column: SortColumn, shift: bool, cx: &mut Context<Self>) {
        let secondary = shift && self.sort.is_some();
        let current = if secondary {
            self.sort_secondary
        } else {
            self.sort
        };
        let next = match current {
            Some((active, ascending)) if active == column => {
                if ascending {
                    Some((column, false))
                } else {
                    None
                }
            }
            _ => Some((column, true)),
        };
        if secondary {
            self.sort_secondary = next;
        } else {
            self.sort = next;
        }
        // The secondary key only makes sense behind a primary one, and never
        // repeats it.
        let primary = self.sort.map(|(column, _)| column);
        if primary.is_none() || self.sort_secondary.map(|(column, _)| column) == primary {
            self.sort_secondary = None;
        }
        self.apply_filter();
        cx.notify();
    }

    /// Left click on a table row: a plain click selects, ctrl toggles the row
    /// in the multi selection and shift extends from the anchor over the
    /// visible order.
    pub(super) fn on_row_click(
        &mut self,
        index: usize,
        position: usize,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if shift {
            if let Some(anchor) = self.selected {
                let range = selection_range(&self.visible, anchor, position);
                self.multi.extend(range);
            }
        } else if ctrl {
            if !self.multi.remove(&index) {
                self.multi.insert(index);
            }
        } else {
            self.multi.clear();
        }
        self.select_event(index, cx);
    }

    pub(super) fn select_visible(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let index = index.min(self.visible.len() - 1);
        self.selected = Some(self.visible[index] as usize);
        self.copied = false;
        self.note_buffer = self
            .selected
            .and_then(|selected| self.notes.get(&selected).cloned())
            .unwrap_or_default();
        self.scroll_handle
            .scroll_to_item(index, ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let len = self.visible.len() as isize;
        let current = self
            .selected
            .and_then(|selected| self.visible.iter().position(|&i| i as usize == selected))
            .map(|position| position as isize);
        let index = match current {
            Some(position) => (position + delta).clamp(0, len - 1),
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        } as usize;
        self.select_visible(index, cx);
    }

    pub(super) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A shortcut being recorded takes the next key.
        if let Some(action) = self.capturing_shortcut {
            self.capture_key(action, event, cx);
            return;
        }
        // An open context menu or a multi-row selection clears on Escape
        // before anything else.
        if event.keystroke.key.as_str() == "escape"
            && (self.context_menu.is_some() || !self.multi.is_empty())
        {
            self.context_menu = None;
            self.multi.clear();
            cx.notify();
            return;
        }
        // The command palette owns the keyboard while it is open.
        if self.show_palette {
            self.on_palette_key(event, cx);
            return;
        }
        // An open modal owns the keyboard: only Escape does something.
        if self.modal_open() {
            if event.keystroke.key.as_str() == "escape" {
                self.show_help = false;
                self.show_settings = false;
                self.show_export_menu = false;
                self.settings_search.clear();
                // The modal's controls are gone: give the keyboard back to the
                // main view instead of leaving focus on a removed element.
                window.focus(&self.root_focus, cx);
                cx.notify();
            }
            return;
        }
        if self.focus.is_focused(window)
            || self.command_focus.is_focused(window)
            || self.note_focus.is_focused(window)
            || self.duration_focus.is_focused(window)
        {
            return;
        }
        if self.note_focused && !self.note_focus.is_focused(window) {
            self.note_focused = false;
        }
        let keystroke = &event.keystroke;
        let typed = keystroke
            .key_char
            .as_deref()
            .unwrap_or(keystroke.key.as_str());
        match typed {
            "k" if keystroke.modifiers.control => {
                self.show_palette = true;
                self.palette_query.clear();
                self.palette_selected = 0;
            }
            "j" | "down" => self.move_selection(1, cx),
            "k" | "up" => self.move_selection(-1, cx),
            "home" => self.select_visible(0, cx),
            "end" => self.select_visible(usize::MAX, cx),
            "left" if keystroke.modifiers.alt => self.filter_history_back(cx),
            "right" if keystroke.modifiers.alt => self.filter_history_forward(cx),
            "g" if keystroke.modifiers.shift => self.select_visible(usize::MAX, cx),
            "G" => self.select_visible(usize::MAX, cx),
            "g" => self.select_visible(0, cx),
            "pageup" => self.move_selection(-(PAGE_ROWS as isize), cx),
            "pagedown" => self.move_selection(PAGE_ROWS as isize, cx),
            "1" => {
                self.tab = Tab::Events;
                cx.notify();
            }
            "2" => {
                self.tab = Tab::Timeline;
                cx.notify();
            }
            "3" => {
                self.tab = Tab::Summary;
                cx.notify();
            }
            "4" => {
                self.tab = Tab::Diff;
                cx.notify();
            }
            "5" => {
                self.tab = Tab::Flame;
                cx.notify();
            }
            "escape" => {
                if self.selected.is_some() {
                    self.selected = None;
                    self.copied = false;
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.apply_filter();
                }
                cx.notify();
            }
            _ => {
                if let Some(action) = self.action_for(typed) {
                    self.perform_action(action, window, cx);
                }
            }
        }
    }

    pub(super) fn key_for(&self, action: &str) -> String {
        self.settings
            .keymap
            .get(action)
            .cloned()
            .unwrap_or_else(|| default_key(action).to_owned())
    }

    pub(super) fn action_for(&self, key: &str) -> Option<&'static str> {
        SHORTCUTS
            .iter()
            .map(|(id, _, _)| *id)
            .find(|id| self.key_for(id) == key)
    }

    pub(super) fn perform_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            "search" => window.focus(&self.focus, cx),
            "help" => {
                self.show_help = !self.show_help;
                self.show_settings = false;
                cx.notify();
            }
            "bookmark" => {
                let targets: Vec<usize> = if self.multi.is_empty() {
                    self.selected.into_iter().collect()
                } else {
                    let mut list: Vec<usize> = self.multi.iter().copied().collect();
                    list.sort_unstable();
                    list
                };
                if !targets.is_empty() {
                    // All-or-nothing: if every target is bookmarked, remove them.
                    let add = !targets.iter().all(|index| self.bookmarks.contains(index));
                    self.set_bookmarks(&targets, add);
                    cx.notify();
                }
            }
            "note" => {
                if self.selected.is_some() {
                    window.focus(&self.note_focus, cx);
                }
            }
            "copy" => {
                if !self.multi.is_empty() {
                    let mut indices: Vec<usize> = self.multi.iter().copied().collect();
                    indices.sort_unstable();
                    let text = self.trace.text.as_str();
                    let joined = indices
                        .iter()
                        .filter_map(|&index| self.trace.events.get(index))
                        .map(|event| event.raw.as_str(text))
                        .collect::<Vec<_>>()
                        .join("\n");
                    cx.write_to_clipboard(ClipboardItem::new_string(joined));
                    self.copied = true;
                    cx.notify();
                } else if let Some(index) = self.selected {
                    let raw = self.trace.events[index]
                        .raw
                        .as_str(self.trace.text.as_str())
                        .to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(raw));
                    self.copied = true;
                    cx.notify();
                }
            }
            "errors" => {
                self.errors_only = !self.errors_only;
                self.apply_filter();
                cx.notify();
            }
            "duration" => {
                self.min_duration_index = (self.min_duration_index + 1) % MIN_DURATIONS.len();
                self.apply_filter();
                cx.notify();
            }
            "bookmarks_only" => {
                self.bookmarked_only = !self.bookmarked_only;
                self.apply_filter();
                cx.notify();
            }
            "notes_only" => {
                self.notes_only = !self.notes_only;
                self.apply_filter();
                cx.notify();
            }
            "follow" => self.toggle_follow(cx),
            "open" => self.pick_file(cx),
            "settings" => {
                self.show_settings = !self.show_settings;
                self.show_help = false;
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn capture_key(
        &mut self,
        action: &'static str,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = event
            .keystroke
            .key_char
            .clone()
            .unwrap_or_else(|| event.keystroke.key.clone());
        if key == "escape" {
            self.capturing_shortcut = None;
            cx.notify();
            return;
        }
        if RESERVED_KEYS.contains(&key.as_str())
            || matches!(
                key.as_str(),
                "shift" | "control" | "alt" | "super" | "platform" | "function" | "capslock"
            )
        {
            return;
        }
        for (id, _, _) in SHORTCUTS {
            if *id != action && self.key_for(id) == key {
                self.settings.keymap.remove(*id);
            }
        }
        self.settings.keymap.insert(action.to_owned(), key);
        self.settings.save();
        self.capturing_shortcut = None;
        cx.notify();
    }

    pub(super) fn on_duration_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.duration_input.pop();
            }
            "escape" => {
                self.duration_input.clear();
                window.focus(&self.root_focus, cx);
            }
            "enter" => {
                if let Ok(value) = self.duration_input.parse::<u64>() {
                    self.custom_duration = Some(value.saturating_mul(1000));
                }
                window.focus(&self.root_focus, cx);
                self.apply_filter();
            }
            _ => {
                if let Some(text) = &keystroke.key_char
                    && text.chars().all(|c| c.is_ascii_digit())
                    && self.duration_input.len() < 9
                {
                    self.duration_input.push_str(text);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn on_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let mut changed = false;
        match keystroke.key.as_str() {
            "backspace" => changed = self.query.pop().is_some(),
            "escape" => {
                if !self.query.is_empty() {
                    self.query.clear();
                    changed = true;
                }
                window.focus(&self.root_focus, cx);
            }
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.query.push_str(&pasted);
                        changed = true;
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.query.push_str(text);
                    changed = true;
                }
            }
        }
        if changed {
            self.schedule_filter(cx);
            cx.notify();
        }
    }

    pub(super) fn on_command_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.command.pop();
            }
            "escape" => {
                self.command.clear();
                window.focus(&self.root_focus, cx);
            }
            "enter" => self.run_command(cx),
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.command.push_str(&pasted);
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.command.push_str(text);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn run_command(&mut self, cx: &mut Context<Self>) {
        if self.running_command.is_some() {
            return;
        }
        let command = self.command.trim().to_owned();
        if command.is_empty() {
            return;
        }
        crate::log::info(format_args!("running under strace: {command}"));
        self.running_command = Some(command.clone());
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let run = command.clone();
            let result = cx
                .background_executor()
                .spawn(async move { syslumen::run::trace_command(&run) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.running_command = None;
                match result {
                    Ok((trace, status)) => {
                        this.load_trace(trace, format!("run: {command}").into());
                        if !status.success() {
                            this.error = Some(AppError::Command(format!(
                                "exited with {status}; the trace is still loaded"
                            )));
                        }
                    }
                    Err(err) => {
                        this.error =
                            Some(AppError::Command(format!("Could not run strace: {err}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Event indices between an anchor event and a target visible position
/// (inclusive). Falls back to the target alone when the anchor is not visible.
pub(super) fn selection_range(visible: &[u32], anchor: usize, target: usize) -> Vec<usize> {
    let Some(&target_event) = visible.get(target) else {
        return Vec::new();
    };
    let Some(anchor_pos) = visible.iter().position(|&event| event as usize == anchor) else {
        return vec![target_event as usize];
    };
    let (lo, hi) = (anchor_pos.min(target), anchor_pos.max(target));
    visible[lo..=hi]
        .iter()
        .map(|&event| event as usize)
        .collect()
}
