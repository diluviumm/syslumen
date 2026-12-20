use super::*;

impl SyslumenApp {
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
                            .track_focus(&self.ui.command_focus)
                            .role(Role::TextInput)
                            .aria_label("Command to run under strace")
                            .aria_value(self.ui.command.clone())
                            .on_key_down(cx.listener(Self::on_command_key_down))
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.ui.command_focus, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(rgb(if self.ui.command.is_empty() {
                                        muted()
                                    } else {
                                        text()
                                    }))
                                    .child(if self.ui.command.is_empty() {
                                        "run a command under strace...".to_owned()
                                    } else {
                                        format!("{}|", self.ui.command)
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
                        .child(if self.ui.running_command.is_some() {
                            "running..."
                        } else {
                            "run under strace"
                        }),
                    ),
            )
            .children(self.ui.running_command.as_ref().map(|command| {
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!("running: {command}"))
            }))
            .children((!self.ui.settings.window.recent_files.is_empty()).then(|| {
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
                                        this.ui.settings.window.clear_recent();
                                        this.save_settings_soon(cx);
                                        cx.notify();
                                    },
                                )
                                .aria_label("Clear recent files, keeping pinned ones")
                                .child("clear"),
                            ),
                    )
                    .children(self.ui.settings.window.recent_files.iter().enumerate().map(
                        |(index, path)| {
                            let name = std::path::Path::new(path)
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or(path)
                                .to_owned();
                            let pinned = self.ui.settings.window.is_pinned(path);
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
                                            this.ui.settings.window.toggle_pin(&pin_path);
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
                                            this.ui.settings.window.remove_recent(&remove_path);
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
