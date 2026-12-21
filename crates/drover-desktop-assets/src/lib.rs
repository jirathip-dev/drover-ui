//! Layer-0 pure-Rust desktop assets: colour schemes, theme-pack SVGs, keyboard mapping,
//! and local timezone / day-night helpers.
//!
//! Zero dependency on `drover-client`, `reqwest`, `tokio`, or `gpui` so Cargo compiles this
//! crate concurrently with `drover-client` and `drover-updater`.

pub mod keys;
pub mod localtime;
pub mod scene_assets;
pub mod scene_farm;
pub mod theme;

use serde::{Deserialize, Serialize};

/// Active top-level navigation tab matching the Web UI tab bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    #[default]
    Queue,
    Events,
    Lanes,
    Jobs,
}

impl Tab {
    /// Short display label matching Web UI navigation.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
            Self::Jobs => "jobs",
        }
    }
}

/// Scene sky lighting mode for outdoor scenes (`A`, `day`, `night`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SceneLight {
    #[default]
    Auto,
    Day,
    Night,
}

impl SceneLight {
    /// Cycles `auto -> day -> night -> auto`, matching the Web UI header toggle.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Day,
            Self::Day => Self::Night,
            Self::Night => Self::Auto,
        }
    }

    /// Short header badge label.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Auto => "A",
            Self::Day => "day",
            Self::Night => "night",
        }
    }
}

/// Repo activity level driving scene mood/load badges and wind animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneLoadLevel {
    Calm,
    Busy,
    Held,
}

impl SceneLoadLevel {
    /// Short cache key token.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Busy => "busy",
            Self::Held => "held",
        }
    }
}

/// Howard Hinnant's civil-from-days algorithm (days since `1970-01-01`).
#[must_use]
pub const fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}
