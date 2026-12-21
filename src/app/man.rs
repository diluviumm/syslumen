use super::*;

impl SyslumenApp {
    /// Opens the man page of the selected syscall in a modal.
    pub(super) fn open_man_for_selected(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.ui.selected else {
            self.set_status(
                "Select an event first: its syscall's man page opens here.",
                cx,
            );
            return;
        };
        let name = self.session.trace.events[index]
            .name
            .as_str(self.session.trace.text.as_str())
            .to_owned();
        self.ui.man_page = Some(name.clone());
        self.ui.man_text = None;
        let still_open = name.clone();
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { man_text(&name) })
                .await;
            this.update(cx, |this, cx| {
                // The user may have closed it, or asked for another syscall.
                if this.ui.man_page.as_deref() == Some(still_open.as_str()) {
                    this.ui.man_text = Some(text);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_man(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(name) = self.ui.man_page.clone() else {
            return div().into_any_element();
        };
        let close_tip = self.tip("Close the man page (Esc).", cx);
        let lines: Vec<String> = match &self.ui.man_text {
            Some(text) => text.lines().map(str::to_owned).collect(),
            None => vec!["Loading the man page...".to_owned()],
        };
        let count = lines.len();
        div()
            .id("man-overlay")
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
                    .w(px(760.))
                    .max_w_full()
                    .h(px(560.))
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
                            .child(div().text_base().child(format!("man {name}")))
                            .child(
                                activate_button(
                                    div()
                                        .id("close-man")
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
                                    |this, _cx| {
                                        this.ui.man_page = None;
                                        this.ui.man_text = None;
                                    },
                                )
                                .child("close"),
                            ),
                    )
                    .child(div().flex_1().min_h_0().child(uniform_list(
                        "man-lines",
                        count,
                        move |range, _window, _cx| {
                            range
                                .map(|i| {
                                    div()
                                        .h(px(16.))
                                        .flex()
                                        .items_center()
                                        .font_family("monospace")
                                        .text_xs()
                                        .child(lines[i].clone())
                                })
                                .collect()
                        },
                    ))),
            )
            .into_any_element()
    }
}

/// The text of a syscall's man page: section 2 first, then 3, cleaned of
/// groff overstrikes. A friendly line when the page (or `man` itself) is
/// missing.
fn man_text(name: &str) -> String {
    for section in ["2", "3"] {
        let output = std::process::Command::new("man")
            .args(["-P", "cat", section, name])
            .env("MANPAGER", "cat")
            .env("PAGER", "cat")
            .output();
        if let Ok(output) = output
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if !text.trim().is_empty() {
                return strip_overstrike(&text);
            }
        }
    }
    format!("No man page for {name} on this system.")
}

/// Groff marks bold as `x\bx` and underline as `_\bx`: keep one character.
fn strip_overstrike(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{8}' {
            out.pop();
        } else if chars.peek() == Some(&'\u{8}') {
            // The next character overwrites this one; keep the last of the pair.
            chars.next();
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overstrikes_collapse_to_one_character() {
        assert_eq!(strip_overstrike("r\u{8}re\u{8}ea\u{8}ad\u{8}d"), "read");
        assert_eq!(strip_overstrike("_\u{8}x"), "x");
        assert_eq!(strip_overstrike("plain"), "plain");
    }

    #[test]
    fn a_missing_page_gets_a_friendly_line() {
        let text = man_text("no_such_syscall_zzz");
        assert!(
            text.contains("No man page for no_such_syscall_zzz"),
            "{text}"
        );
    }

    #[test]
    fn a_real_page_is_read_when_man_is_installed() {
        let text = man_text("read");
        if text.starts_with("No man page") {
            return; // man(1) or its pages are not installed here
        }
        assert!(text.to_lowercase().contains("read"), "{}", &text[..200]);
    }
}
