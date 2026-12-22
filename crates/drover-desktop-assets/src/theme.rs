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
    #[must_use]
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
    pub edge: RgbaColor,
    pub line: RgbaColor,
    pub scrim: RgbaColor,
    pub fg: RgbaColor,
    pub mute: RgbaColor,
    pub accent: RgbaColor,
    pub link: RgbaColor,
    pub ok: RgbaColor,
    pub warn: RgbaColor,
    pub bad: RgbaColor,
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
    bg: RgbaColor::rgb(0x191b1e),
    card: RgbaColor::rgb(0x22262b),
    edge: RgbaColor::rgb(0x474d55),
    line: RgbaColor::rgb(0x363a40),
    scrim: RgbaColor::rgba(0x000000, 0x99),
    fg: RgbaColor::rgb(0xf1f2f3),
    mute: RgbaColor::rgb(0xa6afb8),
    accent: RgbaColor::rgb(0xf1f2f3),
    link: RgbaColor::rgb(0x8bbcff),
    ok: RgbaColor::rgb(0x86d0a2),
    warn: RgbaColor::rgb(0xebbd7d),
    bad: RgbaColor::rgb(0xfb998e),
    purple: RgbaColor::rgb(0xbbaafa),
    cyan: RgbaColor::rgb(0x76c6c8),
};

const PAL_CLEAN_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xfdfdfe),
    card: RgbaColor::rgb(0xf2f4f7),
    edge: RgbaColor::rgb(0xcad3dd),
    line: RgbaColor::rgb(0xdce2e7),
    scrim: RgbaColor::rgba(0x000000, 0x4d),
    fg: RgbaColor::rgb(0x1c222b),
    mute: RgbaColor::rgb(0x55616d),
    accent: RgbaColor::rgb(0x1c222b),
    link: RgbaColor::rgb(0x205db1),
    ok: RgbaColor::rgb(0x186a41),
    warn: RgbaColor::rgb(0x8c5209),
    bad: RgbaColor::rgb(0xb4352f),
    purple: RgbaColor::rgb(0x694bae),
    cyan: RgbaColor::rgb(0x00696d),
};
