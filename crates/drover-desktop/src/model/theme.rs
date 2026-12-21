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

impl Palette {
    const fn from_hex(
        dark: bool,
        [
            bg,
            card,
            edge,
            line,
            fg,
            mute,
            accent,
            anchor,
            ok,
            warn,
            bad,
            purple,
            cyan,
        ]: [u32; 13],
        scrim: (u32, u8),
    ) -> Self {
        Self {
            dark,
            bg: RgbaColor::rgb(bg),
            card: RgbaColor::rgb(card),
            edge: RgbaColor::rgb(edge),
            line: RgbaColor::rgb(line),
            scrim: RgbaColor::rgba(scrim.0, scrim.1),
            fg: RgbaColor::rgb(fg),
            mute: RgbaColor::rgb(mute),
            accent: RgbaColor::rgb(accent),
            link: RgbaColor::rgb(anchor),
            ok: RgbaColor::rgb(ok),
            warn: RgbaColor::rgb(warn),
            bad: RgbaColor::rgb(bad),
            purple: RgbaColor::rgb(purple),
            cyan: RgbaColor::rgb(cyan),
        }
    }
}

macro_rules! define_schemes {
    ($( $(#[$vattr:meta])* $var:ident => ($id:literal, $label:literal, $dark:expr, $colors:expr, $scrim:expr) ),+ $(,)?) => {
        /// All 16 colour schemes matching `SCHEMES` in `web/src/app.js`.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub(crate) enum SchemeId {
            $( $(#[$vattr])* $var, )+
        }

        impl SchemeId {
            /// Complete ordered list matching the Web UI Settings picker.
            pub(crate) const ALL: [Self; 16] = [ $( Self::$var, )+ ];

            /// Canonical kebab-case identifier matching `web/src/app.js`.
            #[must_use]
            pub(crate) const fn id(self) -> &'static str {
                match self { $( Self::$var => $id, )+ }
            }

            /// Display label matching `SCHEMES` in `web/src/app.js`.
            #[must_use]
            pub(crate) const fn label(self) -> &'static str {
                match self { $( Self::$var => $label, )+ }
            }

            /// Resolves this scheme's exact [`Palette`] tokens.
            #[must_use]
            pub(crate) const fn palette(self) -> Palette {
                match self { $( Self::$var => Palette::from_hex($dark, $colors, $scrim), )+ }
            }
        }
    };
}

// Colors order: [bg, card, edge, line, fg, mute, accent, link, ok, warn, bad, purple, cyan]
define_schemes! {
    #[default]
    CleanDark => ("clean-dark", "Clean dark (default)", true, [0x161616, 0x1f1f1f, 0x3a3a3a, 0x2a2a2a, 0xececec, 0xa3a3a3, 0xececec, 0x8ab4f8, 0x769672, 0xc5a370, 0xbb776e, 0xa295bb, 0x6da1a5], (0x000000, 0x99)),
    CleanLight => ("clean-light", "Clean light", false, [0xfafafa, 0xf2f2f2, 0xd1d1d1, 0xe4e4e4, 0x1c1c1c, 0x5e5e5e, 0x1c1c1c, 0x1d4ed8, 0x547850, 0x927236, 0xa75953, 0x74678e, 0x3c797d], (0x000000, 0x4d)),
    Farm => ("farm", "Farm dark", true, [0x0f1a13, 0x1d1a12, 0x3b3a27, 0x26301f, 0xece4cc, 0xa3a68a, 0xecdba6, 0x7cc4f0, 0x7fd06a, 0xf29b4b, 0xff7d6e, 0xc7a4ff, 0x5fd0c4], (0x050b08, 0xaa)),
    FarmLight => ("farm-light", "Farm light", false, [0xf5efda, 0xebe2c4, 0xcbbd90, 0xe0d6b4, 0x29251a, 0x5c573f, 0x6b3410, 0x1f639b, 0x2a6d1c, 0x7a5f00, 0xb81d3c, 0x7a4aa8, 0x1c6e70], (0x2b2418, 0x66)),
    BushDark => ("bush-dark", "Bush dark", true, [0x14152b, 0x1f2040, 0x3b3b66, 0x272848, 0xf0e6d2, 0xaaa3bd, 0xe89a4c, 0xa9c4f0, 0x86c96e, 0xf3dc6a, 0xff6f8e, 0xc6a3ec, 0x6fcac0], (0x050612, 0x99)),
    BushLight => ("bush-light", "Bush light", false, [0xf5ecd8, 0xebdfc4, 0xcdbb94, 0xe0d2b4, 0x2b2118, 0x5d4e3b, 0x983815, 0x3a5a8c, 0x386826, 0x765700, 0xa3134d, 0x74488f, 0x256a63], (0x2b1d12, 0x66)),
    GardenDark => ("garden-dark", "Garden dark", true, [0x181c15, 0x24231b, 0x463f2c, 0x2b2e23, 0xece4cf, 0xa7a28a, 0xeda055, 0x93c9c0, 0x74c760, 0xf5df63, 0xff6f7a, 0xc9a2e8, 0x66c8bd], (0x080a06, 0xaa)),
    GardenLight => ("garden-light", "Garden light", false, [0xf7f2e6, 0xeee6d3, 0xd3c6a6, 0xe3d9c2, 0x2a2b22, 0x5b5a49, 0x9a3f1a, 0x1f6470, 0x33721c, 0x7a5f00, 0xa8164f, 0x7b4a9e, 0x1d6a6d], (0x2a261c, 0x66)),
    Kitchen => ("kitchen", "Kitchen dark", true, [0x1a1816, 0x24201c, 0x4a3f2e, 0x2e2a26, 0xefe3cb, 0xa89a87, 0xe89a62, 0xc4a88f, 0x6cc96e, 0xf4d24e, 0xff5c84, 0xd39ad0, 0x62c9c0], (0x0a0908, 0xaa)),
    KitchenLight => ("kitchen-light", "Kitchen light", false, [0xf8f5f0, 0xeee8df, 0xd2c4ae, 0xe6ddd0, 0x2a2420, 0x5e554b, 0x94431a, 0x3f5878, 0x2a7030, 0x7d6400, 0xb8174f, 0x8a4a88, 0x1b6e68], (0x2a2420, 0x66)),
    GithubDark => ("github-dark", "GitHub dark", true, [0x0d1117, 0x161b22, 0x30363d, 0x21262d, 0xc9d1d9, 0x8b949e, 0x58a6ff, 0x58a6ff, 0x3fb950, 0xd29922, 0xf85149, 0xbc8cff, 0x39c5cf], (0x000000, 0xaa)),
    Dracula => ("dracula", "Dracula", true, [0x282a36, 0x303341, 0x44475a, 0x343746, 0xf8f8f2, 0xa9b1d6, 0xbd93f9, 0x8be9fd, 0x50fa7b, 0xffb86c, 0xff5555, 0xff79c6, 0x8be9fd], (0x14151b, 0xaa)),
    Gruvbox => ("gruvbox", "Gruvbox", true, [0x282828, 0x32302f, 0x504945, 0x3c3836, 0xebdbb2, 0xad9e88, 0x83a598, 0x83a598, 0x8fbf5a, 0xfabd2f, 0xfb4934, 0xd3869b, 0x8ec07c], (0x000000, 0xaa)),
    Nord => ("nord", "Nord", true, [0x2e3440, 0x3b4252, 0x4c566a, 0x3b4252, 0xe5e9f0, 0xa7b1c2, 0x88c0d0, 0x8fb4d8, 0x9ccc8c, 0xebcb8b, 0xff6b76, 0xc8a6c8, 0x8fbcbb], (0x1b1f27, 0xaa)),
    SolarizedDark => ("solarized-dark", "Solarized dark", true, [0x002b36, 0x073642, 0x2a4d57, 0x0a3a46, 0x93a1a1, 0x8e9d9f, 0x4fa1db, 0x4fa1db, 0x74b041, 0xc99a1a, 0xdf4341, 0x9195d3, 0x3eaaa2], (0x001014, 0xaa)),
    Paper => ("paper", "Paper", false, [0xfbf8f1, 0xf3eee2, 0xd8d0bf, 0xe7e0d0, 0x24292f, 0x5b616a, 0x0b5cad, 0x0b5cad, 0x197b35, 0x8a5a00, 0xc4202b, 0x7c4dcf, 0x0b7480], (0x2b2418, 0x66)),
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

struct PackMeta {
    id: &'static str,
    queue_title: &'static str,
    lanes_title: &'static str,
    /// `[working, idle, needs, done]`
    states: [&'static str; 4],
    /// `[impl, rev, needs, idle, other]`
    glyphs: [&'static str; 5],
    /// `[(day_sky, day_ground), (night_sky, night_ground)]`
    backdrops: [(u32, u32); 2],
}

impl PackId {
    /// Complete ordered list matching `PACKS`.
    pub(crate) const ALL: [Self; 5] = [Self::Farm, Self::Bush, Self::Garden, Self::Kitchen, Self::Terminal];

    const fn meta(self) -> &'static PackMeta {
        match self {
            Self::Farm => &PackMeta {
                id: "farm",
                queue_title: "the paddock",
                lanes_title: "the herd",
                states: ["on the trail", "grazing", "at the gate", "in the stable"],
                glyphs: ["~h=", "+h~", "!h!", "~h.", "[h]"],
                backdrops: [(0x28475c, 0x1e3522), (0x0f1a2a, 0x112016)],
            },
            Self::Bush => &PackMeta {
                id: "bush",
                queue_title: "the outback",
                lanes_title: "the mob",
                states: ["on the move", "having a kip", "screech", "home and hosed"],
                glyphs: ["~R^", "=K|", "[W]", "zK.", "ha!"],
                backdrops: [(0x4b3b2c, 0x3a2618), (0x14152b, 0x231b18)],
            },
            Self::Garden => &PackMeta {
                id: "garden",
                queue_title: "the counter",
                lanes_title: "the shelves",
                states: ["being tended", "resting", "thirsty", "ready for sale"],
                glyphs: ["~.Y", "oY.", ",v,", "c.Y", "*Y*"],
                backdrops: [(0x252a1e, 0x3b2a1c), (0x252a1e, 0x3b2a1c)],
            },
            Self::Kitchen => &PackMeta {
                id: "kitchen",
                queue_title: "tickets",
                lanes_title: "the line",
                states: ["on the line", "standing by", "the bell", "at the pass"],
                glyphs: ["c~@", "c-o", "c!^", "c..", "c>="],
                backdrops: [(0x2b2520, 0x1e1a17), (0x2b2520, 0x1e1a17)],
            },
            Self::Terminal => &PackMeta {
                id: "terminal",
                queue_title: "queue",
                lanes_title: "lanes",
                states: ["working", "idle", "needs attention", "done"],
                glyphs: [">", "?", "!", "·", "#"],
                backdrops: [(0x161616, 0x1f1f1f), (0x161616, 0x1f1f1f)],
            },
        }
    }

    /// Canonical pack name.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        self.meta().id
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
        self.meta().queue_title
    }

    /// Pack-localized title for the Lanes tab header.
    #[must_use]
    pub(crate) const fn lanes_title(self) -> &'static str {
        self.meta().lanes_title
    }

    /// Pack-localized word for a lane's state (`working`, `idle`, `needs`, `done`).
    #[must_use]
    pub(crate) fn state_word(self, state: &str) -> &'static str {
        let [working, idle, needs, done] = self.meta().states;
        match state {
            "working" => working,
            "idle" => idle,
            "needs" => needs,
            "done" => done,
            _ => "active",
        }
    }

    /// Compact inline row glyph matching `ascii_rows` in `dist/packs/*/theme.json`.
    #[must_use]
    pub(crate) fn row_glyph(self, kind: &str) -> &'static str {
        let [imp, rev, needs, idle, other] = self.meta().glyphs;
        match kind {
            "impl" => imp,
            "rev" => rev,
            "needs" => needs,
            "idle" => idle,
            _ => other,
        }
    }

    /// Multi-line ASCII scene pose matching `ascii` in `dist/packs/*/theme.json`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn scene_ascii(self, pose: &str) -> &'static str {
        let [imp, rev, blocked, done, idle] = match self {
            Self::Farm => [
                "     _/>\n\\=~(___)\n \\ /  \\",
                "#   _/>\n#~(___)\n# |  |o/",
                "   />! H\n ~(_/  H\n  / \\  H",
                "   _/|##\n~(__)|##\n /\\  |##",
                "\n~(____)\n | | \\>,",
            ],
            Self::Bush => [
                "   //_\n~__( o>\n //  \\\\",
                "=====||\n (oYo)||\n      ||",
                "  _..._\n / () \\\n/_/''\\_\\",
                "ha! ha!\n  (o<=\n  |##|",
                " \\ z /\n (-Y-)\n   \\|/",
            ],
            Self::Garden => [
                " o~. \\|/\n |=|  |\n     \\_/",
                " (o) \\|/\n   \\  |\n     \\_/",
                " !  ,  ,\n    \\|/\n    \\_/",
                " *  \\Y/*\n    \\|/\n    \\_/",
                " c[] \\|/\n      |\n     \\_/",
            ],
            Self::Kitchen => ["♨\ncook", "♨\ntaste", "!\nbell", "✓\nserve", "·\nwait"],
            Self::Terminal => ["[RUN]", "[REV]", "[ATTN]", "[DONE]", "[IDLE]"],
        };
        match pose {
            "impl" => imp,
            "rev" => rev,
            "blocked" => blocked,
            "done" => done,
            _ => idle,
        }
    }

    /// Scene backdrop sky and ground colors (`(sky, ground)`) for day or night.
    #[must_use]
    pub(crate) const fn scene_backdrop(self, night: bool) -> (RgbaColor, RgbaColor) {
        let [day, night_bg] = self.meta().backdrops;
        let (sky, ground) = if night { night_bg } else { day };
        (RgbaColor::rgb(sky), RgbaColor::rgb(ground))
    }
}
