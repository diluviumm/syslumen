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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub density: Density,
    pub tooltip_delay_ms: u64,
    pub restore_last: bool,
    pub last_file: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            density: Density::Compact,
            tooltip_delay_ms: 600,
            restore_last: false,
            last_file: None,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("syslumen").join("config.json"))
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

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Density, Settings};

    #[test]
    fn round_trips_through_json() {
        let settings = Settings {
            density: Density::Comfortable,
            tooltip_delay_ms: 0,
            restore_last: true,
            last_file: Some("/tmp/trace.log".to_owned()),
        };
        let text = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.density, Density::Comfortable);
        assert_eq!(back.tooltip_delay_ms, 0);
        assert!(back.restore_last);
        assert_eq!(back.last_file.as_deref(), Some("/tmp/trace.log"));
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.density, Density::Compact);
        assert_eq!(settings.tooltip_delay_ms, 600);
        assert!(!settings.restore_last);
    }
}
