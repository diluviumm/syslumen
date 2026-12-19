use super::*;

impl SyslumenApp {
    pub(super) fn toggle_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut bookmarks = (*self.bookmarks).clone();
        if !bookmarks.remove(&index) {
            bookmarks.insert(index);
        }
        self.bookmarks = Arc::new(bookmarks);
        self.persist_bookmarks();
        if self.bookmarked_only {
            self.apply_filter();
        }
        cx.notify();
    }

    pub(super) fn file_key(&self) -> Option<String> {
        self.follow_path
            .as_ref()
            .map(|path| path.display().to_string())
            .or_else(|| self.settings.window.last_file.clone())
    }

    pub(super) fn persist_bookmarks(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        let mut list: Vec<usize> = self.bookmarks.iter().copied().collect();
        list.sort_unstable();
        if list.is_empty() {
            self.settings.bookmarks.remove(&key);
        } else {
            self.settings.bookmarks.insert(key, list);
        }
        self.settings.save();
    }

    pub(super) fn restore_bookmarks(&mut self, key: &str) {
        let saved = self
            .settings
            .bookmarks
            .get(key)
            .cloned()
            .unwrap_or_default();
        let valid = saved
            .into_iter()
            .filter(|&index| index < self.trace.events.len())
            .collect();
        self.bookmarks = Arc::new(valid);
    }

    pub(super) fn save_current_filter(&mut self, cx: &mut Context<Self>) {
        let mut label = if self.query.is_empty() {
            "all events".to_owned()
        } else {
            self.query.clone()
        };
        if self.errors_only {
            label.push_str(" + errors");
        }
        let min_duration = self
            .custom_duration
            .unwrap_or(MIN_DURATIONS[self.min_duration_index]);
        if min_duration > 0 {
            label.push_str(&format!(" + >= {}", Self::format_dur(Some(min_duration))));
        }
        let saved = SavedFilter {
            label,
            query: self.query.clone(),
            errors_only: self.errors_only,
            min_duration_index: self.min_duration_index,
        };
        if !self.settings.saved_filters.contains(&saved) {
            self.settings.saved_filters.push(saved);
            self.settings.save();
        }
        cx.notify();
    }

    pub(super) fn apply_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(saved) = self.settings.saved_filters.get(index).cloned() {
            self.query = saved.query;
            self.errors_only = saved.errors_only;
            self.min_duration_index = saved.min_duration_index;
            self.apply_filter();
            cx.notify();
        }
    }

    pub(super) fn delete_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.settings.saved_filters.len() {
            self.settings.saved_filters.remove(index);
            self.settings.save();
            cx.notify();
        }
    }

    pub(super) fn restore_notes(&mut self, key: &str) {
        let mut notes = self.settings.notes.get(key).cloned().unwrap_or_default();
        notes.retain(|&index, _| index < self.trace.events.len());
        self.notes = notes;
    }

    pub(super) fn persist_notes(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        if self.notes.is_empty() {
            self.settings.notes.remove(&key);
        } else {
            self.settings.notes.insert(key, self.notes.clone());
        }
        self.settings.save();
    }

    pub(super) fn save_note(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected else {
            return;
        };
        let text = self.note_buffer.trim().to_owned();
        if text.is_empty() {
            self.notes.remove(&index);
        } else {
            self.notes.insert(index, text);
        }
        self.persist_notes();
        cx.notify();
    }

    pub(super) fn set_export_format(&mut self, format: ExportFormat) {
        self.settings.export_format = format;
        self.settings.save();
        self.show_export_menu = false;
    }

    pub(super) fn set_column_width(&mut self, index: usize, width: f32) {
        if let Some(slot) = self.settings.table.column_widths.get_mut(index) {
            *slot = width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        }
    }

    pub(super) fn reset_layout(&mut self) {
        self.settings.table.detail_width = 320.0;
        self.settings.table.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.settings.table.args_width = Settings::default().table.args_width;
        self.settings.save();
    }

    pub(super) fn set_palette_color(&mut self, role: &str, color: u32) {
        self.settings
            .colors
            .palette_overrides
            .insert(role.to_owned(), format!("#{color:06x}"));
        self.settings.save();
        theme::set_overrides(parse_palette_overrides(
            &self.settings.colors.palette_overrides,
        ));
    }

    pub(super) fn reset_palette(&mut self) {
        self.settings.colors.palette_overrides.clear();
        self.settings.save();
        theme::set_overrides(Vec::new());
    }

    pub(super) fn reset_columns(&mut self) {
        self.settings.table.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.settings.save();
    }

    pub(super) fn resize_by(&mut self, index: usize, delta: f32, limit: Option<f32>) {
        if index == 5 {
            let mut width = self.settings.table.args_width + delta;
            if let Some(limit) = limit {
                width = width.min(limit);
            }
            self.settings.table.args_width = width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
            return;
        }
        let current = self
            .settings
            .table
            .column_widths
            .get(index)
            .copied()
            .unwrap_or(0.0);
        let mut width = current + delta;
        if let Some(limit) = limit {
            width = width.min(limit);
        }
        self.set_column_width(index, width);
    }

    /// Coalesces settings writes, for example while a window is resized.
    pub(super) fn save_settings_soon(&mut self, cx: &mut Context<Self>) {
        self.settings_generation += 1;
        self.settings_pending = true;
        let generation = self.settings_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.settings_generation == generation {
                    this.settings_pending = false;
                    this.settings.save();
                }
            });
        })
        .detach();
    }

    pub(super) fn track_window_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.bounds().size;
        let size = (bounds.width.as_f32(), bounds.height.as_f32());
        if size == self.last_window {
            return;
        }
        self.last_window = size;
        self.settings.window.width = size.0;
        self.settings.window.height = size.1;
        self.save_settings_soon(cx);
    }
}
