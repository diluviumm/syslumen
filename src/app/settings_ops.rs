use super::*;

/// Curated colors offered by the palette editor.
const SWATCHES: &[u32] = &[
    0x36c692, 0x4aa8ff, 0xb18cff, 0xff7b72, 0xffb454, 0x5ad1d1, 0xff9bd1, 0xa3e635, 0xf97316,
    0xe879f9, 0x22d3ee, 0xfacc15, 0x94a3b8, 0x64748b, 0x1b2229, 0xffffff, 0x8b98a9, 0x0f6b48,
];

impl SyslumenApp {
    pub(super) fn toggle_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut bookmarks = (*self.ui.bookmarks).clone();
        if !bookmarks.remove(&index) {
            bookmarks.insert(index);
        }
        self.ui.bookmarks = Arc::new(bookmarks);
        self.persist_bookmarks();
        if self.ui.bookmarked_only {
            self.apply_filter();
        }
        cx.notify();
    }

    /// Sets or clears the bookmark of every index at once (bulk selection).
    pub(super) fn set_bookmarks(&mut self, indices: &[usize], bookmarked: bool) {
        let mut bookmarks = (*self.ui.bookmarks).clone();
        for &index in indices {
            if bookmarked {
                bookmarks.insert(index);
            } else {
                bookmarks.remove(&index);
            }
        }
        self.ui.bookmarks = Arc::new(bookmarks);
        self.persist_bookmarks();
        if self.ui.bookmarked_only {
            self.apply_filter();
        }
    }

    /// Shows or hides one table column.
    pub(super) fn toggle_column(&mut self, column: ColumnId) {
        let mut columns = self.ui.settings.table.visible_columns();
        if let Some(position) = columns.iter().position(|candidate| *candidate == column) {
            columns.remove(position);
        } else {
            columns.push(column);
        }
        self.ui.settings.table.columns = columns;
    }

    /// Moves one table column one step left or right in the display order.
    pub(super) fn move_column(&mut self, column: ColumnId, delta: isize) {
        let mut columns = self.ui.settings.table.visible_columns();
        let Some(position) = columns.iter().position(|candidate| *candidate == column) else {
            return;
        };
        let target = (position as isize + delta).clamp(0, columns.len() as isize - 1) as usize;
        columns.swap(position, target);
        self.ui.settings.table.columns = columns;
    }

    pub(super) fn file_key(&self) -> Option<String> {
        self.session
            .follow_path
            .as_ref()
            .map(|path| path.display().to_string())
            .or_else(|| self.ui.settings.window.last_file.clone())
    }

    pub(super) fn persist_bookmarks(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        let mut list: Vec<usize> = self.ui.bookmarks.iter().copied().collect();
        list.sort_unstable();
        if list.is_empty() {
            self.ui.settings.bookmarks.remove(&key);
        } else {
            self.ui.settings.bookmarks.insert(key, list);
        }
        self.ui.settings.save();
    }

    pub(super) fn restore_bookmarks(&mut self, key: &str) {
        let saved = self
            .ui
            .settings
            .bookmarks
            .get(key)
            .cloned()
            .unwrap_or_default();
        let valid = saved
            .into_iter()
            .filter(|&index| index < self.session.trace.events.len())
            .collect();
        self.ui.bookmarks = Arc::new(valid);
    }

    pub(super) fn save_current_filter(&mut self, cx: &mut Context<Self>) {
        let mut label = if self.session.query.is_empty() {
            "all events".to_owned()
        } else {
            self.session.query.clone()
        };
        if self.session.errors_only {
            label.push_str(" + errors");
        }
        let min_duration = self
            .session
            .custom_duration
            .unwrap_or(MIN_DURATIONS[self.session.min_duration_index]);
        if min_duration > 0 {
            label.push_str(&format!(" + >= {}", Self::format_dur(Some(min_duration))));
        }
        let saved = SavedFilter {
            label,
            query: self.session.query.clone(),
            errors_only: self.session.errors_only,
            min_duration_index: self.session.min_duration_index,
        };
        if !self.ui.settings.saved_filters.contains(&saved) {
            self.ui.settings.saved_filters.push(saved);
            self.ui.settings.save();
        }
        cx.notify();
    }

    pub(super) fn apply_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(saved) = self.ui.settings.saved_filters.get(index).cloned() {
            self.session.query = saved.query;
            self.session.errors_only = saved.errors_only;
            self.session.min_duration_index = saved.min_duration_index;
            self.apply_filter();
            cx.notify();
        }
    }

    pub(super) fn delete_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.ui.settings.saved_filters.len() {
            self.ui.settings.saved_filters.remove(index);
            self.ui.settings.save();
            cx.notify();
        }
    }

    pub(super) fn restore_notes(&mut self, key: &str) {
        let mut notes = self.ui.settings.notes.get(key).cloned().unwrap_or_default();
        notes.retain(|&index, _| index < self.session.trace.events.len());
        self.ui.notes = Arc::new(notes);
    }

    pub(super) fn persist_notes(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        if self.ui.notes.is_empty() {
            self.ui.settings.notes.remove(&key);
        } else {
            self.ui.settings.notes.insert(key, (*self.ui.notes).clone());
        }
        self.ui.settings.save();
    }

    pub(super) fn save_note(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.ui.selected else {
            return;
        };
        let text = self.ui.note_buffer.trim().to_owned();
        if text.is_empty() {
            Arc::make_mut(&mut self.ui.notes).remove(&index);
        } else {
            Arc::make_mut(&mut self.ui.notes).insert(index, text);
        }
        self.persist_notes();
        cx.notify();
    }

    pub(super) fn set_export_format(&mut self, format: ExportFormat) {
        self.ui.settings.export_format = format;
        self.ui.settings.save();
        self.ui.show_export_menu = false;
    }

    pub(super) fn set_column_width(&mut self, index: usize, width: f32) {
        if let Some(slot) = self.ui.settings.table.column_widths.get_mut(index) {
            *slot = width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        }
    }

    /// Writes the settings file to a location the user picks.
    pub(super) fn export_settings(&mut self, cx: &mut Context<Self>) {
        let text = serde_json::to_string_pretty(&self.ui.settings).unwrap_or_default();
        self.save_json_file(
            "Export settings",
            "syslumen-config.json",
            text,
            "Exported settings to",
            cx,
        );
    }

    /// Replaces the settings with a file the user picks.
    pub(super) fn import_settings(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error: Option<AppError> = None;
            match SelectedFiles::open_file()
                .title("Import settings")
                .accept_label("Open")
                .modal(true)
                .multiple(false)
                .filter(FileFilter::new("JSON").glob("*.json"))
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
            let imported = chosen.map(|path| {
                let parsed = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| Settings::from_json(&text));
                (path, parsed)
            });
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.session.error = Some(message);
                    cx.notify();
                    return;
                }
                let Some((path, parsed)) = imported else {
                    return;
                };
                match parsed {
                    Some(settings) => this.apply_imported_settings(settings, cx),
                    None => {
                        this.session.error = Some(AppError::File {
                            action: "Could not import",
                            path: path.display().to_string(),
                            message: "not a Syslumen settings file".to_owned(),
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn apply_imported_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.ui.settings = settings;
        self.ui.settings.save();
        theme::set_theme(self.ui.settings.colors.theme);
        theme::set_overrides(parse_palette_overrides(
            &self.ui.settings.colors.palette_overrides,
        ));
        self.reset_columns();
        self.apply_filter();
        self.set_status("Imported settings.", cx);
    }

    /// Back to factory defaults: settings, theme and palette overrides.
    pub(super) fn reset_all_settings(&mut self) {
        self.ui.settings = Settings::default();
        self.ui.settings.save();
        theme::set_theme(self.ui.settings.colors.theme);
        theme::set_overrides(Vec::new());
        self.reset_columns();
        self.apply_filter();
    }

    pub(super) fn reset_layout(&mut self) {
        self.ui.settings.table.detail_width = 320.0;
        self.ui.settings.table.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.ui.settings.table.args_width = Settings::default().table.args_width;
        self.ui.settings.save();
    }

    pub(super) fn set_palette_color(&mut self, role: &str, color: u32) {
        self.ui
            .settings
            .colors
            .palette_overrides
            .insert(role.to_owned(), format!("#{color:06x}"));
        self.ui.settings.save();
        theme::set_overrides(parse_palette_overrides(
            &self.ui.settings.colors.palette_overrides,
        ));
    }

    pub(super) fn reset_palette(&mut self) {
        self.ui.settings.colors.palette_overrides.clear();
        self.ui.settings.save();
        theme::set_overrides(Vec::new());
    }

    pub(super) fn reset_columns(&mut self) {
        self.ui.settings.table.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.ui.settings.save();
    }

    pub(super) fn resize_by(&mut self, index: usize, delta: f32, limit: Option<f32>) {
        if index == 5 {
            let mut width = self.ui.settings.table.args_width + delta;
            if let Some(limit) = limit {
                width = width.min(limit);
            }
            self.ui.settings.table.args_width = width.clamp(ARGS_MIN_WIDTH, MAX_COLUMN_WIDTH);
            return;
        }
        let current = self
            .ui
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
        self.ui.settings_generation += 1;
        self.ui.settings_pending = true;
        let generation = self.ui.settings_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.ui.settings_generation == generation {
                    this.ui.settings_pending = false;
                    this.ui.settings.save();
                }
            });
        })
        .detach();
    }

    pub(super) fn track_window_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.bounds();
        let now = (
            bounds.origin.x.as_f32(),
            bounds.origin.y.as_f32(),
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
        );
        if now != self.ui.last_window {
            self.ui.last_window = now;
            self.ui.settings.window.x = Some(now.0);
            self.ui.settings.window.y = Some(now.1);
            self.ui.settings.window.width = now.2;
            self.ui.settings.window.height = now.3;
            self.save_settings_soon(cx);
        }
        // Remember where the user is reading in each file.
        let top = self.ui.scroll_handle.0.borrow().base_handle.top_item();
        if top != self.ui.last_scroll {
            self.ui.last_scroll = top;
            if let Some(path) = &self.session.source_display {
                self.ui.settings.window.remember_scroll(path.clone(), top);
                self.save_settings_soon(cx);
            }
        }
        // Remember the tab and filter so restore_last can bring them back.
        if self.session.loaded {
            let session = LastSession {
                tab: Some(self.ui.tab.name().to_owned()),
                filter: self.session.query.clone(),
                errors_only: self.session.errors_only,
                min_duration_index: self.session.min_duration_index,
                custom_duration: self.session.custom_duration,
            };
            if session != self.ui.last_session {
                self.ui.last_session = session.clone();
                self.ui.settings.window.last_session = session;
                self.save_settings_soon(cx);
            }
        }
        // Offer a reload when the open file changed on disk (outside follow).
        if self.session.loaded
            && !self.session.follow
            && !self.session.reload_pending
            && let Some(path) = &self.session.follow_path
            && let Some(stamp) = trace_ops::file_stamp(path)
        {
            match self.session.source_stamp {
                None => self.session.source_stamp = Some(stamp),
                Some(old) if old != stamp => {
                    self.session.reload_pending = true;
                    cx.notify();
                }
                _ => {}
            }
        }
    }
}

impl SyslumenApp {
    pub(super) fn render_settings(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close_tip = self.tip("Close settings (Esc).", cx);
        let role_tip = self.tip("Edit this colour.", cx);
        let swatch_tip = self.tip("Use this colour.", cx);
        let key_tip = self.tip("Rebind this shortcut.", cx);
        let query = self.ui.settings_search.to_ascii_lowercase();
        let section = move |title: &'static str, body: Div| -> Option<Div> {
            settings_match(&query, title).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().child(title))
                    .child(body)
            })
        };
        // Chips whose action needs the context (file dialogs, notifications).
        let chip_action = |id: &'static str,
                           label: &'static str,
                           entity: Entity<Self>,
                           apply: fn(&mut Self, &mut Context<Self>)| {
            let key_entity = entity.clone();
            chip_style(id, label, false)
                .on_click(move |_, _, cx| {
                    entity.update(cx, apply);
                })
                .on_key_down({
                    let entity = key_entity;
                    move |event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            entity.update(cx, apply);
                        }
                    }
                })
        };

        let density = self.ui.settings.table.density;
        let table_columns = self.ui.settings.table.visible_columns();
        let mut listed_columns = table_columns.clone();
        for column in ColumnId::EVERY {
            if !listed_columns.contains(&column) {
                listed_columns.push(column);
            }
        }
        let theme_choice = self.ui.settings.colors.theme;
        let font_size = self.ui.settings.table.font_size;
        let delay = self.ui.settings.tooltip_delay_ms;
        let restore = self.ui.settings.window.restore_last;
        let path = Settings::path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "~/.config/syslumen/config.json".to_owned());

        div()
            .id("settings-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000cc))
            .p_4()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(620.))
                    .max_h_full()
                    .rounded_lg()
                    .bg(rgb(palette().panel))
                    .border_1()
                    .border_color(rgb(palette().border_strong))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(rgb(border()))
                            .child(div().text_base().child("Settings"))
                            .child(
                                    activate_button(
                                    div()
                                        .id("close-settings")
.tooltip(Self::tooltip_builder(close_tip.clone()))
.tooltip_show_delay(Self::tooltip_delay())
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(border()))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        true,
                                        |this, _cx| this.ui.show_settings = false,
                                    )
                                    .child("close"),
                            ),
                    )
                    .child(
                        div()
                            .px_4()
                            .pt_3()
                            .child(
                                div()
                                    .id("settings-search")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(bg()))
                                    .border_1()
                                    .border_color(rgb(border()))
                                    .text_xs()
                                    .track_focus(&self.ui.settings_search_focus)
                                    .role(Role::TextInput)
                                    .aria_label("Find a setting")
                                    .on_key_down(cx.listener(Self::on_settings_search_key_down))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        window.focus(&this.ui.settings_search_focus, cx);
                                        cx.notify();
                                    }))
                                    .text_color(rgb(if self.ui.settings_search.is_empty() {
                                        muted()
                                    } else {
                                        text()
                                    }))
                                    .child(if self.ui.settings_search.is_empty() {
                                        "find a setting...".to_owned()
                                    } else {
                                        format!("{}|", self.ui.settings_search)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .p_4()
                            .flex_1()
                            .id("settings-scroll")
                            .overflow_y_scroll()
                            .children(section(
                                "Text size",
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(chip(
                                        "font-small",
                                        "Small",
                                        font_size == 0,
                                        entity.clone(),
                                        |this| this.ui.settings.table.font_size = 0,
                                    ))
                                    .child(chip(
                                        "font-medium",
                                        "Medium",
                                        font_size == 1,
                                        entity.clone(),
                                        |this| this.ui.settings.table.font_size = 1,
                                    ))
                                    .child(chip(
                                        "font-large",
                                        "Large",
                                        font_size == 2,
                                        entity.clone(),
                                        |this| this.ui.settings.table.font_size = 2,
                                    ))
                                    .child(chip(
                                        "font-huge",
                                        "Extra large",
                                        font_size >= 3,
                                        entity.clone(),
                                        |this| this.ui.settings.table.font_size = 3,
                                    )),
                            ))
                            .children(section(
                                "Row density",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "density-compact",
                                        Density::Compact.label(),
                                        density == Density::Compact,
                                        entity.clone(),
                                        |this| this.ui.settings.table.density = Density::Compact,
                                    ))
                                    .child(chip(
                                        "density-comfortable",
                                        Density::Comfortable.label(),
                                        density == Density::Comfortable,
                                        entity.clone(),
                                        |this| this.ui.settings.table.density = Density::Comfortable,
                                    )),
                            ))
                            .children(section(
                                "Table columns",
                                div().flex().flex_col().gap_1().children(
                                    listed_columns.into_iter().map(|column| {
                                        let visible = table_columns.contains(&column);
                                        let (toggle_id, left_id, right_id) = match column {
                                            ColumnId::Time => (
                                                "column-time",
                                                "column-time-left",
                                                "column-time-right",
                                            ),
                                            ColumnId::Pid => (
                                                "column-pid",
                                                "column-pid-left",
                                                "column-pid-right",
                                            ),
                                            ColumnId::Syscall => (
                                                "column-syscall",
                                                "column-syscall-left",
                                                "column-syscall-right",
                                            ),
                                            ColumnId::Args => (
                                                "column-args",
                                                "column-args-left",
                                                "column-args-right",
                                            ),
                                            ColumnId::Result => (
                                                "column-result",
                                                "column-result-left",
                                                "column-result-right",
                                            ),
                                            ColumnId::Duration => (
                                                "column-duration",
                                                "column-duration-left",
                                                "column-duration-right",
                                            ),
                                            ColumnId::File => (
                                                "column-file",
                                                "column-file-left",
                                                "column-file-right",
                                            ),
                                        };
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(chip(
                                                toggle_id,
                                                column.label(),
                                                visible,
                                                entity.clone(),
                                                move |this| this.toggle_column(column),
                                            ))
                                            .child(chip(
                                                left_id,
                                                "‹",
                                                false,
                                                entity.clone(),
                                                move |this| this.move_column(column, -1),
                                            ))
                                            .child(chip(
                                                right_id,
                                                "›",
                                                false,
                                                entity.clone(),
                                                move |this| this.move_column(column, 1),
                                            ))
                                    }),
                                ),
                            ))
                            .children(section(
                                "Theme",
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(chip(
                                        "theme-dark",
                                        Theme::Dark.label(),
                                        theme_choice == Theme::Dark,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.colors.follow_system = false;
                                            this.ui.settings.colors.theme = Theme::Dark;
                                            theme::set_theme(Theme::Dark);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-light",
                                        Theme::Light.label(),
                                        theme_choice == Theme::Light,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.colors.follow_system = false;
                                            this.ui.settings.colors.theme = Theme::Light;
                                            theme::set_theme(Theme::Light);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-high-contrast",
                                        Theme::HighContrast.label(),
                                        theme_choice == Theme::HighContrast,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.colors.follow_system = false;
                                            this.ui.settings.colors.theme = Theme::HighContrast;
                                            theme::set_theme(Theme::HighContrast);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-color-blind",
                                        Theme::ColorBlind.label(),
                                        theme_choice == Theme::ColorBlind,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.colors.follow_system = false;
                                            this.ui.settings.colors.theme = Theme::ColorBlind;
                                            theme::set_theme(Theme::ColorBlind);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-follow-system",
                                        "Follow system",
                                        self.ui.settings.colors.follow_system,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.colors.follow_system =
                                                !this.ui.settings.colors.follow_system;
                                            let applied = if this.ui.settings.colors.follow_system {
                                                theme::system_preference()
                                                    .unwrap_or(this.ui.settings.colors.theme)
                                            } else {
                                                this.ui.settings.colors.theme
                                            };
                                            if this.ui.settings.colors.follow_system {
                                                this.ui.settings.colors.theme = applied;
                                            }
                                            theme::set_theme(applied);
                                        },
                                    )),
                            ))
                            .children(section(
                                "Colors",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(div().text_xs().text_color(rgb(muted())).child(
                                        "Click a color name, then pick a new color. Every screen follows these roles.",
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap_1()
                                            .children(super::theme::EDITABLE_ROLES.iter().enumerate().map(
                                                |(position, role)| {
                                                    let color = palette().get(role).unwrap_or(0);
                                                    let active =
                                                        self.ui.editing_color == Some(position);
                                                        activate_button(
                                                        div()
                                                            .id(("role", position as u32))
.tooltip(Self::tooltip_builder(role_tip.clone()))
.tooltip_show_delay(Self::tooltip_delay())
                                                            .flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded_md()
                                                            .border_1()
                                                            .border_color(rgb(if active {
                                                                accent()
                                                            } else {
                                                                border()
                                                            }))
                                                            .bg(rgba(tint(color)))
                                                            .text_xs()
                                                            .hover(|style| {
                                                                style.bg(rgb(palette().hover))
                                                            }),
                                                            entity.clone(),
                                                            true,
                                                            move |this, _cx| this.ui.editing_color = Some(position),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(10.))
                                                                .h(px(10.))
                                                                .rounded_full()
                                                                .bg(rgb(color)),
                                                        )
                                                        .child(role.to_string())
                                                },
                                            )),
                                    )
                                    .children(self.ui.editing_color.and_then(|index| {
                                        super::theme::EDITABLE_ROLES.get(index).map(|role| {
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap_1()
                                                .children(SWATCHES.iter().enumerate().map(
                                                    |(position, color)| {
                                                        let color = *color;
                                                        let role = (*role).to_owned();
                                                            activate_button(
                                                            div()
                                                                .id(("swatch", position as u32))
.tooltip(Self::tooltip_builder(swatch_tip.clone()))
.tooltip_show_delay(Self::tooltip_delay())
                                                                .w(px(20.))
                                                                .h(px(20.))
                                                                .rounded_md()
                                                                .border_1()
                                                                .border_color(rgb(border()))
                                                                .bg(rgb(color))
                                                                .hover(|style| {
                                                                    style.border_color(rgb(accent()))
                                                                }),
                                                                entity.clone(),
                                                                true,
                                                                move |this, _cx| this.set_palette_color(&role, color),
                                                            )
                                                    },
                                                ))
                                        })
                                    }))
                                    .child(chip(
                                        "reset-colors",
                                        "Reset colors",
                                        false,
                                        entity.clone(),
                                        |this| this.reset_palette(),
                                    )),
                            ))
                            .children(section(
                                "Table",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "reset-columns",
                                        "Reset column widths",
                                        false,
                                        entity.clone(),
                                        |this| this.reset_columns(),
                                    ))
                                    .child(chip(
                                        "reset-layout",
                                        "Reset panel layout",
                                        false,
                                        entity.clone(),
                                        |this| this.reset_layout(),
                                    ))
                                    .child(chip(
                                        "reset-all",
                                        "Reset all settings",
                                        false,
                                        entity.clone(),
                                        |this| this.reset_all_settings(),
                                    ))
                                    .child(chip(
                                        "reset-table",
                                        "Reset to the default table",
                                        false,
                                        entity.clone(),
                                        |this| {
                                            this.reset_columns();
                                            this.ui.sort = None;
                                            this.ui.sort_secondary = None;
                                            this.session.query.clear();
                                            this.session.errors_only = false;
                                            this.session.min_duration_index = 0;
                                            this.apply_filter();
                                        },
                                    )),
                            ))
                            .children(section(
                                "Keyboard shortcuts",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(rgb(muted())).child(
                                        "Click a key and press any key to change it. Esc cancels; reserved keys (arrows, Enter, Esc, 1-5, j/k) are ignored.",
                                    ))
                                    .children(SHORTCUTS.iter().enumerate().map(
                                        |(position, (action, _, label))| {
                                            let action_id = *action;
                                            let key = self.key_for(action);
                                            let capturing =
                                                self.ui.capturing_shortcut == Some(action_id);
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .text_xs()
                                                .child(div().flex_1().child(*label))
                                                .child(
                                                        activate_button(
                                                        div()
                                                            .id(("key", position as u32))
.tooltip(Self::tooltip_builder(key_tip.clone()))
.tooltip_show_delay(Self::tooltip_delay())
                                                            .px_2()
                                                            .py_1()
                                                            .rounded_md()
                                                            .border_1()
                                                            .border_color(rgb(if capturing {
                                                                accent()
                                                            } else {
                                                                border()
                                                            }))
                                                            .bg(rgb(if capturing {
                                                                palette().accent_bg
                                                            } else {
                                                                panel()
                                                            }))
                                                            .text_color(rgb(if capturing {
                                                                accent()
                                                            } else {
                                                                text()
                                                            }))
                                                            .hover(|style| {
                                                                style.bg(rgb(palette().hover))
                                                            }),
                                                            entity.clone(),
                                                            true,
                                                            move |this, _cx| this.ui.capturing_shortcut = Some(action_id),
                                                        )
                                                        .child(if capturing {
                                                            "press a key...".to_owned()
                                                        } else {
                                                            key
                                                        }),
                                                )
                                        },
                                    )),
                            ))
                            .children(section(
                                "Tooltip delay",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "tip-instant",
                                        "Instant",
                                        delay == 0,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.tooltip_delay_ms = 0;
                                            TOOLTIP_DELAY_MS.store(0, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-normal",
                                        "Normal (600 ms)",
                                        delay == 600,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.tooltip_delay_ms = 600;
                                            TOOLTIP_DELAY_MS.store(600, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-slow",
                                        "Slow (1.2 s)",
                                        delay == 1200,
                                        entity.clone(),
                                        |this| {
                                            this.ui.settings.tooltip_delay_ms = 1200;
                                            TOOLTIP_DELAY_MS.store(1200, Ordering::Relaxed);
                                        },
                                    )),
                            ))
                            .children(section(
                                "Restore the last trace on launch",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "restore-on",
                                        "On",
                                        restore,
                                        entity.clone(),
                                        |this| this.ui.settings.window.restore_last = true,
                                    ))
                                    .child(chip(
                                        "restore-off",
                                        "Off",
                                        !restore,
                                        entity.clone(),
                                        |this| this.ui.settings.window.restore_last = false,
                                    )),
                            ))
                            .children(section(
                                "Settings file",
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(chip_action(
                                        "settings-export",
                                        "Export settings...",
                                        entity.clone(),
                                        |this, cx| this.export_settings(cx),
                                    ))
                                    .child(chip_action(
                                        "settings-import",
                                        "Import settings...",
                                        entity.clone(),
                                        |this, cx| this.import_settings(cx),
                                    )),
                            ))
                            .children(section(
                                "About",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(rgb(muted()))
                                    .child(format!(
                                        "Syslumen {} - MIT license",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .child(format!("Repository: {}", env!("CARGO_PKG_REPOSITORY")))
                                    .child(
                                        "A native syscall trace explorer built with Rust and GPUI.",
                                    ),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(muted()))
                                    .child(format!("Saved to {path}")),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// True when a Settings section title matches the search text.
fn settings_match(query: &str, title: &str) -> bool {
    let query = query.to_ascii_lowercase();
    query.is_empty() || title.to_ascii_lowercase().contains(&query)
}

/// The pill style shared by every settings chip.
fn chip_style(id: &'static str, label: &'static str, active: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active { accent() } else { border() }))
        .bg(rgb(if active { palette().accent_bg } else { panel() }))
        .text_color(rgb(if active {
            palette().accent_soft
        } else {
            text()
        }))
        .hover(|style| style.bg(rgb(palette().hover)))
        .tab_stop(true)
        .focus(|style| style.border_color(rgb(accent())))
        .child(label)
}

/// A settings chip: a click or Enter/Space runs `apply` and saves.
fn chip<F>(
    id: &'static str,
    label: &'static str,
    active: bool,
    entity: Entity<SyslumenApp>,
    apply: F,
) -> impl IntoElement
where
    F: Fn(&mut SyslumenApp) + Clone + 'static,
{
    let key_entity = entity.clone();
    let key_apply = apply.clone();
    chip_style(id, label, active)
        .on_click(move |_, _, cx| {
            entity.update(cx, |this, cx| {
                apply(this);
                this.ui.settings.save();
                cx.notify();
            });
        })
        .on_key_down({
            let entity = key_entity;
            move |event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    entity.update(cx, |this, cx| {
                        key_apply(this);
                        this.ui.settings.save();
                        cx.notify();
                    });
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use super::settings_match;

    #[test]
    fn settings_search_matches_titles() {
        assert!(settings_match("", "Theme"));
        assert!(settings_match("theme", "Theme"));
        assert!(settings_match("THE", "Theme"));
        assert!(!settings_match("colors", "Theme"));
        assert!(settings_match("key", "Keyboard shortcuts"));
    }
}
