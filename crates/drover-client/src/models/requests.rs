use serde::{Deserialize, Serialize};

/// Body for `POST /api/v1/queue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueAddRequest {
    pub repo: String,
    pub issue: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default)]
    pub spike: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spike_timebox_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_pr: Option<u64>,
}

impl QueueAddRequest {
    /// All clients timebox an opt-in investigative spike to 30 minutes.
    #[must_use]
    pub fn backlog(repo: String, issue: u64, actor: String, spike: bool) -> Self {
        Self {
            repo,
            issue,
            actor: Some(actor),
            spike,
            spike_timebox_secs: spike.then_some(1800),
            from_pr: None,
        }
    }
}

/// Body for `POST /api/v1/queue/{repo}/reorder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueReorderRequest {
    pub order: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/queue/{repo}/{issue}/blockers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueBlockersRequest {
    pub blockers: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/queue/{repo}/{issue}/park`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueParkRequest {
    pub parked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/asks/{id}/answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskAnswerRequest {
    pub choice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/asks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskCreateRequest {
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/lanes/{name}/{stop,kill}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneControlRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/repos/{repo}/pause`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPauseRequest {
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Body for `POST /api/v1/drive`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

/// Body for `POST /api/v1/ops/{mirror-sync,mirror-watch,jobs-run}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpsRepoRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

/// Body for `POST /api/v1/repos/{repo}/issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueCreateRequest {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub enqueue: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

/// Query parameters for `GET /api/v1/events`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventsQuery {
    pub repo: Option<String>,
    pub limit: Option<usize>,
    pub before_seq: Option<i64>,
    pub kinds: Vec<String>,
}
