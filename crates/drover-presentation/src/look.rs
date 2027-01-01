/// One layer of a soft shadow in pixels, with its opacity in thousandths. An inset layer sits inside the shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shadow {
    pub inset: bool,
    pub y: i16,
    pub blur: i16,
    pub spread: i16,
    pub rgb: u32,
    pub opacity: u16,
}

const fn shadow(inset: bool, [y, blur, spread]: [i16; 3], rgb: u32, opacity: u16) -> Shadow {
    Shadow {
        inset,
        y,
        blur,
        spread,
        rgb,
        opacity,
    }
}

/// Corner radius of the cards around rows.
pub const CARD_RADIUS: i16 = 20;
/// Corner radius of raised buttons.
pub const CONTROL_RADIUS: i16 = 13;
/// Corner radius of the sunk search field.
pub const FIELD_RADIUS: i16 = 14;
/// Corner radius of the floating tab bar.
pub const BAR_RADIUS: i16 = 26;

const RAISED_DARK: [Shadow; 3] = [
    shadow(true, [1, 0, 0], 0x00ff_ffff, 75),
    shadow(false, [1, 2, 0], 0, 500),
    shadow(false, [10, 28, -8], 0, 650),
];
const RAISED_LIGHT: [Shadow; 4] = [
    shadow(true, [1, 0, 0], 0x00ff_ffff, 1000),
    shadow(false, [0, 0, 1], 0, 35),
    shadow(false, [1, 2, 0], 0x003c_2d1e, 70),
    shadow(false, [12, 28, -10], 0x003c_2d1e, 180),
];
const SUNK_DARK: [Shadow; 2] = [
    shadow(true, [2, 5, 0], 0, 450),
    shadow(true, [-1, 0, 0], 0x00ff_ffff, 50),
];
const SUNK_LIGHT: [Shadow; 1] = [shadow(true, [1, 4, 0], 0x003c_2d1e, 120)];

/// Shadows of cards, buttons, the button pill and the tab bar.
#[must_use]
pub const fn raised(dark: bool) -> &'static [Shadow] {
    if dark { &RAISED_DARK } else { &RAISED_LIGHT }
}

/// Shadows of the search field.
#[must_use]
pub const fn sunk(dark: bool) -> &'static [Shadow] {
    if dark { &SUNK_DARK } else { &SUNK_LIGHT }
}

const TITLE_FADE_FROM: f64 = 4.0;
const SHRINK_FROM: f64 = 40.0;
const JITTER: f64 = 6.0;

/// The floating tab bar shrinks while the page scrolls down and grows back when it scrolls up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TabBar {
    pub small: bool,
    /// Rows have moved under the title, so they fade out there.
    pub under_title: bool,
    last: f64,
}

impl TabBar {
    /// The bar after a scroll to `offset` on a page that scrolls as far as `furthest`.
    #[must_use]
    pub fn scrolled(self, offset: f64, furthest: f64) -> Self {
        let offset = offset.min(furthest).max(0.0);
        let under_title = offset > TITLE_FADE_FROM;
        let moved = offset - self.last;
        if moved.abs() < JITTER {
            return Self { under_title, ..self };
        }
        Self {
            small: moved >= JITTER && offset > SHRINK_FROM,
            under_title,
            last: offset,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn design() -> Value {
        serde_json::from_str(include_str!("../../../design/ui.json")).unwrap()
    }

    fn layers(shadows: &[Shadow]) -> Value {
        shadows
            .iter()
            .map(|s| {
                serde_json::json!({
                    "inset": s.inset, "y": s.y, "blur": s.blur, "spread": s.spread,
                    "color": format!("{:06x}", s.rgb), "opacity": s.opacity,
                })
            })
            .collect()
    }

    #[test]
    fn soft_surfaces_match_the_design_file() {
        let design = design();
        for (mode, dark) in [("light", false), ("dark", true)] {
            assert_eq!(design["shadows"][mode]["raised"], layers(raised(dark)), "{mode}");
            assert_eq!(design["shadows"][mode]["sunk"], layers(sunk(dark)), "{mode}");
        }
        let radii = serde_json::json!({
            "card": CARD_RADIUS, "control": CONTROL_RADIUS, "field": FIELD_RADIUS, "bar": BAR_RADIUS,
        });
        assert_eq!(design["radius"], radii);
    }

    fn scroll(offsets: &[f64]) -> TabBar {
        offsets
            .iter()
            .fold(TabBar::default(), |bar, offset| bar.scrolled(*offset, 1000.0))
    }

    #[test]
    fn tab_bar_shrinks_going_down_and_grows_back_going_up() {
        for (offsets, small, under_title) in [
            (&[][..], false, false),
            (&[4.0], false, false),
            (&[30.0], false, true),
            (&[30.0, 60.0], true, true),
            (&[30.0, 60.0, 57.0], true, true),
            (&[30.0, 60.0, 50.0], false, true),
            (&[30.0, 60.0, 54.0], false, true),
            (&[30.0, 40.0], false, true),
            (&[5.0], false, true),
            (&[300.0, 280.0, 290.0], true, true),
            (&[300.0, 0.0], false, false),
        ] {
            let bar = scroll(offsets);
            assert_eq!((bar.small, bar.under_title), (small, under_title), "{offsets:?}");
        }
    }

    #[test]
    fn bouncing_past_either_end_keeps_the_bar_still() {
        assert!(scroll(&[900.0, 1000.0, 1060.0, 1000.0]).small);
        assert_eq!(scroll(&[300.0, 0.0, -50.0, 0.0]), scroll(&[300.0, 0.0]));
    }
}
