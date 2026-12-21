use super::*;

impl SyslumenApp {
    #[allow(clippy::too_many_arguments)]
    fn sort_header(
        entity: Entity<Self>,
        cx: &mut Context<Self>,
        tip: Entity<TooltipView>,
        id: &'static str,
        label: &'static str,
        column: SortColumn,
        sorts: [Option<(SortColumn, bool)>; 2],
        width: f32,
        right: bool,
    ) -> impl IntoElement {
        let marker = match sorts {
            [Some((active, ascending)), _] if active == column => {
                if ascending {
                    " ^"
                } else {
                    " v"
                }
            }
            [_, Some((active, ascending))] if active == column => {
                if ascending {
                    " ^2"
                } else {
                    " v2"
                }
            }
            _ => "",
        };
        let mut cell = div()
            .id(id)
            .w(px(width))
            .flex_shrink_0()
            .truncate()
            .rounded_sm()
            .tab_stop(true)
            .focus(|style| style.border_color(rgb(accent())))
            .hover(|style| style.bg(rgb(palette().surface)))
            .tooltip(Self::tooltip_builder(tip))
            .tooltip_show_delay(Self::tooltip_delay())
            .role(Role::Button)
            .aria_label(format!(
                "{label} column: click to sort, shift-click as the second key"
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.cycle_sort(column, event.modifiers.shift, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.cycle_sort(column, false, cx);
                }
            }));
        if right {
            cell = cell.text_right();
        }
        let index = match column {
            SortColumn::Time => 0,
            SortColumn::Pid => 1,
            SortColumn::Syscall => 2,
            SortColumn::Result => 3,
            SortColumn::Duration => 4,
        };
        cell.relative()
            .child(format!("{label}{marker}"))
            .child(Self::resize_handle(entity, index, cx))
    }

    /// The grab zone on the right edge of a header cell.
    fn resize_handle(
        entity: Entity<Self>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let _ = entity;
        div()
            .id(("resize", index as u32))
            .debug_selector(move || format!("resize-{index}"))
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(8.))
            // Stop the click from also sorting the column.
            .occlude()
            .bg(rgba(tint(palette().border)))
            .hover(|style| style.bg(rgb(accent())))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.ui.resizing = Some((index, event.position.x.as_f32()));
                    cx.notify();
                }),
            )
    }

    pub(super) fn render_events(
        &mut self,
        trace: Arc<Trace>,
        visible: Arc<Vec<u32>>,
        entity: Entity<Self>,
        selected_index: Option<usize>,
        window_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row_tip = self.tip("Click a row to inspect its arguments and raw line.", cx);
        let row_height = self.ui.settings.table.density.row_height();
        let (widths, args_width) = fit_columns(
            self.ui.settings.table.column_widths,
            self.ui.settings.table.args_width,
            window_width,
            &self.ui.settings.table.visible_columns(),
        );
        let has_rows = !self.session.visible.is_empty();
        let visible_count = visible.len();
        let total_count = trace.events.len();
        let bookmarks = self.ui.bookmarks.clone();
        let notes = self.ui.notes.clone();
        let multi = self.ui.multi.clone();
        let search_hits = self.session.search_hits.clone();
        let sources = self.session.sources.clone();
        let time_tip = self.tip("When the syscall started (strace -tt). Click to sort.", cx);
        let pid_tip = self.tip(
            "Thread id that made the call (strace -f prints it). Click to sort.",
            cx,
        );
        let syscall_tip = self.tip("Name of the system call. Click to sort.", cx);
        let args_tip = self.tip(
            "Arguments exactly as strace printed them: paths, flags, buffers.",
            cx,
        );
        let result_tip = self.tip(
            "What the kernel returned. -1 means it failed and the errno follows. Click to sort.",
            cx,
        );
        let duration_tip = self.tip("How long the call took (strace -T). Click to sort.", cx);
        let sort = self.ui.sort;
        let secondary = self.ui.sort_secondary;
        let columns = self.ui.settings.table.visible_columns();
        let mut header_cells: Vec<AnyElement> = Vec::new();
        for column in &columns {
            header_cells.push(match column {
                ColumnId::Time => Self::sort_header(
                    entity.clone(),
                    cx,
                    time_tip.clone(),
                    "col-time",
                    "time",
                    SortColumn::Time,
                    [sort, secondary],
                    widths[0],
                    false,
                )
                .into_any_element(),
                ColumnId::Pid => Self::sort_header(
                    entity.clone(),
                    cx,
                    pid_tip.clone(),
                    "col-pid",
                    "pid",
                    SortColumn::Pid,
                    [sort, secondary],
                    widths[1],
                    true,
                )
                .into_any_element(),
                ColumnId::Syscall => Self::sort_header(
                    entity.clone(),
                    cx,
                    syscall_tip.clone(),
                    "col-syscall",
                    "syscall",
                    SortColumn::Syscall,
                    [sort, secondary],
                    widths[2],
                    false,
                )
                .into_any_element(),
                ColumnId::Args => div()
                    .id("col-args")
                    .relative()
                    .w(px(args_width))
                    .flex_shrink_0()
                    .truncate()
                    .tooltip(Self::tooltip_builder(args_tip.clone()))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .child("args")
                    .child(Self::resize_handle(entity.clone(), 5, cx))
                    .into_any_element(),
                ColumnId::Result => Self::sort_header(
                    entity.clone(),
                    cx,
                    result_tip.clone(),
                    "col-result",
                    "result",
                    SortColumn::Result,
                    [sort, secondary],
                    widths[3],
                    true,
                )
                .into_any_element(),
                ColumnId::Duration => Self::sort_header(
                    entity.clone(),
                    cx,
                    duration_tip.clone(),
                    "col-duration",
                    "duration",
                    SortColumn::Duration,
                    [sort, secondary],
                    widths[4],
                    true,
                )
                .into_any_element(),
                ColumnId::File => div()
                    .id("col-file")
                    .w(px(FILE_COLUMN_WIDTH))
                    .flex_shrink_0()
                    .truncate()
                    .child("file")
                    .into_any_element(),
            });
        }
        let column_header = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(rgb(muted()))
            .border_b_1()
            .border_color(rgb(border()))
            .children(header_cells);

        let rows = if visible.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(muted()))
                .child("no events match the current filter")
                .into_any_element()
        } else {
            let row_tip = row_tip.clone();
            let p99 = self.session.p99_ns;
            uniform_list("events", visible.len(), move |range, _window, _cx| {
                range
                    .map(|i| {
                        let event_index = visible[i] as usize;
                        let event = &trace.events[event_index];
                        let text = trace.text.as_str();
                        let is_error = event.flags.contains(EventFlags::ERROR);
                        // Slow-call outlier: at or above the trace's p99.
                        let is_slow =
                            p99 > 0 && event.dur_ns.is_some_and(|duration| duration >= p99);
                        let is_bookmarked = bookmarks.contains(&event_index);
                        let is_noted = notes.contains_key(&event_index);
                        let is_selected = selected_index == Some(event_index);
                        let is_multi = multi.contains(&event_index);
                        let is_match = search_hits.binary_search(&(event_index as u32)).is_ok();
                        // Build the row's texts once: each is shown in a cell
                        // and repeated in the aria label.
                        let time_text = Self::format_time(event.t_ns);
                        let name_text = event.name.as_str(text);
                        let ret_string = Self::ret_text(event, text);
                        let background = if is_selected {
                            selected()
                        } else if is_multi {
                            palette().hover
                        } else if is_error {
                            palette().error_bg
                        } else if is_match {
                            palette().accent_bg
                        } else if event_index.is_multiple_of(2) {
                            bg()
                        } else {
                            row_alt()
                        };

                        let mut row = div()
                            .w_full()
                            .h(px(row_height))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .border_b_1()
                            .border_color(rgb(palette().surface))
                            .bg(rgb(background))
                            .id(("row", event_index))
                            // Roving tab index: the selected row is in the tab order,
                            // or the first row while nothing is selected.
                            .tab_stop(
                                is_selected
                                    || (selected_index.is_none()
                                        && visible.first() == Some(&(event_index as u32))),
                            )
                            .focus(|style| style.border_color(rgb(accent())))
                            .hover(|style| style.bg(rgb(palette().surface)))
                            .tooltip(Self::tooltip_builder(row_tip.clone()))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_mouse_down(MouseButton::Left, {
                                let entity = entity.clone();
                                move |event: &MouseDownEvent, _, cx| {
                                    let ctrl = event.modifiers.control || event.modifiers.platform;
                                    let shift = event.modifiers.shift;
                                    entity.update(cx, |this, cx| {
                                        this.on_row_click(event_index, i, ctrl, shift, cx);
                                    });
                                }
                            })
                            .on_mouse_down(MouseButton::Right, {
                                let entity = entity.clone();
                                move |event: &MouseDownEvent, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.ui.selected = Some(event_index);
                                        this.ui.note_buffer = this
                                            .ui
                                            .notes
                                            .get(&event_index)
                                            .cloned()
                                            .unwrap_or_default();
                                        this.ui.context_menu = Some((
                                            event_index,
                                            event.position.x.as_f32(),
                                            event.position.y.as_f32(),
                                        ));
                                        cx.notify();
                                    });
                                }
                            })
                            // Tabbing into the table focuses the first row (or the
                            // selected one); make that focus select the event.
                            .on_key_down({
                                let entity = entity.clone();
                                move |event: &KeyDownEvent, _, cx| {
                                    let key = event.keystroke.key.as_str();
                                    if key == "tab" || key == "enter" || key == "space" {
                                        entity.update(cx, |this, cx| {
                                            this.select_event(event_index, cx);
                                        });
                                    }
                                }
                            })
                            .children({
                                let mut cells: Vec<AnyElement> = Vec::new();
                                for column in &columns {
                                    cells.push(match column {
                                        ColumnId::Time => div()
                                            .w(px(widths[0]))
                                            .flex_shrink_0()
                                            .truncate()
                                            .child(time_text.clone())
                                            .into_any_element(),
                                        ColumnId::Pid => div()
                                            .w(px(widths[1]))
                                            .flex_shrink_0()
                                            .text_right()
                                            .child(event.pid.to_string())
                                            .into_any_element(),
                                        ColumnId::Syscall => div()
                                            .w(px(widths[2]))
                                            .flex_shrink_0()
                                            .truncate()
                                            .child(format!(
                                                "{}{}{}",
                                                if is_bookmarked { "★ " } else { "" },
                                                if is_noted { "✎ " } else { "" },
                                                name_text
                                            ))
                                            .into_any_element(),
                                        ColumnId::Args => div()
                                            .w(px(args_width))
                                            .flex_shrink_0()
                                            .truncate()
                                            .child(event.args.as_str(text).to_owned())
                                            .into_any_element(),
                                        ColumnId::Result => div()
                                            .w(px(widths[3]))
                                            .flex_shrink_0()
                                            .text_right()
                                            .truncate()
                                            .child(ret_string.clone())
                                            .into_any_element(),
                                        ColumnId::Duration => div()
                                            .w(px(widths[4]))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_color(rgb(if is_slow {
                                                palette().warning
                                            } else {
                                                palette().text
                                            }))
                                            .child(Self::format_dur(event.dur_ns))
                                            .into_any_element(),
                                        ColumnId::File => div()
                                            .w(px(FILE_COLUMN_WIDTH))
                                            .flex_shrink_0()
                                            .truncate()
                                            .text_color(rgb(muted()))
                                            .child(
                                                trace_ops::source_name(&sources, event.raw.start)
                                                    .unwrap_or("-")
                                                    .to_owned(),
                                            )
                                            .into_any_element(),
                                    });
                                }
                                cells
                            });

                        if is_error {
                            row = row.text_color(rgb(error_text()));
                        }
                        row = row
                            .role(Role::Row)
                            .aria_selected(selected_index == Some(event_index))
                            .aria_label(format!("{} {} {}", time_text, name_text, ret_string));
                        row
                    })
                    .collect::<Vec<_>>()
            })
            .size_full()
            .track_scroll(&self.ui.scroll_handle)
            .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .font_family("monospace")
            .child(column_header)
            .child(
                div()
                    .id("events-list")
                    .flex_1()
                    .overflow_hidden()
                    // There is no live region in this GPUI version, so the count
                    // rides on the list itself and is read when focus enters it.
                    .role(Role::List)
                    .aria_label(format!("Events, {visible_count} of {total_count} shown"))
                    .child(if has_rows {
                        rows
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size_full()
                            .text_color(rgb(muted()))
                            .child(if self.session.loaded {
                                "No events match the current filter."
                            } else {
                                "Open a trace to see events."
                            })
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    /// The right-click menu of an event row: bookmark, copy, filter.
    pub(super) fn render_context_menu(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((index, x, y)) = self.ui.context_menu else {
            return div().into_any_element();
        };
        let Some(event) = self.session.trace.events.get(index) else {
            return div().into_any_element();
        };
        let source = self.session.trace.text.as_str();
        let raw = event.raw.as_str(source).to_owned();
        let args = event.args.as_str(source).to_owned();
        let pid = event.pid;
        let syscall = event.name.as_str(source).to_owned();
        let bookmarked = self.ui.bookmarks.contains(&index);

        let entry = |id: &'static str, label: &str| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_sm()
                .text_xs()
                .text_color(rgb(text()))
                .hover(|style| style.bg(rgb(palette().hover)))
                .role(Role::Button)
                .aria_label(label.to_owned())
                .child(label.to_owned())
        };
        let close = |this: &mut Self| this.ui.context_menu = None;

        let menu = div()
            .absolute()
            .left(px(x.max(8.0)))
            .top(px(y.max(8.0)))
            .w(px(230.))
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .bg(rgb(panel()))
            .border_1()
            .border_color(rgb(border()))
            .child(activate_button(
                entry(
                    "ctx-bookmark",
                    if bookmarked {
                        "Remove bookmark"
                    } else {
                        "Bookmark"
                    },
                ),
                entity.clone(),
                true,
                move |this, cx| {
                    this.toggle_bookmark(index, cx);
                    close(this);
                    cx.notify();
                },
            ))
            .child(activate_button(
                entry("ctx-copy-raw", "Copy raw line"),
                entity.clone(),
                true,
                move |this, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(raw.clone()));
                    close(this);
                    cx.notify();
                },
            ))
            .child(activate_button(
                entry("ctx-copy-args", "Copy arguments"),
                entity.clone(),
                true,
                move |this, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(args.clone()));
                    close(this);
                    cx.notify();
                },
            ))
            .child(activate_button(
                entry("ctx-filter-pid", "Filter by pid"),
                entity.clone(),
                true,
                move |this, cx| {
                    this.set_filter(&format!("pid:{pid}"), false, None);
                    close(this);
                    cx.notify();
                },
            ))
            .child(activate_button(
                entry("ctx-filter-syscall", "Filter by syscall"),
                entity,
                true,
                move |this, cx| {
                    this.set_filter(&syscall, false, None);
                    close(this);
                    cx.notify();
                },
            ));

        // A full-window backdrop: any click outside the menu dismisses it.
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.ui.context_menu = None;
                    cx.notify();
                }),
            )
            .child(menu)
            .into_any_element()
    }
}
