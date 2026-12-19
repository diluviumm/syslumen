use super::*;

/// Curated colors offered by the palette editor.
const SWATCHES: &[u32] = &[
    0x36c692, 0x4aa8ff, 0xb18cff, 0xff7b72, 0xffb454, 0x5ad1d1, 0xff9bd1, 0xa3e635, 0xf97316,
    0xe879f9, 0x22d3ee, 0xfacc15, 0x94a3b8, 0x64748b, 0x1b2229, 0xffffff, 0x8b98a9, 0x0f6b48,
];

impl SyslumenApp {
    pub(super) fn render_detail(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let copy_tip = self.tip("Copy this raw trace line to the clipboard.", cx);
        let bookmark_tip = self.tip("Bookmark this event, or press b while it is selected.", cx);
        let close_tip = self.tip("Close the detail panel.", cx);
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
            .child(Self::kv("Line", event.line_no.to_string()))
            .child(Self::kv("Type", kind.to_owned()))
            .child(Self::kv("Thread", event.pid.to_string()))
            .child(Self::kv("Time", Self::format_time(event.t_ns)))
            .child(Self::kv("Duration", Self::format_dur(event.dur_ns)))
            .child(Self::kv(
                "Result",
                match &event.ret {
                    Ret::Errno(span) => match errno_description(span.as_str(text)) {
                        Some(hint) => format!("-1 {} ({hint})", span.as_str(text)),
                        None => Self::ret_text(event, text),
                    },
                    _ => Self::ret_text(event, text),
                },
            ))
            .child(Self::kv("Flags", flags))
            .child(div().text_xs().text_color(rgb(muted())).child("Arguments"))
            .child(div().text_xs().child(soft_wrap(&args)))
            .child(div().text_xs().text_color(rgb(muted())).child("Raw line"))
            .child(div().text_xs().child(soft_wrap(&raw_line)))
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
                            .text_xs()
                            .text_color(rgb(muted()))
                            .child("Recent files"),
                    )
                    .children(self.settings.window.recent_files.iter().enumerate().map(
                        |(index, path)| {
                            let name = std::path::Path::new(path)
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or(path)
                                .to_owned();
                            activate_button(
                                div()
                                    .id(("recent", index))
                                    .w_full()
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
                                {
                                    let path = path.clone();
                                    move |this, cx| this.open_paths(&[PathBuf::from(&path)], cx)
                                },
                            )
                            .child(name)
                            .child(
                                div()
                                    .text_color(rgb(muted()))
                                    .truncate()
                                    .child(path.clone()),
                            )
                        },
                    ))
            }))
            .into_any_element()
    }

    pub(super) fn render_help(&self, entity: Entity<Self>) -> AnyElement {
        let section = |title: &'static str, body: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .child(div().text_xs().text_color(rgb(muted())).child(body))
        };

        div()
            .id("help-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000cc))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(680.))
                    .max_h_full()
                    .overflow_hidden()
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
                            .child(div().text_base().child("Help"))
                            .child(
                                activate_button(
                                    div()
                                        .id("close-help")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(border()))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                    entity.clone(),
                                    true,
                                    |this, _cx| this.show_help = false,
                                )
                                .child("close"),
                            ),
                    )
                    .child(
                        div()
                            .id("help-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap_3()
                            .p_4()
                            .overflow_y_scroll()
                            .child(section(
                                "What am I looking at?",
                                "strace records every system call a program makes. A system call is a request from the program to the kernel: open a file, read data, allocate memory, start a thread. Each row is one call with its arguments, result and duration.",
                            ))
                            .child(section(
                                "Open a trace",
                                "Drag a file anywhere into this window, or start Syslumen from a terminal with a path: syslumen trace.log. No file yet? Use the bundled demo trace on the welcome screen.",
                            ))
                            .child(section(
                                "The tabs",
                                "Events is the full table. Timeline draws calls over time, one lane per thread: a wider block means a slower call. Summary ranks syscalls by how often they run and how much time they take, with the process tree and open files. Diff compares two traces. Flame shows the time in each call stack.",
                            ))
                            .child(section(
                                "Filtering",
                                "The text box matches the syscall name, its arguments (including file paths) or the thread id. Use fields: pid:1234, syscall:openat, path:/etc, errno:ENOENT, re:^open.* for a regular expression, and a leading - to exclude (e.g. -read). errors only keeps calls that returned -1. The duration chip hides calls faster than the chosen threshold.",
                            ))
                            .child(section(
                                "Keyboard",
                                "j / k or arrow keys: move between events. 1-5: switch tabs. esc: close. Everything else is configurable in Settings -> Keyboard shortcuts; the defaults are / filter, ? help, e errors, d duration, x bookmarks, i notes, f follow, o open, s settings, b bookmark, n note and y copy.",
                            ))
                            .child(section(
                                "Reading a row",
                                "result is what the kernel returned: a positive number is often a file descriptor, -1 means it failed (the errno follows). duration is how long the call took. Click any row to see the full arguments and the raw trace line.",
                            ))
                            .child(section(
                                "Colors in the timeline",
                                "Green: file and filesystem. Blue: read and write. Purple: memory. Orange: process and thread. Red: locks and signals. Teal: network. Grey: everything else.",
                            ))
                            .child(section(
                                "Good first steps",
                                "Turn on errors only, click a red row and read the raw line. Then clear the filter and look at the slowest syscalls: futex, nanosleep and poll are usually waiting, while openat, stat and read are usually working.",
                            ))
                            .child(section(
                                "Coming from a terminal?",
                                "Generate a trace with: strace -f -tt -T -y -o trace.log your-command. The flags matter: -tt gives timestamps, -T gives durations, -y resolves file descriptors to paths.",
                            )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_export_menu(&self, entity: Entity<Self>) -> AnyElement {
        let current = self.settings.export_format;
        let count = self.visible.len();
        let format_button = |id: &'static str, format: ExportFormat, entity: Entity<Self>| {
            activate_button(
                div()
                    .id(id)
                    .flex_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if format == current {
                        accent()
                    } else {
                        border()
                    }))
                    .bg(rgb(if format == current {
                        palette().accent_bg
                    } else {
                        panel()
                    }))
                    .text_color(rgb(if format == current { accent() } else { text() }))
                    .hover(|style| style.bg(rgb(palette().hover))),
                entity,
                true,
                move |this, cx| {
                    this.set_export_format(format);
                    this.export_visible(cx);
                },
            )
            .child(format.label())
        };
        div()
            .id("export-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000cc))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.))
                    .rounded_lg()
                    .bg(rgb(panel()))
                    .border_1()
                    .border_color(rgb(border()))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(div().text_sm().child("Export visible events"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(muted()))
                            .child(format!("{count} events will be written.")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(format_button(
                                "export-csv",
                                ExportFormat::Csv,
                                entity.clone(),
                            ))
                            .child(format_button(
                                "export-json",
                                ExportFormat::Json,
                                entity.clone(),
                            ))
                            .child(format_button(
                                "export-md",
                                ExportFormat::Markdown,
                                entity.clone(),
                            ))
                            .child(format_button(
                                "export-html",
                                ExportFormat::Html,
                                entity.clone(),
                            ))
                            .child(format_button(
                                "export-chrome",
                                ExportFormat::ChromeTrace,
                                entity,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(muted()))
                            .child("Esc to cancel"),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_settings(&self, entity: Entity<Self>) -> AnyElement {
        let section = |title: &'static str, body: Div| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .child(body)
        };
        let chip = |id: &'static str,
                    label: &'static str,
                    active: bool,
                    entity: Entity<Self>,
                    apply: fn(&mut Self)| {
            let key_entity = entity.clone();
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
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        apply(this);
                        this.settings.save();
                        cx.notify();
                    });
                })
                .on_key_down({
                    let entity = key_entity;
                    move |event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            entity.update(cx, |this, cx| {
                                apply(this);
                                this.settings.save();
                                cx.notify();
                            });
                        }
                    }
                })
                .child(label)
        };

        let density = self.settings.table.density;
        let theme_choice = self.settings.colors.theme;
        let font_size = self.settings.table.font_size;
        let delay = self.settings.tooltip_delay_ms;
        let restore = self.settings.window.restore_last;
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
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(border()))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        true,
                                        |this, _cx| this.show_settings = false,
                                    )
                                    .child("close"),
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
                            .child(section(
                                "Text size",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "font-small",
                                        "Small",
                                        font_size == 0,
                                        entity.clone(),
                                        |this| this.settings.table.font_size = 0,
                                    ))
                                    .child(chip(
                                        "font-medium",
                                        "Medium",
                                        font_size == 1,
                                        entity.clone(),
                                        |this| this.settings.table.font_size = 1,
                                    ))
                                    .child(chip(
                                        "font-large",
                                        "Large",
                                        font_size == 2,
                                        entity.clone(),
                                        |this| this.settings.table.font_size = 2,
                                    )),
                            ))
                            .child(section(
                                "Row density",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "density-compact",
                                        Density::Compact.label(),
                                        density == Density::Compact,
                                        entity.clone(),
                                        |this| this.settings.table.density = Density::Compact,
                                    ))
                                    .child(chip(
                                        "density-comfortable",
                                        Density::Comfortable.label(),
                                        density == Density::Comfortable,
                                        entity.clone(),
                                        |this| this.settings.table.density = Density::Comfortable,
                                    )),
                            ))
                            .child(section(
                                "Theme",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "theme-dark",
                                        Theme::Dark.label(),
                                        theme_choice == Theme::Dark,
                                        entity.clone(),
                                        |this| {
                                            this.settings.colors.theme = Theme::Dark;
                                            theme::set_theme(Theme::Dark);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-light",
                                        Theme::Light.label(),
                                        theme_choice == Theme::Light,
                                        entity.clone(),
                                        |this| {
                                            this.settings.colors.theme = Theme::Light;
                                            theme::set_theme(Theme::Light);
                                        },
                                    ))
                                    .child(chip(
                                        "theme-high-contrast",
                                        Theme::HighContrast.label(),
                                        theme_choice == Theme::HighContrast,
                                        entity.clone(),
                                        |this| {
                                            this.settings.colors.theme = Theme::HighContrast;
                                            theme::set_theme(Theme::HighContrast);
                                        },
                                    )),
                            ))
                            .child(section(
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
                                                        self.editing_color == Some(position);
                                                        activate_button(
                                                        div()
                                                            .id(("role", position as u32))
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
                                                            move |this, _cx| this.editing_color = Some(position),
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
                                    .children(self.editing_color.and_then(|index| {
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
                            .child(section(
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
                                        "reset-table",
                                        "Reset to the default table",
                                        false,
                                        entity.clone(),
                                        |this| {
                                            this.reset_columns();
                                            this.sort = None;
                                            this.query.clear();
                                            this.errors_only = false;
                                            this.min_duration_index = 0;
                                            this.apply_filter();
                                        },
                                    )),
                            ))
                            .child(section(
                                "Keyboard shortcuts",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(rgb(muted())).child(
                                        "Click a key and press any key to change it. Esc cancels; reserved keys (arrows, Enter, Esc, 1-4, j/k) are ignored.",
                                    ))
                                    .children(SHORTCUTS.iter().enumerate().map(
                                        |(position, (action, _, label))| {
                                            let action_id = *action;
                                            let key = self.key_for(action);
                                            let capturing =
                                                self.capturing_shortcut == Some(action_id);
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
                                                            move |this, _cx| this.capturing_shortcut = Some(action_id),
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
                            .child(section(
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
                                            this.settings.tooltip_delay_ms = 0;
                                            TOOLTIP_DELAY_MS.store(0, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-normal",
                                        "Normal (600 ms)",
                                        delay == 600,
                                        entity.clone(),
                                        |this| {
                                            this.settings.tooltip_delay_ms = 600;
                                            TOOLTIP_DELAY_MS.store(600, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-slow",
                                        "Slow (1.2 s)",
                                        delay == 1200,
                                        entity.clone(),
                                        |this| {
                                            this.settings.tooltip_delay_ms = 1200;
                                            TOOLTIP_DELAY_MS.store(1200, Ordering::Relaxed);
                                        },
                                    )),
                            ))
                            .child(section(
                                "Restore the last trace on launch",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "restore-on",
                                        "On",
                                        restore,
                                        entity.clone(),
                                        |this| this.settings.window.restore_last = true,
                                    ))
                                    .child(chip(
                                        "restore-off",
                                        "Off",
                                        !restore,
                                        entity.clone(),
                                        |this| this.settings.window.restore_last = false,
                                    )),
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

    pub(super) fn render_diff(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip_compare = self.tip("Choose a second trace to compare against the open one.", cx);
        let focusable = !self.modal_open();
        let compare_entity = entity.clone();
        let compare_button = move || {
            let entity = compare_entity.clone();
            activate_button(
                div()
                    .id("compare-button")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(border()))
                    .bg(rgb(panel()))
                    .text_xs()
                    .hover(|style| style.bg(rgb(palette().hover)))
                    .tooltip(Self::tooltip_builder(tip_compare.clone()))
                    .tooltip_show_delay(Self::tooltip_delay()),
                entity.clone(),
                focusable,
                move |this, cx| this.pick_compare(cx),
            )
            .child("Compare with a trace...")
        };

        let label = self
            .compare_label
            .clone()
            .unwrap_or_else(|| "comparison".into());
        let divergence = self.sequence_divergence();
        let Some(data) = self.diff_data() else {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .size_full()
                .text_color(rgb(muted()))
                .child(
                    div()
                        .text_lg()
                        .text_color(rgb(text()))
                        .child("Compare two traces"),
                )
                .child(
                    div()
                        .text_xs()
                        .child("Open a second trace to see per-syscall differences."),
                )
                .child(compare_button())
                .into_any_element();
        };

        let rows = &data.rows;
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().text_sm().child(format!("Diff against {label}")))
            .child(compare_button())
            .child(
                activate_button(
                    div()
                        .id("clear-compare")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, _cx| {
                        this.compare = None;
                        this.compare_label = None;
                        this.tab = Tab::Events;
                    },
                )
                .child("clear"),
            );

        let sequence_note = match divergence {
            None => div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(rgb(accent()))
                .child("No sequence difference in the first 100k events."),
            Some((index, a, b)) => div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2()
                .text_xs()
                .child(format!("First sequence difference at event #{}", index + 1))
                .child(div().text_color(rgb(muted())).child(format!("this:  {a}")))
                .child(div().text_color(rgb(muted())).child(format!("other: {b}"))),
        };

        let table_header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(muted()))
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().w(px(180.)).child("syscall"))
            .child(div().w(px(72.)).text_right().child("this"))
            .child(div().w(px(72.)).text_right().child("other"))
            .child(div().w(px(72.)).text_right().child("delta"))
            .child(div().w(px(96.)).text_right().child("this time"))
            .child(div().w(px(96.)).text_right().child("other time"))
            .child(div().flex_1().text_right().child("errors"));

        let table = div()
            .id("diff-table")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_y_scroll()
            .children(rows.iter().map(|row| {
                let delta = row.base_calls as i64 - row.other_calls as i64;
                let error_delta = row.base_errors as i64 - row.other_errors as i64;
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .border_b_1()
                    .border_color(rgb(palette().surface))
                    .child(div().w(px(180.)).truncate().child(row.name.clone()))
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .child(row.base_calls.to_string()),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .child(row.other_calls.to_string()),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .text_color(rgb(if delta > 0 {
                                accent()
                            } else if delta < 0 {
                                muted()
                            } else {
                                text()
                            }))
                            .child(format!("{delta:+}")),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .text_right()
                            .child(Self::format_dur(Some(row.base_ns))),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .text_right()
                            .child(Self::format_dur(Some(row.other_ns))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .text_color(rgb(if error_delta > 0 {
                                error_text()
                            } else {
                                muted()
                            }))
                            .child(format!("{error_delta:+}")),
                    )
            }));

        let sequence_section = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(border()))
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!(
                        "Sequence diff: {} events aligned{}",
                        data.compared,
                        if data.sequence_truncated {
                            " (truncated)"
                        } else {
                            ""
                        }
                    )),
            )
            .child(
                div()
                    .id("sequence-diff")
                    .flex()
                    .flex_col()
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .children(data.sequence.iter().map(|line| {
                        match line {
                            DiffLine::Equal { len } => div()
                                .text_xs()
                                .text_color(rgb(muted()))
                                .child(format!("= {len} unchanged")),
                            DiffLine::Removed { index, text } => div()
                                .text_xs()
                                .text_color(rgb(error_text()))
                                .child(format!("- #{} {text}", index + 1)),
                            DiffLine::Added { index, text } => div()
                                .text_xs()
                                .text_color(rgb(accent()))
                                .child(format!("+ #{} {text}", index + 1)),
                            DiffLine::Note(note) => div()
                                .text_xs()
                                .text_color(rgb(palette().warning))
                                .child(note.clone()),
                        }
                    })),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(sequence_note)
            .child(table_header)
            .child(table)
            .child(sequence_section)
            .into_any_element()
    }

    /// One flat row per process, indented by depth.
    fn process_rows(nodes: &[proctree::ProcessNode], depth: usize) -> Vec<Div> {
        let mut rows = Vec::new();
        for node in nodes {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .child(
                        div()
                            .w(px(10. * depth as f32))
                            .flex_shrink_0()
                            .child(if depth > 0 { "└" } else { "" }),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .text_right()
                            .text_color(rgb(muted()))
                            .child(node.pid.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(node.executable.clone().unwrap_or_default()),
                    )
                    .child(
                        div()
                            .text_color(rgb(muted()))
                            .child(format!("{} events", node.events)),
                    ),
            );
            rows.extend(Self::process_rows(&node.children, depth + 1));
        }
        rows
    }

    pub(super) fn render_summary(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.summary.by_name.is_empty() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(muted()))
                        .child("No syscall events to summarize"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette().muted_dim))
                        .child("Open another trace, or switch to the Events tab."),
                )
                .into_any_element();
        }
        if self.fd_generation != Some(self.trace_generation) {
            self.fd_report = fds::build(&self.trace);
            self.fd_generation = Some(self.trace_generation);
        }
        if self.process_tree_generation != Some(self.trace_generation) {
            self.process_tree = proctree::build(&self.trace);
            self.process_tree_generation = Some(self.trace_generation);
        }
        let tip = self.tip("Click to show only this syscall in the events table.", cx);
        let max_count = self
            .summary
            .by_name
            .iter()
            .map(|a| a.count)
            .max()
            .unwrap_or(1)
            .max(1) as f32;

        let mut rows = div()
            .id("summary-scroll")
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .flex_1()
            .w_full()
            .overflow_y_scroll();
        rows = rows.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .child(div().text_sm().child("Syscalls ranked by number of calls"))
                .child(div().text_xs().text_color(rgb(muted())).child(
                    "Time is the sum of the syscall durations, p95 is approximate (log2 buckets). Errors are calls that returned -1.",
                )),
        );
        rows = rows.child(div().pt_3().text_sm().child("Slowest calls"));
        if self.slowest.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No durations recorded."),
            );
        }
        for &index in &self.slowest {
            let event = &self.trace.events[index as usize];
            let text = self.trace.text.as_str();
            let name = event.name.as_str(text).to_owned();
            let duration = Self::format_dur(event.dur_ns);
            let when = Self::format_time(event.t_ns);
            rows = rows.child(
                activate_button(
                    div()
                        .id(("slowest", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    !self.modal_open(),
                    move |this, _cx| {
                        this.selected = Some(index as usize);
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
                .child(div().w(px(80.)).text_color(rgb(muted())).child(when))
                .child(div().w(px(140.)).truncate().child(name))
                .child(
                    div()
                        .w(px(80.))
                        .text_right()
                        .text_color(rgb(accent()))
                        .child(duration),
                ),
            );
        }
        rows = rows.child(div().pt_3().text_sm().child("Errors by errno"));
        if self.errno_counts.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No failed calls."),
            );
        }
        for (position, (name, count)) in self.errno_counts.iter().enumerate() {
            let query = format!("errno:{name}");
            rows = rows.child(
                activate_button(
                    div()
                        .id(("errno", position as u32))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    !self.modal_open(),
                    move |this, _cx| {
                        this.query = query.clone();
                        this.apply_filter();
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
                .child(div().w(px(140.)).child(name.clone()))
                .child(div().text_color(rgb(error_text())).child(count.to_string())),
            );
        }
        rows = rows.child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .text_color(rgb(muted()))
                .pb_1()
                .child(div().w(px(140.)).child("syscall"))
                .child(div().w(px(180.)).child("share"))
                .child(div().w(px(60.)).text_right().child("calls"))
                .child(div().w(px(80.)).text_right().child("total time"))
                .child(div().w(px(70.)).text_right().child("p95"))
                .child(div().w(px(50.)).text_right().child("errors")),
        );
        for (index, agg) in self.summary.by_name.iter().take(40).enumerate() {
            let frac = agg.count as f32 / max_count;
            let name = agg.name.clone();
            rows = rows.child(
                activate_button(
                    div()
                        .id(("summary-row", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover)))
                        .tooltip(Self::tooltip_builder(tip.clone()))
                        .tooltip_show_delay(Self::tooltip_delay()),
                    entity.clone(),
                    !self.modal_open(),
                    move |this, _cx| {
                        this.query = name.clone();
                        this.apply_filter();
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
                .child(div().w(px(140.)).truncate().child(agg.name.clone()))
                .child(
                    div()
                        .w(px(180.))
                        .h(px(8.))
                        .bg(rgb(palette().surface))
                        .rounded_sm()
                        .child(
                            div()
                                .h_full()
                                .w(px(180. * frac))
                                .bg(rgb(accent()))
                                .rounded_sm(),
                        ),
                )
                .child(div().w(px(60.)).text_right().child(agg.count.to_string()))
                .child(
                    div()
                        .w(px(80.))
                        .text_right()
                        .child(Self::format_dur(Some(agg.total_ns))),
                )
                .child(
                    div()
                        .w(px(70.))
                        .text_right()
                        .text_color(rgb(muted()))
                        .child(Self::format_dur(Some(agg.percentile(0.95)))),
                )
                .child(
                    div()
                        .w(px(50.))
                        .text_right()
                        .text_color(if agg.errors > 0 {
                            rgb(error_text())
                        } else {
                            rgb(muted())
                        })
                        .child(agg.errors.to_string()),
                ),
            );
        }
        rows = rows.child(div().pt_3().text_sm().child("Processes"));
        if self.process_tree.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No processes in this trace."),
            );
        }
        for row in Self::process_rows(&self.process_tree, 0)
            .into_iter()
            .take(200)
        {
            rows = rows.child(row);
        }

        rows = rows.child(
            div()
                .pt_3()
                .text_sm()
                .child(format!("Unparsed lines ({})", self.trace.stats.unparsed)),
        );
        if self.trace.unparsed_lines.is_empty() {
            rows = rows.child(div().text_xs().text_color(rgb(muted())).child(
                if self.trace.stats.unparsed > 0 {
                    "Too many to record individually."
                } else {
                    "Every line was parsed."
                },
            ));
        }
        for line in self.trace.unparsed_lines.iter().take(100) {
            let text = line.raw.as_str(self.trace.text.as_str());
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .text_color(rgb(muted()))
                            .truncate()
                            .child(line.reason),
                    )
                    .child(div().flex_1().truncate().child(text.trim_end().to_owned())),
            );
        }

        rows = rows.child(div().pt_3().text_sm().child("Open file descriptors"));
        if self.fd_report.table.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No -y annotations in this trace (capture with strace -y)."),
            );
        } else {
            rows =
                rows.child(div().text_xs().text_color(rgb(muted())).child(
                    "Replayed from the -y annotations; the last known path per descriptor.",
                ));
            for (pid, fds) in self.fd_report.table.iter().take(6) {
                let exited = self.fd_report.exited.contains(pid);
                rows = rows.child(div().pt_2().text_xs().text_color(rgb(muted())).child(
                    if exited {
                        format!("thread {pid} (exited, {} left open)", fds.len())
                    } else {
                        format!("thread {pid}")
                    },
                ));
                for (fd, path) in fds.iter().take(15) {
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_1()
                            .text_xs()
                            .child(
                                div()
                                    .w(px(48.))
                                    .text_right()
                                    .text_color(rgb(muted()))
                                    .child(fd.to_string()),
                            )
                            .child(div().flex_1().truncate().child(path.clone())),
                    );
                }
            }
        }
        if !self.fd_report.repeated.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("Opened more than once"));
            for (path, count) in &self.fd_report.repeated {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_xs()
                        .child(
                            div()
                                .w(px(48.))
                                .text_right()
                                .text_color(rgb(palette().warning))
                                .child(format!("{count}x")),
                        )
                        .child(div().flex_1().truncate().child(path.clone())),
                );
            }
        }
        rows.into_any_element()
    }
}
