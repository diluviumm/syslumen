use super::*;

impl SyslumenApp {
    pub(super) fn render_detail(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let copy_tip = self.tip("Copy this raw trace line to the clipboard.", cx);
        let bookmark_tip = self.tip("Bookmark this event, or press b while it is selected.", cx);
        let close_tip = self.tip("Close the detail panel.", cx);
        let field_tip = self.tip("Click to copy this value.", cx);
        let open_tip = self.tip("Open this file with the default application.", cx);
        let index = self.ui.selected?;
        let event = self.session.trace.events.get(index)?;
        let bookmarked = self.ui.bookmarks.contains(&index);
        let text = self.session.trace.text.as_str();

        let name = event.name.as_str(text).to_owned();
        let mut args = event.args.as_str(text).to_owned();
        if let Some(tail) = event.args_tail {
            args.push_str(" ... ");
            args.push_str(tail.as_str(text));
        }
        let kind = match event.kind {
            EventKind::Syscall => "syscall",
            EventKind::Exit => "exit",
            EventKind::Signal => "signal",
        };
        let mut flags = String::new();
        if event.flags.contains(EventFlags::ERROR) {
            flags.push_str("ERROR ");
        }
        if event.flags.contains(EventFlags::UNFINISHED) {
            flags.push_str("UNFINISHED ");
        }
        if event.flags.contains(EventFlags::PAIRED) {
            flags.push_str("PAIRED ");
        }
        if event.flags.contains(EventFlags::RESUMED) {
            flags.push_str("RESUMED ");
        }

        let flags = if flags.trim_end().is_empty() {
            "none".to_owned()
        } else {
            flags.trim_end().to_owned()
        };
        let raw_line = event.raw.as_str(text).to_owned();
        let result_text = match &event.ret {
            Ret::Errno(span) => match errno_description(span.as_str(text)) {
                Some(hint) => format!("-1 {} ({hint})", span.as_str(text)),
                None => Self::ret_text(event, text),
            },
            _ => Self::ret_text(event, text),
        };
        let open_target = trace_ops::first_path_arg(event.args.as_str(text)).map(str::to_owned);
        let decoded_extras = trace_ops::decoded_extras(&name, event.args.as_str(text));
        let buffer_dump = payload::first_buffer(&name, event.args.as_str(text))
            .map(|bytes| payload::hexdump(&bytes));
        let field = {
            let entity = entity.clone();
            let tip = field_tip.clone();
            move |label: &'static str, value: String| {
                let click_entity = entity.clone();
                let key_entity = entity.clone();
                let click_value = value.clone();
                let key_value = value.clone();
                Self::activate(
                    div()
                        .id(format!("field-{label}"))
                        .flex()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover)))
                        .tooltip(Self::tooltip_builder(tip.clone()))
                        .tooltip_show_delay(Self::tooltip_delay())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let value = click_value.clone();
                            click_entity.update(cx, |this, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(value));
                                this.set_status(format!("Copied {label}"), cx);
                            });
                        }),
                    key_entity,
                    true,
                    move |this, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(key_value.clone()));
                        this.set_status(format!("Copied {label}"), cx);
                    },
                )
                .child(
                    div()
                        .w(px(64.))
                        .flex_shrink_0()
                        .text_color(rgb(muted()))
                        .child(label),
                )
                .child(div().flex_1().child(soft_wrap(&value)))
            }
        };
        let stack: Vec<(String, String, u64)> = parse_stack(text, event.raw)
            .into_iter()
            .map(|frame| {
                (
                    frame.symbol.as_str(text).to_owned(),
                    frame.module.as_str(text).to_owned(),
                    frame.address,
                )
            })
            .collect();

        let mut detail = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_base().child(name))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                activate_button(
                                    div()
                                        .id("bookmark")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(palette().button))
                                        .bg(rgba(tint(palette().warning)))
                                        .text_color(rgb(palette().button))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().warning_bg)))
                                        .tooltip(Self::tooltip_builder(bookmark_tip))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !self.modal_open(),
                                    move |this, cx| this.toggle_bookmark(index, cx),
                                )
                                .child(if bookmarked {
                                    "starred"
                                } else {
                                    "star"
                                }),
                            )
                            .child(
                                activate_button(
                                    div()
                                        .id("copy-raw")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(palette().button))
                                        .bg(rgba(tint(palette().cat_file)))
                                        .text_color(rgb(palette().button))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().hover)))
                                        .tooltip(Self::tooltip_builder(copy_tip.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !self.modal_open(),
                                    {
                                        let raw = event.raw.as_str(text).to_owned();
                                        move |this, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                raw.clone(),
                                            ));
                                            this.ui.copied = true;
                                        }
                                    },
                                )
                                .child(if self.ui.copied {
                                    "copied"
                                } else {
                                    "copy"
                                }),
                            )
                            .children(open_target.map(|path| {
                                activate_button(
                                    div()
                                        .id("open-path")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(palette().button))
                                        .bg(rgba(tint(palette().cat_net)))
                                        .text_color(rgb(palette().button))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().hover)))
                                        .tooltip(Self::tooltip_builder(open_tip))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !self.modal_open(),
                                    move |_this, _cx| {
                                        let _ = std::process::Command::new("xdg-open")
                                            .arg(&path)
                                            .spawn();
                                    },
                                )
                                .child("open")
                            }))
                            .child(
                                activate_button(
                                    div()
                                        .id("close-detail")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(error_text()))
                                        .bg(rgba(tint(error_text())))
                                        .text_color(rgb(error_text()))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().error_bg)))
                                        .tooltip(Self::tooltip_builder(close_tip.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    !self.modal_open(),
                                    |this, _cx| this.ui.selected = None,
                                )
                                .child("close"),
                            ),
                    ),
            )
            .child(field("Line", event.line_no.to_string()))
            .child(field("Type", kind.to_owned()))
            .child(field("Thread", event.pid.to_string()))
            .child(field("Time", Self::format_time(event.t_ns)))
            .child(field("Duration", Self::format_dur(event.dur_ns)))
            .child(field("Result", result_text))
            .child(field("Flags", flags))
            .child(field("Arguments", args.clone()))
            .children(
                decoded_extras
                    .into_iter()
                    .map(|(label, value)| field(label, value)),
            )
            .children(buffer_dump.map(|dump| field("Buffer", dump)))
            .child(field("Raw line", raw_line))
            .child(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("Note"),
            )
            .child(
                div()
                    .id("note-input")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(bg()))
                    .border_1()
                    .border_color(rgb(border()))
                    .track_focus(&self.ui.note_focus)
                    .role(Role::TextInput)
                    .aria_label("Note for this event")
                    .aria_value(self.ui.note_buffer.clone())
                    .on_key_down(cx.listener(Self::on_note_key_down))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ui.note_focused = true;
                        window.focus(&this.ui.note_focus, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(if self.ui.note_buffer.is_empty() {
                                muted()
                            } else {
                                super::text()
                            }))
                            .child(if self.ui.note_buffer.is_empty() {
                                "add a note, Enter to save...".to_owned()
                            } else {
                                self.ui.note_buffer.clone()
                            })
                            .children(
                                self.ui
                                    .note_focused
                                    .then(|| div().text_color(rgb(accent())).child("▌")),
                            ),
                    ),
            );

        if !stack.is_empty() {
            detail = detail.child(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("Stack"),
            );
            for (symbol, module, address) in &stack {
                let resolved = self.resolve_frame(module, *address);
                let label = match resolved {
                    Some(location) => format!(
                        "{symbol}  {}:{}",
                        std::path::Path::new(&location.file)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&location.file),
                        location.line
                    ),
                    None => format!("{symbol}  {module}"),
                };
                detail = detail.child(div().text_xs().px_1().truncate().child(label));
            }
        }
        Some(detail.into_any_element())
    }
}
