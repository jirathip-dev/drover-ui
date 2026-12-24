use serde::{Deserialize, Deserializer, Serialize};

use super::{Batch, ChecksAlone};

/// Where a machine is. It picks the icon; the name never does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Host,
    Cloud,
    #[default]
    #[serde(other)]
    Unknown,
}

/// The machine a lane or check runs on, with the name the server chose for display.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunsOn {
    pub place: Place,
    pub name: String,
}

/// A check that is running now. The server omits it at any other time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckRun {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_on: Option<RunsOn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

/// Check slots in use on one machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckSlots {
    pub runs_on: RunsOn,
    pub active: usize,
    pub max: usize,
    pub waiting: usize,
}

/// An issue from the status feed's `queue_items` that has a running check, a batch or a reason to be checked alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckedIssue {
    pub repo: String,
    pub issue: u64,
    #[serde(default)]
    pub check: Option<CheckRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<Batch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_alone: Option<ChecksAlone>,
}

pub(super) fn reported_only<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<CheckedIssue>, D::Error> {
    let mut items = Vec::<CheckedIssue>::deserialize(de)?;
    items.retain(|item| item.check.is_some() || item.batch.is_some() || item.checks_alone.is_some());
    Ok(items)
}

#[cfg(test)]
#[path = "machines_tests.rs"]
mod tests;
