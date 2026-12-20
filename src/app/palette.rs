use super::*;

/// One entry of the command palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteAction {
    Tab(Tab),
    ToggleErrors,
    ToggleBookmarks,
    ToggleNotes,
    ToggleFollow,
    ResetFilter,
    OpenFile,
    NewWindow,
    ExportMenu,
    Settings,
    Help,
    Home,
}

impl PaletteAction {
    fn label(self) -> &'static str {
        match self {
            Self::Tab(Tab::Events) => "Switch to the Events tab",
            Self::Tab(Tab::Timeline) => "Switch to the Timeline tab",
            Self::Tab(Tab::Summary) => "Switch to the Summary tab",
            Self::Tab(Tab::Diff) => "Switch to the Diff tab",
            Self::Tab(Tab::Flame) => "Switch to the Flame tab",
            Self::ToggleErrors => "Toggle errors only",
            Self::ToggleBookmarks => "Toggle bookmarks only",
            Self::ToggleNotes => "Toggle notes only",
            Self::ToggleFollow => "Follow the trace",
            Self::ResetFilter => "Reset the filter",
            Self::OpenFile => "Open a trace...",
            Self::NewWindow => "Open a new window",
            Self::ExportMenu => "Export...",
            Self::Settings => "Open settings",
            Self::Help => "Open help",
            Self::Home => "Go to the welcome screen",
        }
    }
}

/// Subsequence match, case-insensitive: "swe" matches "Switch to the Events".
fn fuzzy_match(haystack: &str, needle: &str) -> bool {
    let mut needle = needle.chars().flat_map(char::to_lowercase);
    let mut next = needle.next();
    for c in haystack.chars().flat_map(char::to_lowercase) {
        if let Some(wanted) = next
            && wanted == c
        {
            next = needle.next();
        }
        if next.is_none() {
            return true;
        }
    }
    next.is_none()
}

impl SyslumenApp {
    fn all_palette_actions() -> Vec<PaletteAction> {
        vec![
            PaletteAction::Tab(Tab::Events),
            PaletteAction::Tab(Tab::Timeline),
            PaletteAction::Tab(Tab::Summary),
            PaletteAction::Tab(Tab::Diff),
            PaletteAction::Tab(Tab::Flame),
            PaletteAction::ToggleErrors,
            PaletteAction::ToggleBookmarks,
            PaletteAction::ToggleNotes,
            PaletteAction::ToggleFollow,
            PaletteAction::ResetFilter,
            PaletteAction::OpenFile,
            PaletteAction::NewWindow,
            PaletteAction::ExportMenu,
            PaletteAction::Settings,
            PaletteAction::Help,
            PaletteAction::Home,
        ]
    }

    /// The actions matching the typed query, in list order.
    pub(super) fn filtered_palette_actions(&self) -> Vec<PaletteAction> {
        let needle = self.ui.palette_query.trim().to_lowercase();
        Self::all_palette_actions()
            .into_iter()
            .filter(|action| fuzzy_match(action.label(), &needle))
            .collect()
    }

    pub(super) fn on_palette_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let count = self.filtered_palette_actions().len();
        match keystroke.key.as_str() {
            "escape" => self.ui.show_palette = false,
            "enter" => self.run_palette_action(cx),
            "up" => self.ui.palette_selected = self.ui.palette_selected.saturating_sub(1),
            "down" => {
                if count > 0 {
                    self.ui.palette_selected = (self.ui.palette_selected + 1).min(count - 1);
                }
            }
            "backspace" => {
                self.ui.palette_query.pop();
                self.ui.palette_selected = 0;
            }
            _ => {
                if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.ui.palette_query.push_str(text);
                    self.ui.palette_selected = 0;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn run_palette_action(&mut self, cx: &mut Context<Self>) {
        let actions = self.filtered_palette_actions();
        let Some(action) = actions.get(self.ui.palette_selected).copied() else {
            return;
        };
        self.ui.show_palette = false;
        match action {
            PaletteAction::Tab(tab) => self.ui.tab = tab,
            PaletteAction::ToggleErrors => {
                self.session.errors_only = !self.session.errors_only;
                self.apply_filter();
            }
            PaletteAction::ToggleBookmarks => {
                self.ui.bookmarked_only = !self.ui.bookmarked_only;
                self.apply_filter();
            }
            PaletteAction::ToggleNotes => {
                self.ui.notes_only = !self.ui.notes_only;
                self.apply_filter();
            }
            PaletteAction::ToggleFollow => self.toggle_follow(cx),
            PaletteAction::ResetFilter => {
                self.session.query.clear();
                self.session.errors_only = false;
                self.ui.bookmarked_only = false;
                self.ui.notes_only = false;
                self.session.min_duration_index = 0;
                self.session.time_range = None;
                self.apply_filter();
            }
            PaletteAction::OpenFile => self.pick_file(cx),
            PaletteAction::NewWindow => self.open_new_window(cx),
            PaletteAction::ExportMenu => self.open_export_menu(cx),
            PaletteAction::Settings => self.ui.show_settings = true,
            PaletteAction::Help => self.ui.show_help = true,
            PaletteAction::Home => self.go_home(cx),
        }
        cx.notify();
    }

    pub(super) fn render_palette(&mut self, _entity: Entity<Self>) -> AnyElement {
        let actions = self.filtered_palette_actions();
        let selected = self
            .ui
            .palette_selected
            .min(actions.len().saturating_sub(1));
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(80.))
            .bg(rgba(0x000000cc))
            .child(
                div()
                    .w(px(560.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(panel()))
                    .border_1()
                    .border_color(rgb(border()))
                    .child(
                        div()
                            .id("palette-input")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(bg()))
                            .border_1()
                            .border_color(rgb(accent()))
                            .text_xs()
                            .text_color(rgb(if self.ui.palette_query.is_empty() {
                                muted()
                            } else {
                                text()
                            }))
                            .role(Role::TextInput)
                            .aria_label("Command palette")
                            .child(if self.ui.palette_query.is_empty() {
                                "type an action...".to_owned()
                            } else {
                                format!("{}|", self.ui.palette_query)
                            }),
                    )
                    .children(actions.iter().take(10).enumerate().map(|(index, action)| {
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .text_xs()
                            .bg(rgb(if index == selected {
                                palette().accent_bg
                            } else {
                                panel()
                            }))
                            .text_color(rgb(if index == selected {
                                palette().accent_soft
                            } else {
                                text()
                            }))
                            .child(action.label())
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(muted()))
                            .child("up/down to move, enter to run, esc to close (ctrl-k opens it)"),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fuzzy_match;

    #[test]
    fn fuzzy_matching_is_a_case_insensitive_subsequence() {
        assert!(fuzzy_match("Switch to the Events tab", "swe"));
        assert!(fuzzy_match("Switch to the Events tab", "SWITCH"));
        assert!(fuzzy_match("anything", ""));
        assert!(!fuzzy_match("read", "open"));
        assert!(!fuzzy_match("abc", "abcd"));
    }
}
