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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    HighContrast,
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::HighContrast => "High contrast",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub density: Density,
    pub tooltip_delay_ms: u64,
    pub restore_last: bool,
    pub last_file: Option<String>,
    pub recent_files: Vec<String>,
    pub saved_filters: Vec<SavedFilter>,
    pub bookmarks: HashMap<String, Vec<usize>>,
    pub notes: HashMap<String, HashMap<usize, String>>,
    pub font_size: u8,
    pub export_format: ExportFormat,
    pub window_width: f32,
    pub window_height: f32,
    pub theme: Theme,
    /// Widths of the time, pid, syscall, result and duration columns.
    pub column_widths: [f32; 5],
    /// Action id to key, for shortcuts the user changed.
    pub keymap: HashMap<String, String>,
    /// Width of the event detail pane.
    pub detail_width: f32,
    /// Width of the args column.
    pub args_width: f32,
    /// Color overrides per palette role, as "#rrggbb".
    pub palette_overrides: HashMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            density: Density::Compact,
            tooltip_delay_ms: 600,
            restore_last: false,
            last_file: None,
            recent_files: Vec::new(),
            saved_filters: Vec::new(),
            bookmarks: HashMap::new(),
            notes: HashMap::new(),
            font_size: 1,
            export_format: ExportFormat::Csv,
            window_width: 1400.0,
            window_height: 900.0,
            theme: Theme::Dark,
            column_widths: DEFAULT_COLUMN_WIDTHS,
            keymap: HashMap::new(),
            detail_width: 320.0,
            args_width: 464.0,
            palette_overrides: HashMap::new(),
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
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Csv => "syslumen-export.csv",
            Self::Json => "syslumen-export.json",
            Self::Markdown => "syslumen-export.md",
            Self::Html => "syslumen-export.html",
        }
    }

    pub fn glob(self) -> &'static str {
        match self {
            Self::Csv => "*.csv",
            Self::Json => "*.json",
            Self::Markdown => "*.md",
            Self::Html => "*.html",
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
            Some(
                std::env::temp_dir()
                    .join(format!("syslumen-test-config-{}.json", std::process::id())),
            )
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

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Moves a path to the front of the recent list, keeping it short.
    pub fn remember_recent(&mut self, path: &str) {
        self.recent_files.retain(|entry| entry != path);
        self.recent_files.insert(0, path.to_owned());
        self.recent_files.truncate(8);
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
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{Density, ExportFormat, SavedFilter, Settings, Theme};

    #[test]
    fn round_trips_through_json() {
        let settings = Settings {
            density: Density::Comfortable,
            tooltip_delay_ms: 0,
            restore_last: true,
            last_file: Some("/tmp/trace.log".to_owned()),
            recent_files: vec!["/tmp/trace.log".to_owned()],
            bookmarks: HashMap::from([("/tmp/trace.log".to_owned(), vec![3, 7])]),
            notes: HashMap::from([(
                "/tmp/trace.log".to_owned(),
                HashMap::from([(7, "slow call".to_owned())]),
            )]),
            font_size: 2,
            export_format: ExportFormat::Json,
            window_width: 1200.0,
            window_height: 800.0,
            theme: Theme::Light,
            column_widths: [100.0, 60.0, 130.0, 95.0, 80.0],
            keymap: HashMap::from([("errors".to_owned(), "q".to_owned())]),
            detail_width: 360.0,
            args_width: 500.0,
            palette_overrides: HashMap::from([("accent".to_owned(), "#ff0000".to_owned())]),
            saved_filters: vec![SavedFilter {
                label: "openat + errors".to_owned(),
                query: "openat".to_owned(),
                errors_only: true,
                min_duration_index: 2,
            }],
        };
        let text = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.density, Density::Comfortable);
        assert_eq!(back.tooltip_delay_ms, 0);
        assert!(back.restore_last);
        assert_eq!(back.last_file.as_deref(), Some("/tmp/trace.log"));
        assert_eq!(back.recent_files, vec!["/tmp/trace.log".to_owned()]);
        assert_eq!(back.bookmarks["/tmp/trace.log"], vec![3, 7]);
        assert_eq!(back.notes["/tmp/trace.log"][&7], "slow call");
        assert_eq!(back.font_size, 2);
        assert_eq!(back.export_format, ExportFormat::Json);
        assert_eq!(back.window_width, 1200.0);
        assert_eq!(back.window_height, 800.0);
        assert_eq!(back.theme, Theme::Light);
        assert_eq!(back.column_widths, [100.0, 60.0, 130.0, 95.0, 80.0]);
        assert_eq!(back.keymap.get("errors").map(String::as_str), Some("q"));
        assert_eq!(back.detail_width, 360.0);
        assert_eq!(back.args_width, 500.0);
        assert_eq!(
            back.palette_overrides.get("accent").map(String::as_str),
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
            density: Density::Comfortable,
            ..Settings::default()
        };
        settings.save_to(&path);
        let back: Settings =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.density, Density::Comfortable);
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.density, Density::Compact);
        assert_eq!(settings.tooltip_delay_ms, 600);
        assert!(!settings.restore_last);
        assert!(settings.saved_filters.is_empty());
    }
}
