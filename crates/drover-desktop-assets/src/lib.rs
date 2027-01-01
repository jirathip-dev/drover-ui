pub mod keys;
pub mod theme;

#[cfg(test)]
mod asset_tests;

use serde::{Deserialize, Serialize};

/// Active top-level navigation tab matching the Web UI tab bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    #[default]
    Fleet,
    #[serde(alias = "jobs", alias = "ops")]
    Queue,
    Events,
    Lanes,
}

impl Tab {
    /// Short display label matching Web UI navigation.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fleet => "fleet",
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
        }
    }

    /// Page title and tab bar name.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Fleet => "Fleet",
            Self::Queue => "Queue",
            Self::Events => "Events",
            Self::Lanes => "Lanes",
        }
    }
}
