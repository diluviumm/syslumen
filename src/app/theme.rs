//! Color palettes and the active theme.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::settings::Theme;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    // main surfaces
    pub bg: u32,
    pub row_alt: u32,
    pub panel: u32,
    pub surface: u32,
    pub canvas: u32,
    pub border: u32,
    pub border_strong: u32,
    // text
    pub text: u32,
    pub text_strong: u32,
    pub muted: u32,
    pub muted_dim: u32,
    // accent
    pub accent: u32,
    pub accent_soft: u32,
    pub accent_bg: u32,
    pub accent_hover: u32,
    pub button: u32,
    // states
    pub hover: u32,
    pub selected: u32,
    pub error_text: u32,
    pub error_bg: u32,
    pub error_border: u32,
    pub warning: u32,
    pub warning_bg: u32,
    pub warning_border: u32,
    // syscall categories
    pub cat_file: u32,
    pub cat_net: u32,
    pub cat_mem: u32,
    pub cat_lock: u32,
}

pub(super) static DARK: Palette = Palette {
    bg: 0x0e1116,
    row_alt: 0x10151b,
    panel: 0x11161d,
    surface: 0x151c24,
    canvas: 0x0b0f14,
    border: 0x1f2731,
    border_strong: 0x2a3440,
    text: 0xd7dde6,
    text_strong: 0xe6edf3,
    muted: 0x8b98a9,
    muted_dim: 0x6b7686,
    accent: 0x36c692,
    accent_soft: 0x8ff0c3,
    accent_bg: 0x14301f,
    accent_hover: 0x1a4029,
    button: 0x36c692,
    hover: 0x1b2430,
    selected: 0x1b2a3a,
    error_text: 0xff9b9b,
    error_bg: 0x2a1518,
    error_border: 0x4a2026,
    warning: 0xffb454,
    warning_bg: 0x2a2515,
    warning_border: 0x4a4020,
    cat_file: 0x4aa8ff,
    cat_net: 0x5ad1d1,
    cat_mem: 0xb18cff,
    cat_lock: 0xff7b72,
};

pub(super) static LIGHT: Palette = Palette {
    bg: 0xf6f7f9,
    row_alt: 0xeff2f5,
    panel: 0xffffff,
    surface: 0xf0f3f6,
    canvas: 0xfbfcfd,
    border: 0xd3d8de,
    border_strong: 0xb9c2cc,
    text: 0x1b2229,
    text_strong: 0x11161d,
    muted: 0x5c6672,
    muted_dim: 0x6e7885,
    accent: 0x0f6b48,
    accent_soft: 0x0b5c3c,
    accent_bg: 0xd9f2e6,
    accent_hover: 0xc4ead9,
    button: 0x0f6b48,
    hover: 0xe9edf2,
    selected: 0xdbe7f6,
    error_text: 0xa52318,
    error_bg: 0xfbe3e1,
    error_border: 0xe7b3ad,
    warning: 0x8a5a00,
    warning_bg: 0xfdf1d7,
    warning_border: 0xe8cf9a,
    cat_file: 0x1660a8,
    cat_net: 0x0b6f6f,
    cat_mem: 0x6b3fc4,
    cat_lock: 0xb42318,
};

pub(super) static HIGH_CONTRAST: Palette = Palette {
    bg: 0x000000,
    row_alt: 0x0a0a0a,
    panel: 0x000000,
    surface: 0x111111,
    canvas: 0x000000,
    border: 0xffffff,
    border_strong: 0xffffff,
    text: 0xffffff,
    text_strong: 0xffffff,
    muted: 0xd6d6d6,
    muted_dim: 0xb0b0b0,
    accent: 0x00ff9c,
    accent_soft: 0x9dffd0,
    accent_bg: 0x00331f,
    accent_hover: 0x005533,
    button: 0xffffff,
    hover: 0x222222,
    selected: 0x333300,
    error_text: 0xff8080,
    error_bg: 0x330000,
    error_border: 0xff0000,
    warning: 0xffcc00,
    warning_bg: 0x332a00,
    warning_border: 0xffaa00,
    cat_file: 0x66ccff,
    cat_net: 0x66ffff,
    cat_mem: 0xcc99ff,
    cat_lock: 0xff9999,
};

/// Okabe-Ito hues: distinguishable with any common colour vision deficiency.
/// The surfaces match the dark theme; only the signalling colours change.
pub(super) static COLOR_BLIND: Palette = Palette {
    bg: 0x0e1116,
    row_alt: 0x10151b,
    panel: 0x11161d,
    surface: 0x151c24,
    canvas: 0x0b0f14,
    border: 0x1f2731,
    border_strong: 0x2a3440,
    text: 0xd7dde6,
    text_strong: 0xe6edf3,
    muted: 0x8b98a9,
    muted_dim: 0x6b7686,
    accent: 0x56b4e9,
    accent_soft: 0xa8d8f2,
    accent_bg: 0x12303c,
    accent_hover: 0x1a4050,
    button: 0x56b4e9,
    hover: 0x1b2430,
    selected: 0x1b2a3a,
    error_text: 0xe69f00,
    error_bg: 0x2a2010,
    error_border: 0x4a3a18,
    warning: 0xf0e442,
    warning_bg: 0x2a2810,
    warning_border: 0x4a4620,
    cat_file: 0x4da6ff,
    cat_net: 0x009e73,
    cat_mem: 0xcc79a7,
    cat_lock: 0xd55e00,
};

static ACTIVE: AtomicU8 = AtomicU8::new(0);

macro_rules! palette_roles {
    ($($field:ident),* $(,)?) => {
        /// Every color role, in display order.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(super) const PALETTE_ROLES: &[&str] = &[$(stringify!($field)),*];

        impl Palette {
            pub(super) fn get(&self, role: &str) -> Option<u32> {
                match role {
                    $(stringify!($field) => Some(self.$field),)*
                    _ => None,
                }
            }

            pub(super) fn set(&mut self, role: &str, color: u32) -> bool {
                match role {
                    $(stringify!($field) => {
                        self.$field = color;
                        true
                    })*
                    _ => false,
                }
            }
        }
    };
}

palette_roles!(
    bg,
    row_alt,
    panel,
    surface,
    canvas,
    border,
    border_strong,
    text,
    text_strong,
    muted,
    muted_dim,
    accent,
    accent_soft,
    accent_bg,
    accent_hover,
    button,
    hover,
    selected,
    error_text,
    error_bg,
    error_border,
    warning,
    warning_bg,
    warning_border,
    cat_file,
    cat_net,
    cat_mem,
    cat_lock,
);

/// The roles offered by the Settings editor.
pub(super) const EDITABLE_ROLES: &[&str] = &["accent", "button", "error_text", "warning"];

/// User color overrides, applied on top of the active theme.
static OVERRIDES: RwLock<Vec<(String, u32)>> = RwLock::new(Vec::new());
/// Fast path: most sessions never override a color.
static HAS_OVERRIDES: AtomicBool = AtomicBool::new(false);

pub(super) fn set_overrides(overrides: Vec<(String, u32)>) {
    if let Ok(mut slot) = OVERRIDES.write() {
        HAS_OVERRIDES.store(!overrides.is_empty(), Ordering::Relaxed);
        *slot = overrides;
    }
}

pub(super) fn palette() -> Palette {
    let base = match ACTIVE.load(Ordering::Relaxed) {
        1 => &LIGHT,
        2 => &HIGH_CONTRAST,
        3 => &COLOR_BLIND,
        _ => &DARK,
    };
    if !HAS_OVERRIDES.load(Ordering::Relaxed) {
        return *base;
    }
    let mut palette = *base;
    if let Ok(overrides) = OVERRIDES.read() {
        for (role, color) in overrides.iter() {
            palette.set(role, *color);
        }
    }
    palette
}

pub(super) fn set_theme(theme: Theme) {
    ACTIVE.store(
        match theme {
            Theme::Dark => 0,
            Theme::Light => 1,
            Theme::HighContrast => 2,
            Theme::ColorBlind => 3,
        },
        Ordering::Relaxed,
    );
}

/// Reads the desktop's color scheme (GNOME style) and maps it to a theme.
pub(super) fn system_preference() -> Option<Theme> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_system_scheme(&String::from_utf8_lossy(&output.stdout))
}

/// `'prefer-dark'` -> Dark, `'prefer-light'` -> Light, anything else -> None.
fn parse_system_scheme(output: &str) -> Option<Theme> {
    if output.contains("prefer-dark") {
        Some(Theme::Dark)
    } else if output.contains("prefer-light") {
        Some(Theme::Light)
    } else {
        None
    }
}

/// A translucent version of a color, for tinted chip backgrounds.
pub(super) fn tint(color: u32) -> u32 {
    (color << 8) | 0x24
}

/// Reads the stored "#rrggbb" overrides into (role, color) pairs.
pub(super) fn parse_palette_overrides(
    overrides: &std::collections::HashMap<String, String>,
) -> Vec<(String, u32)> {
    overrides
        .iter()
        .filter_map(|(role, hex)| {
            u32::from_str_radix(hex.trim_start_matches('#'), 16)
                .ok()
                .map(|color| (role.clone(), color))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_scheme_maps_to_a_theme() {
        assert_eq!(parse_system_scheme("'prefer-dark'\n"), Some(Theme::Dark));
        assert_eq!(parse_system_scheme("'prefer-light'\n"), Some(Theme::Light));
        assert_eq!(parse_system_scheme("'default'\n"), None);
        assert_eq!(parse_system_scheme(""), None);
    }

    fn luminance(color: u32) -> f32 {
        let channel = |c: u32| {
            let c = c as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel((color >> 16) & 0xff)
            + 0.7152 * channel((color >> 8) & 0xff)
            + 0.0722 * channel(color & 0xff)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (l1, l2) = (luminance(a), luminance(b));
        let (high, low) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (high + 0.05) / (low + 0.05)
    }

    #[test]
    fn themes_meet_wcag_aa_for_text() {
        for (name, palette) in [
            ("dark", DARK),
            ("light", LIGHT),
            ("high contrast", HIGH_CONTRAST),
            ("color blind", COLOR_BLIND),
        ] {
            for (label, color) in [
                ("text", palette.text),
                ("muted", palette.muted),
                ("error", palette.error_text),
            ] {
                let ratio = contrast(color, palette.bg);
                assert!(ratio >= 4.5, "{name}: {label} on bg is {ratio:.2}:1");
            }
        }
    }
}
