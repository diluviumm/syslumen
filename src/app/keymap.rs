/// Global shortcuts: action id, default key and the label shown in Settings.
pub(super) const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("search", "/", "Focus the filter"),
    ("help", "?", "Open help"),
    ("bookmark", "b", "Bookmark the selected event"),
    ("note", "n", "Focus the note field"),
    ("copy", "y", "Copy the selected line"),
    ("errors", "e", "Toggle errors only"),
    ("duration", "d", "Cycle the minimum duration"),
    ("bookmarks_only", "x", "Toggle bookmarks only"),
    ("notes_only", "i", "Toggle notes only"),
    ("follow", "f", "Follow the trace"),
    ("open", "o", "Open a trace"),
    ("new_window", "w", "Open a new window"),
    ("settings", "s", "Open settings"),
    ("man", "m", "Open the man page of the selected syscall"),
];

/// Keys the app always uses, so they cannot be assigned to a shortcut.
pub(super) const RESERVED_KEYS: &[&str] = &[
    "escape", "enter", "up", "down", "left", "right", "home", "end", "j", "k", "g", "G", "pageup",
    "pagedown", "1", "2", "3", "4", "5", "[", "]",
];

pub(super) fn default_key(action: &str) -> &'static str {
    SHORTCUTS
        .iter()
        .find(|(id, _, _)| *id == action)
        .map(|(_, key, _)| *key)
        .unwrap_or("")
}
