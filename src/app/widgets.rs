use super::*;

impl SyslumenApp {
    pub(super) fn format_time(t_ns: u64) -> String {
        let total_ms = t_ns / 1_000_000;
        let ms = total_ms % 1000;
        let secs = total_ms / 1000;
        let s = secs % 60;
        let m = (secs / 60) % 60;
        let h = (secs / 3600) % 24;
        format!("{h:02}:{m:02}:{s:02}.{ms:03}")
    }

    pub(super) fn format_dur(dur: Option<u64>) -> String {
        match dur {
            Some(ns) if ns >= 1_000_000 => format!("{:.2} ms", ns as f64 / 1e6),
            Some(ns) if ns >= 1_000 => format!("{:.1} us", ns as f64 / 1e3),
            Some(ns) => format!("{ns} ns"),
            None => "-".to_owned(),
        }
    }

    pub(super) fn ret_text(event: &Event, text: &str) -> String {
        match &event.ret {
            Ret::Int(value) => value.to_string(),
            Ret::Errno(span) => format!("-1 {}", span.as_str(text)),
            Ret::Unknown => "?".to_owned(),
        }
    }

    pub(super) fn category_color(name: &str) -> u32 {
        match name {
            "read" | "write" | "pread64" | "pwrite64" | "readv" | "writev" => palette().cat_file,
            "openat" | "open" | "close" | "stat" | "fstat" | "newfstatat" | "statx" | "access"
            | "lseek" | "getdents64" => palette().accent,
            "mmap" | "mprotect" | "munmap" | "brk" | "mremap" => palette().cat_mem,
            "clone" | "clone3" | "execve" | "exit" | "exit_group" | "wait4" => palette().warning,
            "futex" | "rt_sigprocmask" | "rt_sigaction" | "nanosleep" | "clock_nanosleep" => {
                palette().cat_lock
            }
            "socket" | "connect" | "accept" | "accept4" | "sendto" | "recvfrom" | "bind"
            | "listen" => palette().cat_net,
            _ => palette().muted_dim,
        }
    }

    /// The legend group of a syscall, matching the legend labels.
    pub(super) fn category_of(name: &str) -> &'static str {
        match name {
            "read" | "write" | "pread64" | "pwrite64" | "readv" | "writev" => "I/O",
            "openat" | "open" | "close" | "stat" | "fstat" | "newfstatat" | "statx" | "access"
            | "lseek" | "getdents64" => "file",
            "mmap" | "mprotect" | "munmap" | "brk" | "mremap" => "memory",
            "clone" | "clone3" | "execve" | "exit" | "exit_group" | "wait4" => "process",
            "futex" | "rt_sigprocmask" | "rt_sigaction" | "nanosleep" | "clock_nanosleep" => "sync",
            "socket" | "connect" | "accept" | "accept4" | "sendto" | "recvfrom" | "bind"
            | "listen" => "network",
            _ => "other",
        }
    }

    /// Makes a control reachable with Tab and activatable with Enter or Space.
    pub(super) fn activate(
        el: gpui::Stateful<Div>,
        entity: Entity<Self>,
        focusable: bool,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        el.tab_stop(focusable)
            .focus(|style| style.border_color(rgb(accent())))
            .on_key_down({
                let entity = entity.clone();
                move |event: &KeyDownEvent, _window, cx| {
                    let key = event.keystroke.key.as_str();
                    if key == "enter" || key == "space" {
                        entity.update(cx, |this, cx| {
                            action(this, cx);
                            cx.notify();
                        });
                    }
                }
            })
    }

    pub(super) fn tab_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        tab: Tab,
        active: Tab,
        tip: Entity<TooltipView>,
        focusable: bool,
    ) -> impl IntoElement {
        let key_entity = entity.clone();
        Self::activate(
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(if tab == active { panel() } else { bg() }))
                .text_color(rgb(if tab == active { text() } else { muted() }))
                .hover(|style| style.bg(rgb(palette().hover)))
                .tooltip(Self::tooltip_builder(tip))
                .tooltip_show_delay(Self::tooltip_delay())
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.tab = tab;
                        cx.notify();
                    });
                })
                .child(label)
                .role(Role::Tab)
                .aria_selected(tab == active)
                .aria_label(format!("{label} tab"))
                .aria_keyshortcuts(match tab {
                    Tab::Events => "1",
                    Tab::Timeline => "2",
                    Tab::Summary => "3",
                    Tab::Diff => "4",
                    Tab::Flame => "5",
                }),
            key_entity,
            focusable,
            move |this, _cx| this.tab = tab,
        )
    }

    pub(super) fn control_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        action: fn(&mut Self),
        tip: Entity<TooltipView>,
        focusable: bool,
    ) -> impl IntoElement {
        activate_button(
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(panel()))
                .border_1()
                .border_color(rgb(border()))
                .text_xs()
                .hover(|style| style.bg(rgb(palette().hover)))
                .tooltip(Self::tooltip_builder(tip))
                .tooltip_show_delay(Self::tooltip_delay())
                .child(label)
                .role(Role::Button)
                .aria_label(label),
            entity,
            focusable,
            move |this, _cx| action(this),
        )
    }
}

/// Adds a click handler plus keyboard activation (Tab stop, focus ring,
/// Enter or Space) to a stateful element.
pub(super) fn activate_button(
    el: gpui::Stateful<Div>,
    entity: Entity<SyslumenApp>,
    focusable: bool,
    action: impl Fn(&mut SyslumenApp, &mut Context<SyslumenApp>) + Clone + 'static,
) -> gpui::Stateful<Div> {
    let click_entity = entity.clone();
    let click_action = action.clone();
    el.tab_stop(focusable)
        .role(Role::Button)
        .focus(|style| style.border_color(rgb(accent())))
        .on_click(move |_, _, cx| {
            click_entity.update(cx, |this, cx| {
                click_action(this, cx);
                cx.notify();
            });
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                entity.update(cx, |this, cx| {
                    action(this, cx);
                    cx.notify();
                });
            }
        })
}

/// Inserts zero-width spaces into long unbroken runs, so a narrow pane can
/// wrap paths and argument blobs instead of clipping them. The visible text is
/// unchanged; only extra line-break opportunities are added.
pub(super) fn soft_wrap(text: &str) -> String {
    const RUN: usize = 16;
    let mut out = String::with_capacity(text.len() + text.len() / RUN);
    let mut run = 0usize;
    for ch in text.chars() {
        out.push(ch);
        if ch.is_whitespace() {
            run = 0;
            continue;
        }
        run += 1;
        if run == RUN {
            out.push('\u{200B}');
            run = 0;
        }
    }
    out
}
