#![allow(
    clippy::unreadable_literal,
    reason = "6-digit RGB hex literals mirror CSS palette definitions in design/ui.json"
)]

use serde::{Deserialize, Serialize};

/// Packed RGBA color (`0xRRGGBB` + 8-bit alpha) independent of GPUI so `model` compiles cross-platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbaColor {
    pub rgb: u32,
    pub alpha: u8,
}

impl RgbaColor {
    pub(crate) const fn rgb(rgb: u32) -> Self {
        Self { rgb, alpha: 0xff }
    }

    /// Translucent RGBA color (`0xRRGGBB`, `alpha`).
    #[must_use]
    pub const fn rgba(rgb: u32, alpha: u8) -> Self {
        Self { rgb, alpha }
    }

    /// Returns a copy with overridden alpha (`0..=255`).
    #[must_use]
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self { rgb: self.rgb, alpha }
    }

    /// Extracts `(r, g, b)` 8-bit channels without `as` casts.
    #[must_use]
    pub const fn rgb_channels(self) -> (u8, u8, u8) {
        let [_, r, g, b] = self.rgb.to_be_bytes();
        (r, g, b)
    }

    /// Packs `0xRRGGBBAA` for `gpui::rgba` without `as` casts.
    #[must_use]
    pub const fn packed_rgba(self) -> u32 {
        let [_, r, g, b] = self.rgb.to_be_bytes();
        u32::from_be_bytes([r, g, b, self.alpha])
    }
}

/// Complete colour palette matching the CSS custom properties in `design/ui.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub bg: RgbaColor,
    pub card: RgbaColor,
    pub raised: RgbaColor,
    pub raised_end: RgbaColor,
    pub edge: RgbaColor,
    pub line: RgbaColor,
    pub scrim: RgbaColor,
    pub fg: RgbaColor,
    pub mute: RgbaColor,
    pub accent: RgbaColor,
    pub link: RgbaColor,
    pub ok: RgbaColor,
    pub need: RgbaColor,
    pub bad: RgbaColor,
    pub blue: RgbaColor,
    pub pink: RgbaColor,
    pub purple: RgbaColor,
    pub cyan: RgbaColor,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SchemeId {
    #[default]
    System,
    #[serde(
        alias = "farm",
        alias = "bush-dark",
        alias = "garden-dark",
        alias = "kitchen",
        alias = "github-dark",
        alias = "dracula",
        alias = "gruvbox",
        alias = "nord",
        alias = "solarized-dark"
    )]
    CleanDark,
    #[serde(
        alias = "farm-light",
        alias = "bush-light",
        alias = "garden-light",
        alias = "kitchen-light",
        alias = "paper"
    )]
    CleanLight,
}

impl SchemeId {
    pub const ALL: [Self; 3] = [Self::System, Self::CleanLight, Self::CleanDark];
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::CleanDark => "clean-dark",
            Self::CleanLight => "clean-light",
        }
    }
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::CleanDark => "Dark",
            Self::CleanLight => "Light",
        }
    }
    #[must_use]
    pub const fn palette(self) -> Palette {
        match self {
            Self::System | Self::CleanDark => PAL_CLEAN_DARK,
            Self::CleanLight => PAL_CLEAN_LIGHT,
        }
    }
}
const PAL_CLEAN_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x161616),
    card: RgbaColor::rgb(0x212121),
    raised: RgbaColor::rgb(0x262626),
    raised_end: RgbaColor::rgb(0x1f1f1f),
    edge: RgbaColor::rgb(0x4a4a4a),
    line: RgbaColor::rgb(0x2e2e2e),
    scrim: RgbaColor::rgba(0x000000, 0x99),
    fg: RgbaColor::rgb(0xf4f4f4),
    mute: RgbaColor::rgb(0xa6a6a6),
    accent: RgbaColor::rgb(0xf4f4f4),
    link: RgbaColor::rgb(0xc2cad3),
    ok: RgbaColor::rgb(0x8fd09b),
    need: RgbaColor::rgb(0xf0b45c),
    bad: RgbaColor::rgb(0xfb998e),
    blue: RgbaColor::rgb(0x8ab8f2),
    pink: RgbaColor::rgb(0xee9bc8),
    purple: RgbaColor::rgb(0xb9a6f7),
    cyan: RgbaColor::rgb(0x6dd0c6),
};

const PAL_CLEAN_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xf6f5f4),
    card: RgbaColor::rgb(0xebeae9),
    raised: RgbaColor::rgb(0xffffff),
    raised_end: RgbaColor::rgb(0xfbfbfb),
    edge: RgbaColor::rgb(0xd2d2d2),
    line: RgbaColor::rgb(0xe6e6e6),
    scrim: RgbaColor::rgba(0x000000, 0x4d),
    fg: RgbaColor::rgb(0x1c1c1c),
    mute: RgbaColor::rgb(0x5c5c5c),
    accent: RgbaColor::rgb(0x1c1c1c),
    link: RgbaColor::rgb(0x44525f),
    ok: RgbaColor::rgb(0x2b7040),
    need: RgbaColor::rgb(0x94580d),
    bad: RgbaColor::rgb(0xb4352f),
    blue: RgbaColor::rgb(0x1f5fb0),
    pink: RgbaColor::rgb(0xa8357c),
    purple: RgbaColor::rgb(0x6846b8),
    cyan: RgbaColor::rgb(0x0b6b6b),
};
