//! All 16 Web UI colour schemes (`dist/schemes/*.json`) and 5 theme packs (`farm`, `bush`, `garden`, `kitchen`, `terminal`).
#![allow(
    clippy::unreadable_literal,
    reason = "6-digit RGB hex literals mirror CSS palette definitions in dist/schemes/*.json"
)]

use serde::{Deserialize, Serialize};

/// Packed RGBA color (`0xRRGGBB` + 8-bit alpha) independent of GPUI so `model` compiles cross-platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RgbaColor {
    pub rgb: u32,
    pub alpha: u8,
}

impl RgbaColor {
    /// Opaque RGB color (`0xRRGGBB`).
    #[must_use]
    pub(crate) const fn rgb(rgb: u32) -> Self {
        Self { rgb, alpha: 0xff }
    }

    /// Translucent RGBA color (`0xRRGGBB`, `alpha`).
    #[must_use]
    pub(crate) const fn rgba(rgb: u32, alpha: u8) -> Self {
        Self { rgb, alpha }
    }

    /// Returns a copy with overridden alpha (`0..=255`).
    #[must_use]
    pub(crate) const fn with_alpha(self, alpha: u8) -> Self {
        Self { rgb: self.rgb, alpha }
    }

    /// Extracts `(r, g, b)` 8-bit channels without `as` casts.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn rgb_channels(self) -> (u8, u8, u8) {
        let [_, r, g, b] = self.rgb.to_be_bytes();
        (r, g, b)
    }

    /// Packs `0xRRGGBBAA` for `gpui::rgba` without `as` casts.
    #[must_use]
    pub(crate) const fn packed_rgba(self) -> u32 {
        let [_, r, g, b] = self.rgb.to_be_bytes();
        u32::from_be_bytes([r, g, b, self.alpha])
    }
}

/// Complete colour palette matching the CSS custom properties in `dist/schemes/*.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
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

/// All 16 colour schemes matching `SCHEMES` in `web/src/app.js`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SchemeId {
    #[default]
    CleanDark,
    CleanLight,
    Farm,
    FarmLight,
    BushDark,
    BushLight,
    GardenDark,
    GardenLight,
    Kitchen,
    KitchenLight,
    GithubDark,
    Dracula,
    Gruvbox,
    Nord,
    SolarizedDark,
    Paper,
}

impl SchemeId {
    /// Complete ordered list matching the Web UI Settings picker.
    pub(crate) const ALL: [Self; 16] = [
        Self::CleanDark,
        Self::CleanLight,
        Self::Farm,
        Self::FarmLight,
        Self::BushDark,
        Self::BushLight,
        Self::GardenDark,
        Self::GardenLight,
        Self::Kitchen,
        Self::KitchenLight,
        Self::GithubDark,
        Self::Dracula,
        Self::Gruvbox,
        Self::Nord,
        Self::SolarizedDark,
        Self::Paper,
    ];

    /// Canonical kebab-case identifier matching `web/src/app.js`.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::CleanDark => "clean-dark",
            Self::CleanLight => "clean-light",
            Self::Farm => "farm",
            Self::FarmLight => "farm-light",
            Self::BushDark => "bush-dark",
            Self::BushLight => "bush-light",
            Self::GardenDark => "garden-dark",
            Self::GardenLight => "garden-light",
            Self::Kitchen => "kitchen",
            Self::KitchenLight => "kitchen-light",
            Self::GithubDark => "github-dark",
            Self::Dracula => "dracula",
            Self::Gruvbox => "gruvbox",
            Self::Nord => "nord",
            Self::SolarizedDark => "solarized-dark",
            Self::Paper => "paper",
        }
    }

    /// Display label matching `SCHEMES` in `web/src/app.js`.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::CleanDark => "Clean dark (default)",
            Self::CleanLight => "Clean light",
            Self::Farm => "Farm dark",
            Self::FarmLight => "Farm light",
            Self::BushDark => "Bush dark",
            Self::BushLight => "Bush light",
            Self::GardenDark => "Garden dark",
            Self::GardenLight => "Garden light",
            Self::Kitchen => "Kitchen dark",
            Self::KitchenLight => "Kitchen light",
            Self::GithubDark => "GitHub dark",
            Self::Dracula => "Dracula",
            Self::Gruvbox => "Gruvbox",
            Self::Nord => "Nord",
            Self::SolarizedDark => "Solarized dark",
            Self::Paper => "Paper",
        }
    }

    /// Resolves this scheme's exact [`Palette`] tokens.
    #[must_use]
    pub(crate) const fn palette(self) -> Palette {
        match self {
            Self::CleanDark => PAL_CLEAN_DARK,
            Self::CleanLight => PAL_CLEAN_LIGHT,
            Self::Farm => PAL_FARM_DARK,
            Self::FarmLight => PAL_FARM_LIGHT,
            Self::BushDark => PAL_BUSH_DARK,
            Self::BushLight => PAL_BUSH_LIGHT,
            Self::GardenDark => PAL_GARDEN_DARK,
            Self::GardenLight => PAL_GARDEN_LIGHT,
            Self::Kitchen => PAL_KITCHEN_DARK,
            Self::KitchenLight => PAL_KITCHEN_LIGHT,
            Self::GithubDark => PAL_GITHUB_DARK,
            Self::Dracula => PAL_DRACULA,
            Self::Gruvbox => PAL_GRUVBOX,
            Self::Nord => PAL_NORD,
            Self::SolarizedDark => PAL_SOLARIZED_DARK,
            Self::Paper => PAL_PAPER,
        }
    }
}

/// All 5 theme / sprite packs matching `PACKS` in `web/src/app.js`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PackId {
    #[default]
    Farm,
    Bush,
    Garden,
    Kitchen,
    Terminal,
}

impl PackId {
    /// Complete ordered list matching `PACKS`.
    pub(crate) const ALL: [Self; 5] = [Self::Farm, Self::Bush, Self::Garden, Self::Kitchen, Self::Terminal];

    /// Canonical pack name.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Farm => "farm",
            Self::Bush => "bush",
            Self::Garden => "garden",
            Self::Kitchen => "kitchen",
            Self::Terminal => "terminal",
        }
    }

    /// Whether this pack has an outdoor sky supporting day/night lighting.
    #[must_use]
    pub(crate) const fn has_outdoor_sky(self) -> bool {
        matches!(self, Self::Farm | Self::Bush)
    }

    /// Whether this pack renders a themed Scene mode.
    #[must_use]
    pub(crate) const fn has_scene(self) -> bool {
        !matches!(self, Self::Terminal)
    }

    /// Pack-localized title for the Queue tab header.
    #[must_use]
    pub(crate) const fn queue_title(self) -> &'static str {
        match self {
            Self::Farm => "the paddock",
            Self::Bush => "the outback",
            Self::Garden => "the counter",
            Self::Kitchen => "tickets",
            Self::Terminal => "queue",
        }
    }

    /// Pack-localized title for the Lanes tab header.
    #[must_use]
    pub(crate) const fn lanes_title(self) -> &'static str {
        match self {
            Self::Farm => "the herd",
            Self::Bush => "the mob",
            Self::Garden => "the shelves",
            Self::Kitchen => "the line",
            Self::Terminal => "lanes",
        }
    }

    /// Pack-localized word for a lane's state (`working`, `idle`, `needs`, `done`).
    #[must_use]
    pub(crate) fn state_word(self, state: &str) -> &'static str {
        match (self, state) {
            (Self::Farm, "working") => "on the trail",
            (Self::Farm, "idle") => "grazing",
            (Self::Farm, "needs") => "at the gate",
            (Self::Farm, "done") => "in the stable",
            (Self::Bush, "working") => "on the move",
            (Self::Bush, "idle") => "having a kip",
            (Self::Bush, "needs") => "screech",
            (Self::Bush, "done") => "home and hosed",
            (Self::Garden, "working") => "being tended",
            (Self::Garden, "idle") => "resting",
            (Self::Garden, "needs") => "thirsty",
            (Self::Garden, "done") => "ready for sale",
            (Self::Kitchen, "working") => "on the line",
            (Self::Kitchen, "idle") => "standing by",
            (Self::Kitchen, "needs") => "the bell",
            (Self::Kitchen, "done") => "at the pass",
            (_, "working") => "working",
            (_, "idle") => "idle",
            (_, "needs") => "needs attention",
            (_, "done") => "done",
            _ => "active",
        }
    }

    /// Compact inline row glyph matching `ascii_rows` in `dist/packs/*/theme.json`.
    #[must_use]
    pub(crate) fn row_glyph(self, kind: &str) -> &'static str {
        match (self, kind) {
            (Self::Farm, "impl") => "~h=",
            (Self::Farm, "rev") => "+h~",
            (Self::Farm, "needs") => "!h!",
            (Self::Farm, "idle") => "~h.",
            (Self::Farm, _) => "[h]",
            (Self::Bush, "impl") => "~R^",
            (Self::Bush, "rev") => "=K|",
            (Self::Bush, "needs") => "[W]",
            (Self::Bush, "idle") => "zK.",
            (Self::Bush, _) => "ha!",
            (Self::Garden, "impl") => "~.Y",
            (Self::Garden, "rev") => "oY.",
            (Self::Garden, "needs") => ",v,",
            (Self::Garden, "idle") => "c.Y",
            (Self::Garden, _) => "*Y*",
            (Self::Kitchen, "impl") => "c~@",
            (Self::Kitchen, "rev") => "c-o",
            (Self::Kitchen, "needs") => "c!^",
            (Self::Kitchen, "idle") => "c..",
            (Self::Kitchen, _) => "c>=",
            (Self::Terminal, "impl") => ">",
            (Self::Terminal, "rev") => "?",
            (Self::Terminal, "needs") => "!",
            (Self::Terminal, "idle") => "·",
            (Self::Terminal, _) => "#",
        }
    }

    /// Multi-line ASCII scene pose matching `ascii` in `dist/packs/*/theme.json`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn scene_ascii(self, pose: &str) -> &'static str {
        match (self, pose) {
            (Self::Farm, "impl") => "     _/>\n\\=~(___)\n \\ /  \\",
            (Self::Farm, "rev") => "#   _/>\n#~(___)\n# |  |o/",
            (Self::Farm, "blocked") => "   />! H\n ~(_/  H\n  / \\  H",
            (Self::Farm, "done") => "   _/|##\n~(__)|##\n /\\  |##",
            (Self::Farm, _) => "\n~(____)\n | | \\>,",
            (Self::Bush, "impl") => "   //_\n~__( o>\n //  \\\\",
            (Self::Bush, "rev") => "=====||\n (oYo)||\n      ||",
            (Self::Bush, "blocked") => "  _..._\n / () \\\n/_/''\\_\\",
            (Self::Bush, "done") => "ha! ha!\n  (o<=\n  |##|",
            (Self::Bush, _) => " \\ z /\n (-Y-)\n   \\|/",
            (Self::Garden, "impl") => " o~. \\|/\n |=|  |\n     \\_/",
            (Self::Garden, "rev") => " (o) \\|/\n   \\  |\n     \\_/",
            (Self::Garden, "blocked") => " !  ,  ,\n    \\|/\n    \\_/",
            (Self::Garden, "done") => " *  \\Y/*\n    \\|/\n    \\_/",
            (Self::Garden, _) => " c[] \\|/\n      |\n     \\_/",
            (Self::Kitchen, "impl") => "♨\ncook",
            (Self::Kitchen, "rev") => "♨\ntaste",
            (Self::Kitchen, "blocked") => "!\nbell",
            (Self::Kitchen, "done") => "✓\nserve",
            (Self::Kitchen, _) => "·\nwait",
            (Self::Terminal, "impl") => "[RUN]",
            (Self::Terminal, "rev") => "[REV]",
            (Self::Terminal, "blocked") => "[ATTN]",
            (Self::Terminal, "done") => "[DONE]",
            (Self::Terminal, _) => "[IDLE]",
        }
    }

    /// Scene backdrop sky and ground colors (`(sky, ground)`) for day or night.
    #[must_use]
    pub(crate) const fn scene_backdrop(self, night: bool) -> (RgbaColor, RgbaColor) {
        match (self, night) {
            (Self::Farm, false) => (RgbaColor::rgb(0x28475c), RgbaColor::rgb(0x1e3522)),
            (Self::Farm, true) => (RgbaColor::rgb(0x0f1a2a), RgbaColor::rgb(0x112016)),
            (Self::Bush, false) => (RgbaColor::rgb(0x4b3b2c), RgbaColor::rgb(0x3a2618)),
            (Self::Bush, true) => (RgbaColor::rgb(0x14152b), RgbaColor::rgb(0x231b18)),
            (Self::Garden, _) => (RgbaColor::rgb(0x252a1e), RgbaColor::rgb(0x3b2a1c)),
            (Self::Kitchen, _) => (RgbaColor::rgb(0x2b2520), RgbaColor::rgb(0x1e1a17)),
            (Self::Terminal, _) => (RgbaColor::rgb(0x161616), RgbaColor::rgb(0x1f1f1f)),
        }
    }
}

const PAL_CLEAN_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x161616),
    card: RgbaColor::rgb(0x1f1f1f),
    edge: RgbaColor::rgb(0x3a3a3a),
    line: RgbaColor::rgb(0x2a2a2a),
    scrim: RgbaColor::rgba(0x000000, 0x99),
    fg: RgbaColor::rgb(0xececec),
    mute: RgbaColor::rgb(0xa3a3a3),
    accent: RgbaColor::rgb(0xececec),
    link: RgbaColor::rgb(0x8ab4f8),
    ok: RgbaColor::rgb(0x769672),
    warn: RgbaColor::rgb(0xc5a370),
    bad: RgbaColor::rgb(0xbb776e),
    purple: RgbaColor::rgb(0xa295bb),
    cyan: RgbaColor::rgb(0x6da1a5),
};

const PAL_CLEAN_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xfafafa),
    card: RgbaColor::rgb(0xf2f2f2),
    edge: RgbaColor::rgb(0xd1d1d1),
    line: RgbaColor::rgb(0xe4e4e4),
    scrim: RgbaColor::rgba(0x000000, 0x4d),
    fg: RgbaColor::rgb(0x1c1c1c),
    mute: RgbaColor::rgb(0x5e5e5e),
    accent: RgbaColor::rgb(0x1c1c1c),
    link: RgbaColor::rgb(0x1d4ed8),
    ok: RgbaColor::rgb(0x547850),
    warn: RgbaColor::rgb(0x927236),
    bad: RgbaColor::rgb(0xa75953),
    purple: RgbaColor::rgb(0x74678e),
    cyan: RgbaColor::rgb(0x3c797d),
};

const PAL_FARM_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x0f1a13),
    card: RgbaColor::rgb(0x1d1a12),
    edge: RgbaColor::rgb(0x3b3a27),
    line: RgbaColor::rgb(0x26301f),
    scrim: RgbaColor::rgba(0x050b08, 0xaa),
    fg: RgbaColor::rgb(0xece4cc),
    mute: RgbaColor::rgb(0xa3a68a),
    accent: RgbaColor::rgb(0xecdba6),
    link: RgbaColor::rgb(0x7cc4f0),
    ok: RgbaColor::rgb(0x7fd06a),
    warn: RgbaColor::rgb(0xf29b4b),
    bad: RgbaColor::rgb(0xff7d6e),
    purple: RgbaColor::rgb(0xc7a4ff),
    cyan: RgbaColor::rgb(0x5fd0c4),
};

const PAL_FARM_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xf5efda),
    card: RgbaColor::rgb(0xebe2c4),
    edge: RgbaColor::rgb(0xcbbd90),
    line: RgbaColor::rgb(0xe0d6b4),
    scrim: RgbaColor::rgba(0x2b2418, 0x66),
    fg: RgbaColor::rgb(0x29251a),
    mute: RgbaColor::rgb(0x5c573f),
    accent: RgbaColor::rgb(0x6b3410),
    link: RgbaColor::rgb(0x1f639b),
    ok: RgbaColor::rgb(0x2a6d1c),
    warn: RgbaColor::rgb(0x7a5f00),
    bad: RgbaColor::rgb(0xb81d3c),
    purple: RgbaColor::rgb(0x7a4aa8),
    cyan: RgbaColor::rgb(0x1c6e70),
};

const PAL_BUSH_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x14152b),
    card: RgbaColor::rgb(0x1f2040),
    edge: RgbaColor::rgb(0x3b3b66),
    line: RgbaColor::rgb(0x272848),
    scrim: RgbaColor::rgba(0x050612, 0x99),
    fg: RgbaColor::rgb(0xf0e6d2),
    mute: RgbaColor::rgb(0xaaa3bd),
    accent: RgbaColor::rgb(0xe89a4c),
    link: RgbaColor::rgb(0xa9c4f0),
    ok: RgbaColor::rgb(0x86c96e),
    warn: RgbaColor::rgb(0xf3dc6a),
    bad: RgbaColor::rgb(0xff6f8e),
    purple: RgbaColor::rgb(0xc6a3ec),
    cyan: RgbaColor::rgb(0x6fcac0),
};

const PAL_BUSH_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xf5ecd8),
    card: RgbaColor::rgb(0xebdfc4),
    edge: RgbaColor::rgb(0xcdbb94),
    line: RgbaColor::rgb(0xe0d2b4),
    scrim: RgbaColor::rgba(0x2b1d12, 0x66),
    fg: RgbaColor::rgb(0x2b2118),
    mute: RgbaColor::rgb(0x5d4e3b),
    accent: RgbaColor::rgb(0x983815),
    link: RgbaColor::rgb(0x3a5a8c),
    ok: RgbaColor::rgb(0x386826),
    warn: RgbaColor::rgb(0x765700),
    bad: RgbaColor::rgb(0xa3134d),
    purple: RgbaColor::rgb(0x74488f),
    cyan: RgbaColor::rgb(0x256a63),
};

const PAL_GARDEN_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x181c15),
    card: RgbaColor::rgb(0x24231b),
    edge: RgbaColor::rgb(0x463f2c),
    line: RgbaColor::rgb(0x2b2e23),
    scrim: RgbaColor::rgba(0x080a06, 0xaa),
    fg: RgbaColor::rgb(0xece4cf),
    mute: RgbaColor::rgb(0xa7a28a),
    accent: RgbaColor::rgb(0xeda055),
    link: RgbaColor::rgb(0x93c9c0),
    ok: RgbaColor::rgb(0x74c760),
    warn: RgbaColor::rgb(0xf5df63),
    bad: RgbaColor::rgb(0xff6f7a),
    purple: RgbaColor::rgb(0xc9a2e8),
    cyan: RgbaColor::rgb(0x66c8bd),
};

const PAL_GARDEN_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xf7f2e6),
    card: RgbaColor::rgb(0xeee6d3),
    edge: RgbaColor::rgb(0xd3c6a6),
    line: RgbaColor::rgb(0xe3d9c2),
    scrim: RgbaColor::rgba(0x2a261c, 0x66),
    fg: RgbaColor::rgb(0x2a2b22),
    mute: RgbaColor::rgb(0x5b5a49),
    accent: RgbaColor::rgb(0x9a3f1a),
    link: RgbaColor::rgb(0x1f6470),
    ok: RgbaColor::rgb(0x33721c),
    warn: RgbaColor::rgb(0x7a5f00),
    bad: RgbaColor::rgb(0xa8164f),
    purple: RgbaColor::rgb(0x7b4a9e),
    cyan: RgbaColor::rgb(0x1d6a6d),
};

const PAL_KITCHEN_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x1a1816),
    card: RgbaColor::rgb(0x24201c),
    edge: RgbaColor::rgb(0x4a3f2e),
    line: RgbaColor::rgb(0x2e2a26),
    scrim: RgbaColor::rgba(0x0a0908, 0xaa),
    fg: RgbaColor::rgb(0xefe3cb),
    mute: RgbaColor::rgb(0xa89a87),
    accent: RgbaColor::rgb(0xe89a62),
    link: RgbaColor::rgb(0xc4a88f),
    ok: RgbaColor::rgb(0x6cc96e),
    warn: RgbaColor::rgb(0xf4d24e),
    bad: RgbaColor::rgb(0xff5c84),
    purple: RgbaColor::rgb(0xd39ad0),
    cyan: RgbaColor::rgb(0x62c9c0),
};

const PAL_KITCHEN_LIGHT: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xf8f5f0),
    card: RgbaColor::rgb(0xeee8df),
    edge: RgbaColor::rgb(0xd2c4ae),
    line: RgbaColor::rgb(0xe6ddd0),
    scrim: RgbaColor::rgba(0x2a2420, 0x66),
    fg: RgbaColor::rgb(0x2a2420),
    mute: RgbaColor::rgb(0x5e554b),
    accent: RgbaColor::rgb(0x94431a),
    link: RgbaColor::rgb(0x3f5878),
    ok: RgbaColor::rgb(0x2a7030),
    warn: RgbaColor::rgb(0x7d6400),
    bad: RgbaColor::rgb(0xb8174f),
    purple: RgbaColor::rgb(0x8a4a88),
    cyan: RgbaColor::rgb(0x1b6e68),
};

const PAL_GITHUB_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x0d1117),
    card: RgbaColor::rgb(0x161b22),
    edge: RgbaColor::rgb(0x30363d),
    line: RgbaColor::rgb(0x21262d),
    scrim: RgbaColor::rgba(0x000000, 0xaa),
    fg: RgbaColor::rgb(0xc9d1d9),
    mute: RgbaColor::rgb(0x8b949e),
    accent: RgbaColor::rgb(0x58a6ff),
    link: RgbaColor::rgb(0x58a6ff),
    ok: RgbaColor::rgb(0x3fb950),
    warn: RgbaColor::rgb(0xd29922),
    bad: RgbaColor::rgb(0xf85149),
    purple: RgbaColor::rgb(0xbc8cff),
    cyan: RgbaColor::rgb(0x39c5cf),
};

const PAL_DRACULA: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x282a36),
    card: RgbaColor::rgb(0x303341),
    edge: RgbaColor::rgb(0x44475a),
    line: RgbaColor::rgb(0x343746),
    scrim: RgbaColor::rgba(0x14151b, 0xaa),
    fg: RgbaColor::rgb(0xf8f8f2),
    mute: RgbaColor::rgb(0xa9b1d6),
    accent: RgbaColor::rgb(0xbd93f9),
    link: RgbaColor::rgb(0x8be9fd),
    ok: RgbaColor::rgb(0x50fa7b),
    warn: RgbaColor::rgb(0xffb86c),
    bad: RgbaColor::rgb(0xff5555),
    purple: RgbaColor::rgb(0xff79c6),
    cyan: RgbaColor::rgb(0x8be9fd),
};

const PAL_GRUVBOX: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x282828),
    card: RgbaColor::rgb(0x32302f),
    edge: RgbaColor::rgb(0x504945),
    line: RgbaColor::rgb(0x3c3836),
    scrim: RgbaColor::rgba(0x000000, 0xaa),
    fg: RgbaColor::rgb(0xebdbb2),
    mute: RgbaColor::rgb(0xad9e88),
    accent: RgbaColor::rgb(0x83a598),
    link: RgbaColor::rgb(0x83a598),
    ok: RgbaColor::rgb(0x8fbf5a),
    warn: RgbaColor::rgb(0xfabd2f),
    bad: RgbaColor::rgb(0xfb4934),
    purple: RgbaColor::rgb(0xd3869b),
    cyan: RgbaColor::rgb(0x8ec07c),
};

const PAL_NORD: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x2e3440),
    card: RgbaColor::rgb(0x3b4252),
    edge: RgbaColor::rgb(0x4c566a),
    line: RgbaColor::rgb(0x3b4252),
    scrim: RgbaColor::rgba(0x1b1f27, 0xaa),
    fg: RgbaColor::rgb(0xe5e9f0),
    mute: RgbaColor::rgb(0xa7b1c2),
    accent: RgbaColor::rgb(0x88c0d0),
    link: RgbaColor::rgb(0x8fb4d8),
    ok: RgbaColor::rgb(0x9ccc8c),
    warn: RgbaColor::rgb(0xebcb8b),
    bad: RgbaColor::rgb(0xff6b76),
    purple: RgbaColor::rgb(0xc8a6c8),
    cyan: RgbaColor::rgb(0x8fbcbb),
};

const PAL_SOLARIZED_DARK: Palette = Palette {
    dark: true,
    bg: RgbaColor::rgb(0x002b36),
    card: RgbaColor::rgb(0x073642),
    edge: RgbaColor::rgb(0x2a4d57),
    line: RgbaColor::rgb(0x0a3a46),
    scrim: RgbaColor::rgba(0x001014, 0xaa),
    fg: RgbaColor::rgb(0x93a1a1),
    mute: RgbaColor::rgb(0x8e9d9f),
    accent: RgbaColor::rgb(0x4fa1db),
    link: RgbaColor::rgb(0x4fa1db),
    ok: RgbaColor::rgb(0x74b041),
    warn: RgbaColor::rgb(0xc99a1a),
    bad: RgbaColor::rgb(0xdf4341),
    purple: RgbaColor::rgb(0x9195d3),
    cyan: RgbaColor::rgb(0x3eaaa2),
};

const PAL_PAPER: Palette = Palette {
    dark: false,
    bg: RgbaColor::rgb(0xfbf8f1),
    card: RgbaColor::rgb(0xf3eee2),
    edge: RgbaColor::rgb(0xd8d0bf),
    line: RgbaColor::rgb(0xe7e0d0),
    scrim: RgbaColor::rgba(0x2b2418, 0x66),
    fg: RgbaColor::rgb(0x24292f),
    mute: RgbaColor::rgb(0x5b616a),
    accent: RgbaColor::rgb(0x0b5cad),
    link: RgbaColor::rgb(0x0b5cad),
    ok: RgbaColor::rgb(0x197b35),
    warn: RgbaColor::rgb(0x8a5a00),
    bad: RgbaColor::rgb(0xc4202b),
    purple: RgbaColor::rgb(0x7c4dcf),
    cyan: RgbaColor::rgb(0x0b7480),
};
