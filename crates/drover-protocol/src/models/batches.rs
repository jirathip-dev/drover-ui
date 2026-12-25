use serde::{Deserialize, Serialize};

/// Reviewed pull requests that Drover checks and lands together. A `state` this client does not know stays text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub id: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    pub members: Vec<BatchMember>,
}

/// One pull request of a [`Batch`], in the same repository as the issue that reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatchMember {
    pub issue: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
}

/// Why a reviewed pull request cannot join a [`Batch`]. A `code` this client does not know stays text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChecksAlone {
    pub code: String,
    pub reason: String,
}

#[cfg(test)]
#[path = "batches_tests.rs"]
mod tests;
