use super::*;

impl SyslumenApp {}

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
        let index = self.selected?;
        let event = self.trace.events.get(index)?;
        let bookmarked = self.bookmarks.contains(&index);
        let text = self.trace.text.as_str();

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
                                            this.copied = true;
                                        }
                                    },
                                )
                                .child(if self.copied {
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
                                    |this, _cx| this.selected = None,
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
                    .track_focus(&self.note_focus)
                    .role(Role::TextInput)
                    .aria_label("Note for this event")
                    .aria_value(self.note_buffer.clone())
                    .on_key_down(cx.listener(Self::on_note_key_down))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.note_focused = true;
                        window.focus(&this.note_focus, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(if self.note_buffer.is_empty() {
                                muted()
                            } else {
                                super::text()
                            }))
                            .child(if self.note_buffer.is_empty() {
                                "add a note, Enter to save...".to_owned()
                            } else {
                                self.note_buffer.clone()
                            })
                            .children(
                                self.note_focused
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

    pub(super) fn render_welcome(
        &self,
        entity: Entity<Self>,
        demo_tip: Entity<TooltipView>,
        open_tip: Entity<TooltipView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(div().text_3xl().child("Syslumen"))
            .child(
                div()
                    .text_color(rgb(muted()))
                    .child("A native explorer for strace output"),
            )
            .child(
                div()
                    .mt_4()
                    .w(px(560.))
                    .p_6()
                    .rounded_lg()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(palette().border_strong))
                    .bg(rgb(panel()))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(div().text_lg().child("Drop a trace file here"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(muted()))
                            .text_center()
                            .child("Generate one with: strace -f -tt -T -y -o trace.log <program>"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("or run: syslumen trace.log"),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_2()
                    .child(
                        activate_button(
                            div()
                                .id("open-file-welcome")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(accent()))
                                .bg(rgb(palette().accent_bg))
                                .hover(|style| style.bg(rgb(palette().accent_hover)))
                                .tooltip(Self::tooltip_builder(open_tip))
                                .tooltip_show_delay(Self::tooltip_delay()),
                            entity.clone(),
                            !self.modal_open(),
                            move |this, cx| this.pick_file(cx),
                        )
                        .child("Open a file..."),
                    )
                    .child(
                        activate_button(
                            div()
                                .id("open-demo")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(border()))
                                .bg(rgb(panel()))
                                .hover(|style| style.bg(rgb(palette().hover)))
                                .tooltip(Self::tooltip_builder(demo_tip))
                                .tooltip_show_delay(Self::tooltip_delay()),
                            entity.clone(),
                            !self.modal_open(),
                            move |this, cx| this.load_demo(cx),
                        )
                        .child("Open the bundled demo trace"),
                    ),
            )
            .child(
                div()
                    .mt_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .w(px(520.))
                    .child(
                        div()
                            .id("command-input")
                            .flex_1()
                            .flex()
                            .items_center()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(panel()))
                            .border_1()
                            .border_color(rgb(border()))
                            .track_focus(&self.command_focus)
                            .role(Role::TextInput)
                            .aria_label("Command to run under strace")
                            .aria_value(self.command.clone())
                            .on_key_down(cx.listener(Self::on_command_key_down))
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.command_focus, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(rgb(if self.command.is_empty() {
                                        muted()
                                    } else {
                                        text()
                                    }))
                                    .child(if self.command.is_empty() {
                                        "run a command under strace...".to_owned()
                                    } else {
                                        format!("{}|", self.command)
                                    }),
                            ),
                    )
                    .child(
                        activate_button(
                            div()
                                .id("run-command")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(accent()))
                                .bg(rgb(palette().accent_bg))
                                .text_xs()
                                .hover(|style| style.bg(rgb(palette().accent_hover))),
                            entity.clone(),
                            !self.modal_open(),
                            move |this, cx| this.run_command(cx),
                        )
                        .child(if self.running_command.is_some() {
                            "running..."
                        } else {
                            "run under strace"
                        }),
                    ),
            )
            .children(self.running_command.as_ref().map(|command| {
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!("running: {command}"))
            }))
            .children((!self.settings.window.recent_files.is_empty()).then(|| {
                div()
                    .mt_4()
                    .w(px(560.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(muted()))
                                    .child("Recent files"),
                            )
                            .child(
                                activate_button(
                                    div()
                                        .id("clear-recent")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(border()))
                                        .text_xs()
                                        .text_color(rgb(muted()))
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                    entity.clone(),
                                    !self.modal_open(),
                                    |this, cx| {
                                        this.settings.window.clear_recent();
                                        this.save_settings_soon(cx);
                                        cx.notify();
                                    },
                                )
                                .aria_label("Clear recent files, keeping pinned ones")
                                .child("clear"),
                            ),
                    )
                    .children(self.settings.window.recent_files.iter().enumerate().map(
                        |(index, path)| {
                            let name = std::path::Path::new(path)
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or(path)
                                .to_owned();
                            let pinned = self.settings.window.is_pinned(path);
                            let open_path = path.clone();
                            let pin_path = path.clone();
                            let remove_path = path.clone();
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    activate_button(
                                        div()
                                            .id(("recent", index))
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(border()))
                                            .bg(rgb(panel()))
                                            .text_xs()
                                            .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        move |this, cx| {
                                            this.open_paths(&[PathBuf::from(&open_path)], cx)
                                        },
                                    )
                                    .aria_label(format!("Open recent file {path}"))
                                    .child(name)
                                    .child(
                                        div()
                                            .text_color(rgb(muted()))
                                            .truncate()
                                            .child(path.clone()),
                                    ),
                                )
                                .child(
                                    activate_button(
                                        div()
                                            .id(("pin-recent", index))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(if pinned {
                                                palette().accent
                                            } else {
                                                border()
                                            }))
                                            .text_xs()
                                            .text_color(rgb(if pinned {
                                                palette().accent
                                            } else {
                                                muted()
                                            }))
                                            .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        move |this, cx| {
                                            this.settings.window.toggle_pin(&pin_path);
                                            this.save_settings_soon(cx);
                                            cx.notify();
                                        },
                                    )
                                    .aria_label(if pinned {
                                        format!("Unpin {path}")
                                    } else {
                                        format!("Pin {path}")
                                    })
                                    .child(if pinned {
                                        "pinned"
                                    } else {
                                        "pin"
                                    }),
                                )
                                .child(
                                    activate_button(
                                        div()
                                            .id(("remove-recent", index))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(error_text()))
                                            .text_xs()
                                            .text_color(rgb(error_text()))
                                            .hover(|style| style.bg(rgb(palette().error_bg))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        move |this, cx| {
                                            this.settings.window.remove_recent(&remove_path);
                                            this.save_settings_soon(cx);
                                            cx.notify();
                                        },
                                    )
                                    .aria_label(format!("Remove {path} from the recent files"))
                                    .child("remove"),
                                )
                        },
                    ))
            }))
            .into_any_element()
    }
}
