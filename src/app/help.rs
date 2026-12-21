use super::*;

impl SyslumenApp {
    pub(super) fn render_help(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close_tip = self.tip("Close help (Esc).", cx);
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
                                        .hover(|style| style.bg(rgb(palette().hover)))
                                        .tooltip(Self::tooltip_builder(close_tip.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay()),
                                    entity.clone(),
                                    true,
                                    |this, _cx| this.ui.show_help = false,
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
                                "The text box matches the syscall name, its arguments (including file paths) or the thread id. Use fields: pid:1234, syscall:openat, path:/etc, errno:ENOENT, cat:network (the syscall family: io, file, memory, process, sync, network), time:16:50 (the clock time shown in the table), fd:3 (a descriptor, by the same rule as the fd jump), re:^open.* for a regular expression, and a leading - to exclude (e.g. -read). A leading ? searches without filtering, and n / N jump between the matches. errors only keeps calls that returned -1. The duration chip hides calls faster than the chosen threshold.",
                            ))
                            .child(section(
                                "Keyboard",
                                "j / k or arrow keys: move between events. g / G: first / last. [ / ]: jump between the events of one file descriptor. page up / page down: jump 20 rows. alt+left / alt+right: filter history. ctrl+k: command palette. 1-5: switch tabs. esc: close. Everything else is configurable in Settings -> Keyboard shortcuts; the defaults are / filter, ? help, m man page, e errors, d duration, x bookmarks, i notes, f follow, o open, s settings, b bookmark, n note and y copy.",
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

    pub(super) fn render_export_menu(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.ui.settings.export_format;
        let count = self.session.visible.len();
        let format_tip = self.tip("Export the visible events in this format.", cx);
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
                    .hover(|style| style.bg(rgb(palette().hover)))
                    .tooltip(Self::tooltip_builder(format_tip.clone()))
                    .tooltip_show_delay(Self::tooltip_delay()),
                entity,
                true,
                move |this, cx| {
                    this.set_export_format(format);
                    this.export_visible(cx);
                },
            )
            .aria_label(format!("Export as {}", format.label()))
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
}
