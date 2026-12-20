use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    Comfortable,
}

impl Density {
    pub fn row_height(self) -> f32 {
        match self {
            Self::Compact => 22.0,
            Self::Comfortable => 30.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Comfortable",
        }
    }
}

/// Default widths of the time, pid, syscall, result and duration columns.
pub const DEFAULT_COLUMN_WIDTHS: [f32; 5] = [88.0, 52.0, 120.0, 90.0, 72.0];

/// One column of the event table, addressable in the settings order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnId {
    Time,
    Pid,
    Syscall,
    Args,
    Result,
    Duration,
    /// Which merged file an event came from (off by default).
    File,
}

impl ColumnId {
    /// The default columns in their default order.
    pub const ALL: [ColumnId; 6] = [
        ColumnId::Time,
        ColumnId::Pid,
        ColumnId::Syscall,
        ColumnId::Args,
        ColumnId::Result,
        ColumnId::Duration,
    ];

    /// Every column, including the optional ones, for the chooser list.
    pub const EVERY: [ColumnId; 7] = [
        ColumnId::Time,
        ColumnId::Pid,
        ColumnId::Syscall,
        ColumnId::Args,
        ColumnId::Result,
        ColumnId::Duration,
        ColumnId::File,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Pid => "pid",
            Self::Syscall => "syscall",
            Self::Args => "args",
            Self::Result => "result",
            Self::Duration => "duration",
            Self::File => "file",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    HighContrast,
    ColorBlind,
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::HighContrast => "High contrast",
            Self::ColorBlind => "Color-blind safe",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tooltip_delay_ms: u64,
    pub export_format: ExportFormat,
    pub saved_filters: Vec<SavedFilter>,
    pub bookmarks: HashMap<String, Vec<usize>>,
    pub notes: HashMap<String, HashMap<usize, String>>,
    /// Action id to key, for shortcuts the user changed.
    pub keymap: HashMap<String, String>,
    /// Window geometry, recent files and what to restore on start.
    ///
    /// The sub-structs are flattened, so the config file keeps its flat
    /// one-key-per-setting shape.
    #[serde(flatten)]
    pub window: WindowSettings,
    /// Density, font size and the widths of the table and its panes.
    #[serde(flatten)]
    pub table: TableSettings,
    /// Theme and per-role palette overrides.
    #[serde(flatten)]
    pub colors: ColorSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
/// Window geometry and recent files.
///
/// Fields are renamed back to their historical flat keys so the config file
/// written by older versions keeps loading unchanged.
pub struct WindowSettings {
    #[serde(rename = "window_width")]
    pub width: f32,
    #[serde(rename = "window_height")]
    pub height: f32,
    /// Last window origin; `None` until the window was moved once.
    #[serde(rename = "window_x", default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(rename = "window_y", default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    pub restore_last: bool,
    pub last_file: Option<String>,
    pub recent_files: Vec<String>,
    /// Recent entries the user pinned; they are never trimmed or cleared.
    #[serde(default)]
    pub pinned_files: Vec<String>,
    /// Top visible row per file path, restored when the file is opened again.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub scroll_positions: std::collections::HashMap<String, usize>,
    /// The tab and filter of the last view, restored with `restore_last`.
    #[serde(default)]
    pub last_session: LastSession,
}

/// What the window looked like last time, for `restore_last`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastSession {
    pub tab: Option<String>,
    pub filter: String,
    pub errors_only: bool,
    pub min_duration_index: usize,
    pub custom_duration: Option<u64>,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            width: 1400.0,
            height: 900.0,
            x: None,
            y: None,
            restore_last: false,
            last_file: None,
            recent_files: Vec::new(),
            pinned_files: Vec::new(),
            scroll_positions: std::collections::HashMap::new(),
            last_session: LastSession::default(),
        }
    }
}

impl WindowSettings {
    /// Moves a path to the front of the recent list, keeping it short.
    /// Pinned entries are never trimmed away.
    pub fn remember_recent(&mut self, path: &str) {
        self.recent_files.retain(|entry| entry != path);
        self.recent_files.insert(0, path.to_owned());
        while self.recent_files.len() > 8 {
            match self
                .recent_files
                .iter()
                .rposition(|entry| !self.pinned_files.contains(entry))
            {
                Some(index) => {
                    self.recent_files.remove(index);
                }
                None => break,
            }
        }
    }

    /// Drops one recent entry (pinned or not).
    pub fn remove_recent(&mut self, path: &str) {
        self.recent_files.retain(|entry| entry != path);
        self.pinned_files.retain(|entry| entry != path);
    }

    /// Clears the recent list but keeps the pinned entries.
    pub fn clear_recent(&mut self) {
        self.recent_files
            .retain(|entry| self.pinned_files.contains(entry));
    }

    /// Pins or unpins a recent entry.
    pub fn toggle_pin(&mut self, path: &str) {
        if let Some(index) = self.pinned_files.iter().position(|entry| entry == path) {
            self.pinned_files.remove(index);
        } else {
            self.pinned_files.push(path.to_owned());
        }
    }

    pub fn is_pinned(&self, path: &str) -> bool {
        self.pinned_files.iter().any(|entry| entry == path)
    }

    /// Remembers where the user was reading in a file.
    pub fn remember_scroll(&mut self, path: String, top_row: usize) {
        self.scroll_positions.insert(path, top_row);
        // Keep the map bounded: drop entries for files no longer recent.
        if self.scroll_positions.len() > 32 {
            let recent = self.recent_files.clone();
            self.scroll_positions
                .retain(|path, _| recent.contains(path));
        }
    }

    pub fn scroll_for(&self, path: &str) -> Option<usize> {
        self.scroll_positions.get(path).copied()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TableSettings {
    pub density: Density,
    pub font_size: u8,
    /// Widths of the time, pid, syscall, result and duration columns.
    pub column_widths: [f32; 5],
    /// Width of the event detail pane.
    pub detail_width: f32,
    /// Width of the args column.
    pub args_width: f32,
    /// Visible columns, in display order; a column left out is hidden.
    pub columns: Vec<ColumnId>,
}

impl TableSettings {
    /// The stored order with duplicates dropped; an empty list falls back to
    /// every column so the table is never blank.
    pub fn visible_columns(&self) -> Vec<ColumnId> {
        let mut seen = Vec::new();
        for &column in &self.columns {
            if !seen.contains(&column) {
                seen.push(column);
            }
        }
        if seen.is_empty() {
            seen = ColumnId::ALL.to_vec();
        }
        seen
    }
}

impl Default for TableSettings {
    fn default() -> Self {
        Self {
            density: Density::Compact,
            font_size: 1,
            column_widths: DEFAULT_COLUMN_WIDTHS,
            detail_width: 320.0,
            args_width: 464.0,
            columns: ColumnId::ALL.to_vec(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorSettings {
    pub theme: Theme,
    /// Pick the light or dark theme from the desktop's color scheme.
    #[serde(default)]
    pub follow_system: bool,
    /// Color overrides per palette role, as "#rrggbb".
    pub palette_overrides: HashMap<String, String>,
}

impl Default for ColorSettings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            follow_system: false,
            palette_overrides: HashMap::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tooltip_delay_ms: 600,
            export_format: ExportFormat::Csv,
            saved_filters: Vec::new(),
            bookmarks: HashMap::new(),
            notes: HashMap::new(),
            keymap: HashMap::new(),
            window: WindowSettings::default(),
            table: TableSettings::default(),
            colors: ColorSettings::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Csv,
    Json,
    Markdown,
    Html,
    /// Chrome trace-event JSON, also read by Perfetto.
    #[serde(rename = "chrome")]
    ChromeTrace,
}

impl ExportFormat {
    /// Parses the CLI names: csv, json, markdown (md), html, chrome.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "csv" => Some(Self::Csv),
            "json" => Some(Self::Json),
            "markdown" | "md" => Some(Self::Markdown),
            "html" => Some(Self::Html),
            "chrome" => Some(Self::ChromeTrace),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::ChromeTrace => "Chrome trace",
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Csv => "syslumen-export.csv",
            Self::Json => "syslumen-export.json",
            Self::Markdown => "syslumen-export.md",
            Self::Html => "syslumen-export.html",
            Self::ChromeTrace => "syslumen-trace.json",
        }
    }

    pub fn glob(self) -> &'static str {
        match self {
            Self::Csv => "*.csv",
            Self::Json => "*.json",
            Self::Markdown => "*.md",
            Self::Html => "*.html",
            Self::ChromeTrace => "*.json",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedFilter {
    pub label: String,
    pub query: String,
    pub errors_only: bool,
    pub min_duration_index: usize,
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        // Unit tests must never touch the real user config.
        #[cfg(test)]
        {
            Some(std::env::temp_dir().join(format!(
                "syslumen-test-config-{}-{:?}.json",
                std::process::id(),
                std::thread::current().id()
            )))
        }
        #[cfg(not(test))]
        {
            let base = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
                })?;
            Some(base.join("syslumen").join("config.json"))
        }
    }

    /// Parses a settings file (the same shape as the config).
    pub(crate) fn from_json(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(settings) => settings,
            Err(_) => {
                // Keep the broken file for the user instead of overwriting it.
                let broken = path.with_extension("json.broken");
                crate::log::warn(format_args!(
                    "config was corrupt, moved to {}",
                    broken.display()
                ));
                let _ = std::fs::rename(&path, broken);
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        self.save_to(&path);
    }

    /// Writes through a sibling temporary file and a rename, so a crash or a
    /// second instance never leaves a truncated config behind.
    fn save_to(&self, path: &std::path::Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        // Notes and bookmarks are private: never leave the file world-readable.
        #[cfg(unix)]
        let written = {
            use std::io::Write as _;
            use std::os::unix::fs::OpenOptionsExt as _;
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)
                .and_then(|mut file| file.write_all(text.as_bytes()))
        };
        #[cfg(not(unix))]
        let written = std::fs::write(&tmp, text);
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{
        ColorSettings, ColumnId, Density, ExportFormat, LastSession, SavedFilter, Settings,
        TableSettings, Theme, WindowSettings,
    };

    #[test]
    fn round_trips_through_json() {
        let settings = Settings {
            tooltip_delay_ms: 0,
            bookmarks: HashMap::from([("/tmp/trace.log".to_owned(), vec![3, 7])]),
            notes: HashMap::from([(
                "/tmp/trace.log".to_owned(),
                HashMap::from([(7, "slow call".to_owned())]),
            )]),
            export_format: ExportFormat::Json,
            keymap: HashMap::from([("errors".to_owned(), "q".to_owned())]),
            saved_filters: vec![SavedFilter {
                label: "openat + errors".to_owned(),
                query: "openat".to_owned(),
                errors_only: true,
                min_duration_index: 2,
            }],
            window: WindowSettings {
                width: 1200.0,
                height: 800.0,
                x: Some(10.0),
                y: Some(20.0),
                restore_last: true,
                last_file: Some("/tmp/trace.log".to_owned()),
                recent_files: vec!["/tmp/trace.log".to_owned()],
                pinned_files: vec!["/tmp/trace.log".to_owned()],
                scroll_positions: std::collections::HashMap::from([(
                    "/tmp/trace.log".to_owned(),
                    3,
                )]),
                last_session: LastSession {
                    tab: Some("timeline".to_owned()),
                    filter: "openat".to_owned(),
                    errors_only: true,
                    min_duration_index: 2,
                    custom_duration: Some(500),
                },
            },
            table: TableSettings {
                density: Density::Comfortable,
                font_size: 2,
                column_widths: [100.0, 60.0, 130.0, 95.0, 80.0],
                detail_width: 360.0,
                args_width: 500.0,
                columns: vec![ColumnId::Duration, ColumnId::Args, ColumnId::Time],
            },
            colors: ColorSettings {
                theme: Theme::Light,
                follow_system: true,
                palette_overrides: HashMap::from([("accent".to_owned(), "#ff0000".to_owned())]),
            },
        };
        let text = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.table.density, Density::Comfortable);
        assert_eq!(back.tooltip_delay_ms, 0);
        assert!(back.window.restore_last);
        assert_eq!(back.window.last_file.as_deref(), Some("/tmp/trace.log"));
        assert_eq!(back.window.recent_files, vec!["/tmp/trace.log".to_owned()]);
        assert_eq!(back.bookmarks["/tmp/trace.log"], vec![3, 7]);
        assert_eq!(back.notes["/tmp/trace.log"][&7], "slow call");
        assert_eq!(back.table.font_size, 2);
        assert_eq!(back.export_format, ExportFormat::Json);
        assert_eq!(back.window.width, 1200.0);
        assert_eq!(back.window.height, 800.0);
        assert_eq!(back.colors.theme, Theme::Light);
        assert_eq!(back.table.column_widths, [100.0, 60.0, 130.0, 95.0, 80.0]);
        assert_eq!(back.keymap.get("errors").map(String::as_str), Some("q"));
        assert_eq!(back.table.detail_width, 360.0);
        assert_eq!(back.table.args_width, 500.0);
        assert_eq!(
            back.table.columns,
            vec![ColumnId::Duration, ColumnId::Args, ColumnId::Time]
        );
        assert_eq!(
            back.colors
                .palette_overrides
                .get("accent")
                .map(String::as_str),
            Some("#ff0000")
        );
        assert_eq!(back.saved_filters.len(), 1);
        assert_eq!(back.saved_filters[0].query, "openat");
        assert!(back.saved_filters[0].errors_only);
    }

    #[test]
    fn saves_atomically_and_reads_back() {
        let path = std::env::temp_dir().join(format!(
            "syslumen-settings-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let settings = Settings {
            table: TableSettings {
                density: Density::Comfortable,
                ..Default::default()
            },
            ..Settings::default()
        };
        settings.save_to(&path);
        let back: Settings =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.table.density, Density::Comfortable);
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.table.density, Density::Compact);
        assert_eq!(settings.tooltip_delay_ms, 600);
        assert!(!settings.window.restore_last);
        assert!(settings.saved_filters.is_empty());
    }

    #[test]
    fn recent_files_can_be_pinned_removed_and_cleared() {
        let mut window = WindowSettings::default();
        for name in ["a", "b", "c"] {
            window.remember_recent(name);
        }
        assert_eq!(window.recent_files, ["c", "b", "a"]);
        window.toggle_pin("a");
        assert!(window.is_pinned("a"));
        window.remember_recent("d");
        window.clear_recent();
        assert_eq!(window.recent_files, ["a"], "clear keeps the pinned entry");
        window.remove_recent("a");
        assert!(window.recent_files.is_empty());
        assert!(!window.is_pinned("a"), "removing also unpins");
    }

    #[test]
    fn pinned_recent_files_survive_the_cap() {
        let mut window = WindowSettings::default();
        window.remember_recent("keep");
        window.toggle_pin("keep");
        for index in 0..12 {
            window.remember_recent(&format!("f{index}"));
        }
        assert!(window.recent_files.len() <= 8);
        assert!(window.recent_files.contains(&"keep".to_owned()));
    }

    #[test]
    fn scroll_positions_are_bounded() {
        let mut window = WindowSettings::default();
        window.remember_recent("keep.log");
        for index in 0..33 {
            window.remember_scroll(format!("f{index}.log"), index);
        }
        // Over the cap: only entries of recent files survive.
        assert!(window.scroll_positions.len() <= 1);
        window.remember_scroll("keep.log".to_owned(), 7);
        assert_eq!(window.scroll_for("keep.log"), Some(7));
    }

    #[test]
    fn export_format_names() {
        for (name, format) in [
            ("csv", ExportFormat::Csv),
            ("json", ExportFormat::Json),
            ("md", ExportFormat::Markdown),
            ("markdown", ExportFormat::Markdown),
            ("html", ExportFormat::Html),
            ("chrome", ExportFormat::ChromeTrace),
        ] {
            assert_eq!(ExportFormat::from_name(name), Some(format), "{name}");
        }
        assert_eq!(ExportFormat::from_name("nope"), None);
    }

    #[test]
    fn json_round_trips() {
        let mut settings = Settings::default();
        settings.colors.theme = Theme::ColorBlind;
        settings.keymap.insert("errors".to_owned(), "q".to_owned());
        settings.window.x = Some(120.0);
        settings.window.y = Some(-40.0);
        let text = serde_json::to_string(&settings).unwrap();
        let restored = Settings::from_json(&text).unwrap();
        assert_eq!(restored.colors.theme, Theme::ColorBlind);
        assert_eq!(restored.keymap.get("errors").map(String::as_str), Some("q"));
        assert_eq!(restored.window.x, Some(120.0));
        assert_eq!(restored.window.y, Some(-40.0));
        assert!(Settings::from_json("not json").is_none());
    }

    #[test]
    fn recovers_from_a_corrupt_config() {
        let path = Settings::path().unwrap();
        std::fs::write(&path, "{not json").unwrap();
        let settings = Settings::load();
        assert_eq!(settings.tooltip_delay_ms, 600);
        assert!(path.with_extension("json.broken").exists());
        let _ = std::fs::remove_file(path.with_extension("json.broken"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn written_config_is_private() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = Settings::path().unwrap();
            Settings::default().save();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn keeps_the_flat_json_shape() {
        // The grouped structs are flattened, so a config written by an older
        // version still loads and keeps its one-key-per-setting shape.
        let flat =
            r#"{"density":"comfortable","window_width":1200.0,"theme":"light","font_size":2}"#;
        let settings: Settings = serde_json::from_str(flat).unwrap();
        assert_eq!(settings.table.density, Density::Comfortable);
        assert_eq!(settings.window.width, 1200.0);
        assert_eq!(settings.colors.theme, Theme::Light);
        assert_eq!(settings.table.font_size, 2);
        let text = serde_json::to_string(&settings).unwrap();
        assert!(text.contains(r#""density":"comfortable""#));
        assert!(text.contains(r#""window_width":1200.0"#));
        assert!(text.contains(r#""palette_overrides":{}"#));
    }
}
