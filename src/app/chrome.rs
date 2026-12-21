//! Window chrome: header, tabs, footer and the filter bar.

use super::*;

impl SyslumenApp {
    pub(super) fn render_header(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = self.session.label.clone();
        let stats = self.session.trace.stats;
        let modal = self.modal_open();
        let tip_open = self.tip("Open a trace file from disk.", cx);
        let tip_settings = self.tip(
            "Settings: row density, tooltip delay and restoring the last trace.",
            cx,
        );
        let tip_help = self.tip("Open help: concepts, colors, filters and shortcuts.", cx);
        let tip_home = self.tip("Back to the home screen.", cx);
        let summary = &self.session.summary;
        let event_count = self.session.trace.events.len();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(border()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(self.session.loaded.then(|| {
                        div()
                            .id("home")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgba(tint(accent())))
                            .text_xs()
                            .text_color(rgb(accent()))
                            .hover(|style| style.bg(rgb(palette().accent_hover)))
                            .tooltip(Self::tooltip_builder(tip_home))
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| this.go_home(cx));
                                }
                            })
                            .child("home")
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(div().text_color(rgb(text())).truncate().child(
                                if self.session.loading {
                                    "opening...".to_owned()
                                } else {
                                    label.to_string()
                                },
                            ))
                            .children(
                                self.session
                                    .source_display
                                    .as_deref()
                                    .filter(|_| !self.session.loading)
                                    .map(|path| {
                                        div().text_color(rgb(muted())).truncate().child(
                                            std::path::Path::new(path)
                                                .parent()
                                                .map(|dir| dir.display().to_string())
                                                .unwrap_or_else(|| path.to_owned()),
                                        )
                                    }),
                            ),
                    )
                    .children(self.ui.status.as_ref().map(|(message, _)| {
                        div()
                            .text_xs()
                            .text_color(rgb(accent()))
                            .child(message.clone())
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .children(self.session.loaded.then(|| {
                        let stat = |value: String, label: &'static str, color: u32| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(rgba(tint(color)))
                                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(color)))
                                .child(div().text_xs().text_color(rgb(text())).child(value))
                                .child(div().text_xs().text_color(rgb(muted())).child(label))
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(stat(event_count.to_string(), "events", accent()))
                            .child(stat(
                                summary.syscalls.to_string(),
                                "syscalls",
                                palette().cat_file,
                            ))
                            .child(stat(summary.errors.to_string(), "errors", error_text()))
                            .child(stat(
                                stats.unparsed.to_string(),
                                "unparsed",
                                if stats.unparsed > 0 {
                                    palette().warning
                                } else {
                                    muted()
                                },
                            ))
                    }))
                    .child(Self::activate(
                        div()
                            .id("open-file")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette().button))
                            .bg(rgba(tint(palette().button)))
                            .text_color(rgb(palette().button))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_open.clone()))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.pick_file(cx);
                                    });
                                }
                            })
                            .child("Open...")
                            .role(Role::Button)
                            .aria_label("Open a trace file"),
                        entity.clone(),
                        !modal,
                        |this, cx| this.pick_file(cx),
                    ))
                    .child(Self::activate(
                        div()
                            .id("settings-button")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette().button))
                            .bg(rgba(tint(palette().button)))
                            .text_color(rgb(palette().button))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_settings))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.ui.show_settings = !this.ui.show_settings;
                                        this.ui.show_help = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .child("settings")
                            .role(Role::Button)
                            .aria_label("Open settings"),
                        entity.clone(),
                        !modal,
                        |this, _cx| {
                            this.ui.show_settings = !this.ui.show_settings;
                            this.ui.show_help = false;
                        },
                    ))
                    .child(Self::activate(
                        div()
                            .id("help-button")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgba(tint(accent())))
                            .text_color(rgb(accent()))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_help))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.ui.show_help = !this.ui.show_help;
                                        this.ui.show_settings = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .child("? help")
                            .role(Role::Button)
                            .aria_label("Open help")
                            .aria_keyshortcuts("?"),
                        entity.clone(),
                        !modal,
                        |this, _cx| {
                            this.ui.show_help = !this.ui.show_help;
                            this.ui.show_settings = false;
                        },
                    )),
            );
        header.into_any_element()
    }
    pub(super) fn render_tabs(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modal = self.modal_open();
        let active_tab = self.ui.tab;
        let tip_events = self.tip(
            "Table of every syscall: time, thread, syscall, arguments, result, duration.",
            cx,
        );
        let tip_timeline = self.tip(
            "Syscalls over time, one lane per thread. Use the zoom controls.",
            cx,
        );
        let tip_summary = self.tip(
            "Syscalls ranked by how often they run and how much time they take.",
            cx,
        );
        let tip_diff = self.tip(
            "Compare the open trace against a second one, syscall by syscall.",
            cx,
        );
        let tip_flame = self.tip("Time in each call stack, from the strace -k stacks.", cx);
        let tab_bar = div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(border()))
            .child(Self::tab_button(
                entity.clone(),
                "tab-events",
                "Events",
                Tab::Events,
                active_tab,
                tip_events,
                !modal,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-timeline",
                "Timeline",
                Tab::Timeline,
                active_tab,
                tip_timeline,
                !modal,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-summary",
                "Summary",
                Tab::Summary,
                active_tab,
                tip_summary,
                !modal,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-diff",
                "Diff",
                Tab::Diff,
                active_tab,
                tip_diff,
                !modal,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-flame",
                "Flame",
                Tab::Flame,
                active_tab,
                tip_flame,
                !modal,
            ));
        tab_bar.into_any_element()
    }

    pub(super) fn render_filter_bar(
        &mut self,
        entity: Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modal = self.modal_open();
        let total_events = self.session.trace.events.len();
        let errors_only = self.session.errors_only;
        let follow = self.session.follow;
        let bookmarked_only = self.ui.bookmarked_only;
        let bookmark_count = self.ui.bookmarks.len();
        let notes_only = self.ui.notes_only;
        let note_count = self.ui.notes.len();
        let time_range = self.session.time_range;
        let min_duration = self
            .session
            .custom_duration
            .unwrap_or(MIN_DURATIONS[self.session.min_duration_index]);
        let has_filter = !self.session.query.is_empty() || errors_only || min_duration > 0;
        let visible_count = self.session.visible.len();
        let focused = self.ui.focus.is_focused(window);
        let focus = self.ui.focus.clone();
        let tip_search = self.tip(
            "Filter events by syscall name, file path, or thread id. Type to narrow the table.",
            cx,
        );
        let tip_errors = self.tip("Show only syscalls that returned an error.", cx);
        let tip_duration = self.tip(
            "Hide fast syscalls. Click to cycle: any, 10 us, 100 us, 1 ms, 10 ms.",
            cx,
        );
        let tip_clear = self.tip("Clear the filter text.", cx);
        let can_export = !self.session.visible.is_empty();
        let tip_export = self.tip("Save the filtered events as a CSV file.", cx);
        let tip_save_filter = self.tip("Save the current filter so it can be reused.", cx);
        let tip_saved_filter = self.tip("Apply this saved filter.", cx);
        let tip_delete_filter = self.tip("Remove this saved filter.", cx);
        let tip_notes = self.tip(
            "Show only events that have a note. Add notes in the detail pane.",
            cx,
        );
        let tip_bookmarks = self.tip(
            "Show only bookmarked events. Press b or use the star button to bookmark one.",
            cx,
        );
        let tip_follow = self.tip(
            "Reload the trace automatically as the file grows (like tail -f).",
            cx,
        );
        let can_back = self.session.filter_history_pos > 1;
        let can_forward = self.session.filter_history_pos < self.session.filter_history.len();
        let tip_history_back = self.tip("Go back to the previous filter (Alt+Left).", cx);
        let tip_history_forward = self.tip("Go forward to the next filter (Alt+Right).", cx);
        let query = self.session.query.as_str();
        let filter_bar =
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
                        .id("search")
                        .tooltip(Self::tooltip_builder(tip_search))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .flex()
                        .items_center()
                        .w(px(380.))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(panel()))
                        .border_1()
                        .border_color(rgb(if focused { accent() } else { border() }))
                        .track_focus(&focus)
                        .role(Role::TextInput)
                        .aria_label("Filter events")
                        .aria_value(query)
                        .on_key_down(cx.listener(Self::on_search_key_down))
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.focus(&this.ui.focus, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .text_color(rgb(if query.is_empty() { muted() } else { text() }))
                                .child(if query.is_empty() {
                                    "filter: syscall, path, pid...".to_owned()
                                } else {
                                    format!("{query}|")
                                }),
                        )
                        .children((!query.is_empty()).then(|| {
                            activate_button(
                                div()
                                    .id("clear-filter")
                                    .px_1()
                                    .rounded_sm()
                                    .text_color(rgb(muted()))
                                    .hover(|style| style.bg(rgb(palette().hover)))
                                    .tooltip(Self::tooltip_builder(tip_clear))
                                    .tooltip_show_delay(Self::tooltip_delay()),
                                entity.clone(),
                                !modal,
                                |this, _cx| {
                                    this.session.query.clear();
                                    this.apply_filter();
                                },
                            )
                            .child("x")
                        }))
                        .tab_stop(!modal)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.session.query.clear();
                                this.apply_filter();
                                cx.notify();
                            }
                        })),
                )
                .child({
                    activate_button(
                        div()
                            .id("filter-back")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .text_xs()
                            .text_color(rgb(if can_back { text() } else { muted() }))
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_history_back))
                            .tooltip_show_delay(Self::tooltip_delay()),
                        entity.clone(),
                        !modal && can_back,
                        |this, cx| this.filter_history_back(cx),
                    )
                    .aria_label("Previous filter")
                    .child("<-")
                })
                .child({
                    activate_button(
                        div()
                            .id("filter-forward")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .text_xs()
                            .text_color(rgb(if can_forward { text() } else { muted() }))
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_history_forward))
                            .tooltip_show_delay(Self::tooltip_delay()),
                        entity.clone(),
                        !modal && can_forward,
                        |this, cx| this.filter_history_forward(cx),
                    )
                    .aria_label("Next filter")
                    .child("->")
                })
                .child(
                    div()
                        .id("errors-chip")
                        .tooltip(Self::tooltip_builder(tip_errors))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if errors_only { accent() } else { border() }))
                        .bg(rgb(if errors_only {
                            palette().accent_bg
                        } else {
                            panel()
                        }))
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.session.errors_only = !this.session.errors_only;
                                    this.apply_filter();
                                    cx.notify();
                                });
                            }
                        })
                        .text_color(rgb(if errors_only { error_text() } else { muted() }))
                        .child("errors only")
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.session.errors_only = !this.session.errors_only;
                                this.apply_filter();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .id("duration-chip")
                        .tooltip(Self::tooltip_builder(tip_duration))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if min_duration > 0 { accent() } else { border() }))
                        .bg(rgb(if min_duration > 0 {
                            palette().accent_bg
                        } else {
                            panel()
                        }))
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.session.custom_duration = None;
                                    this.ui.duration_input.clear();
                                    this.session.min_duration_index =
                                        (this.session.min_duration_index + 1) % MIN_DURATIONS.len();
                                    this.apply_filter();
                                    cx.notify();
                                });
                            }
                        })
                        .text_color(rgb(palette().warning))
                        .child(if min_duration == 0 {
                            "any duration".to_owned()
                        } else {
                            format!(">= {}", Self::format_dur(Some(min_duration)))
                        })
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.session.custom_duration = None;
                                this.ui.duration_input.clear();
                                this.session.min_duration_index =
                                    (this.session.min_duration_index + 1) % MIN_DURATIONS.len();
                                this.apply_filter();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .id("duration-input")
                        .flex()
                        .items_center()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if self.session.custom_duration.is_some() {
                            palette().warning
                        } else {
                            border()
                        }))
                        .bg(rgb(bg()))
                        .track_focus(&self.ui.duration_focus)
                        .role(Role::TextInput)
                        .aria_label("Minimum duration in microseconds")
                        .on_key_down(cx.listener(Self::on_duration_key_down))
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.focus(&this.ui.duration_focus, cx);
                        }))
                        .child(div().text_xs().text_color(rgb(muted())).child(
                            if self.ui.duration_input.is_empty() {
                                "us".to_owned()
                            } else {
                                format!("{} us", self.ui.duration_input)
                            },
                        )),
                )
                .children(has_filter.then(|| {
                    activate_button(
                        div()
                            .id("save-filter")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .bg(rgb(panel()))
                            .hover(|style| style.bg(rgb(palette().hover)))
                            .tooltip(Self::tooltip_builder(tip_save_filter))
                            .tooltip_show_delay(Self::tooltip_delay()),
                        entity.clone(),
                        !modal,
                        move |this, cx| this.save_current_filter(cx),
                    )
                    .child("+ save filter")
                }))
                .child(
                    div()
                        .id("bookmark-chip")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if bookmarked_only { accent() } else { border() }))
                        .bg(rgb(if bookmarked_only {
                            palette().accent_bg
                        } else {
                            panel()
                        }))
                        .tooltip(Self::tooltip_builder(tip_bookmarks))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.ui.bookmarked_only = !this.ui.bookmarked_only;
                                    this.apply_filter();
                                    cx.notify();
                                });
                            }
                        })
                        .text_color(rgb(palette().button))
                        .child(format!("bookmarks ({bookmark_count})"))
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.ui.bookmarked_only = !this.ui.bookmarked_only;
                                this.apply_filter();
                                cx.notify();
                            }
                        })),
                )
                .children(time_range.map(|(start, end)| {
                    activate_button(
                        div()
                            .id("time-range-chip")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgb(palette().accent_bg)),
                        entity.clone(),
                        !modal,
                        |this, _cx| {
                            this.session.time_range = None;
                            this.apply_filter();
                        },
                    )
                    .child(format!(
                        "{} - {}  x",
                        Self::format_time(start),
                        Self::format_time(end)
                    ))
                }))
                .child(
                    div()
                        .id("notes-chip")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if notes_only { accent() } else { border() }))
                        .bg(rgb(if notes_only {
                            palette().accent_bg
                        } else {
                            panel()
                        }))
                        .tooltip(Self::tooltip_builder(tip_notes))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.ui.notes_only = !this.ui.notes_only;
                                    this.apply_filter();
                                    cx.notify();
                                });
                            }
                        })
                        .text_color(rgb(palette().button))
                        .child(format!("notes ({note_count})"))
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.ui.notes_only = !this.ui.notes_only;
                                this.apply_filter();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .id("follow-chip")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if follow { accent() } else { border() }))
                        .bg(if follow {
                            rgba(tint(accent()))
                        } else {
                            rgb(panel())
                        })
                        .tooltip(Self::tooltip_builder(tip_follow))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.toggle_follow(cx);
                                });
                            }
                        })
                        .text_color(rgb(accent()))
                        .child(if follow { "following" } else { "follow" })
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.toggle_follow(cx);
                            }
                        })),
                )
                .child(
                    div()
                        .id("export")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if can_export {
                            border()
                        } else {
                            palette().muted_dim
                        }))
                        .bg(rgb(panel()))
                        .text_color(rgb(if can_export { text() } else { muted() }))
                        .hover(|style| style.bg(rgb(palette().hover)))
                        .tooltip(Self::tooltip_builder(tip_export))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.open_export_menu(cx);
                                });
                            }
                        })
                        .child("Export")
                        .tab_stop(!modal)
                        .role(Role::Button)
                        .focus(|style| style.border_color(rgb(accent())))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.open_export_menu(cx);
                            }
                        })),
                )
                .child(div().text_color(rgb(muted())).child(
                    if self.session.search_hits.is_empty() {
                        format!("{visible_count} / {total_events} events")
                    } else {
                        format!(
                            "match {} / {}  |  {visible_count} / {total_events} events",
                            self.session.search_pos.map(|pos| pos + 1).unwrap_or(0),
                            self.session.search_hits.len()
                        )
                    },
                ));

        let saved_row = (!self.ui.settings.saved_filters.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(rgb(border()))
                .text_xs()
                .child(div().text_color(rgb(muted())).child("saved:"))
                .children(self.ui.settings.saved_filters.iter().enumerate().map(
                    |(index, saved)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .bg(rgb(panel()))
                            .child(
                                activate_button(
                                    div()
                                        .id(("saved-filter", index))
                                        .px_1()
                                        .rounded_sm()
                                        .hover(|style| style.bg(rgb(palette().hover)))
                                        .tooltip(Self::tooltip_builder(tip_saved_filter.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !modal,
                                    move |this, cx| this.apply_saved_filter(index, cx),
                                )
                                .child(saved.label.clone()),
                            )
                            .child(
                                activate_button(
                                    div()
                                        .id(("delete-filter", index))
                                        .px_1()
                                        .rounded_sm()
                                        .text_color(rgb(muted()))
                                        .hover(|style| {
                                            style
                                                .bg(rgb(palette().error_bg))
                                                .text_color(rgb(error_text()))
                                        })
                                        .tooltip(Self::tooltip_builder(tip_delete_filter.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !modal,
                                    move |this, cx| this.delete_saved_filter(index, cx),
                                )
                                .child("x"),
                            )
                    },
                ))
        });
        div()
            .flex()
            .flex_col()
            .child(filter_bar)
            .children(saved_row)
            .into_any_element()
    }
}
