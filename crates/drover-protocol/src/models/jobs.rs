use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// One held metric sample reported on a ratchet job (`GET /api/v1/jobs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobMetric {
    pub name: String,
    pub value: Option<Value>,
    pub prev_value: Option<Value>,
    pub unit: String,
    pub better: String,
    pub slipped: bool,
    #[serde(deserialize_with = "deserialize_metric_history")]
    pub history: Vec<f64>,
}

impl JobMetric {
    /// Extracts [`Self::value`] as a finite `f64`, parsing numeric strings when present.
    #[must_use]
    pub fn value_f64(&self) -> Option<f64> {
        value_to_finite_f64(self.value.as_ref()?)
    }

    /// Extracts [`Self::prev_value`] as a finite `f64`, parsing numeric strings when present.
    #[must_use]
    pub fn prev_value_f64(&self) -> Option<f64> {
        value_to_finite_f64(self.prev_value.as_ref()?)
    }
}

fn value_to_finite_f64(val: &Value) -> Option<f64> {
    val.as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|n| n.is_finite())
}

/// Linked open issue on a scheduled or ratchet job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobOpenIssue {
    pub number: u64,
    pub title: String,
    pub url: String,
}

wire_struct! {
    #[allow(clippy::struct_excessive_bools, reason = "mirrors Drover's flat JobInfo REST JSON contract")]
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    /// One scheduled or ratchet job returned by `GET /api/v1/jobs`.
    pub struct JobInfo {
        @req pub repo: String,
        @req pub job: String,
        pub kind: String,
        pub ratchet: bool,
        pub builtin: bool,
        #[serde(default = "default_true")]
        @req pub enabled: bool,
        pub repo_paused: bool,
        pub interval_secs: u64,
        pub status: String,
        pub active_lane: Option<String>,
        pub last_run_at: Option<i64>,
        pub next_run_at: Option<i64>,
        pub due: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub skip_reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub summary: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_summary: Option<String>,
        #[serde(alias = "last_output", alias = "tail", skip_serializing_if = "Option::is_none")]
        pub last_tail: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        pub open_issue: Option<Value>,
        pub metrics: Vec<JobMetric>,
    }
}

impl JobInfo {
    /// Extracts linked open issue metadata from [`Self::open_issue`] (positive issue number or `{ number|issue, title?, url? }`).
    #[must_use]
    pub fn parsed_open_issue(&self) -> Option<JobOpenIssue> {
        let issue = self.open_issue.as_ref()?;
        let number = issue.get("number").or_else(|| issue.get("issue")).unwrap_or(issue);
        let text = |key| issue.get(key).and_then(Value::as_str).map_or_default(str::to_owned);
        Some(JobOpenIssue {
            number: number.as_u64().filter(|&n| n > 0)?,
            title: text("title"),
            url: text("url"),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum JobsWire {
    Wrapped { jobs: Vec<JobInfo> },
    Bare(Vec<JobInfo>),
}

impl From<JobsWire> for Vec<JobInfo> {
    fn from(wire: JobsWire) -> Self {
        match wire {
            JobsWire::Wrapped { jobs } | JobsWire::Bare(jobs) => jobs,
        }
    }
}

const fn default_true() -> bool {
    true
}

fn deserialize_metric_history<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<f64>, D::Error> {
    let raw = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    let samples = raw.iter().map(|entry| entry.get("value").unwrap_or(entry));
    Ok(samples.filter_map(Value::as_f64).filter(|n| n.is_finite()).collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit tests unwrap fixture JSON")]
mod tests {
    use super::*;

    #[test]
    fn deserializes_bare_and_wrapped_jobs_with_flexible_open_issue_and_history() {
        let wrapped = r#"{
            "jobs": [
                {
                    "repo": "drover",
                    "job": "speed-app",
                    "kind": "ratchet",
                    "ratchet": true,
                    "interval_secs": 604800,
                    "last_run_at": 1700000000,
                    "next_run_at": 1700604800,
                    "due": false,
                    "status": "ok",
                    "open_issue": 42,
                    "metrics": [
                        {
                            "name": "status-ms",
                            "value": 14,
                            "prev_value": 22,
                            "unit": "ms",
                            "better": "lower",
                            "slipped": false,
                            "history": [25, { "value": 22 }, 14]
                        }
                    ]
                },
                {
                    "repo": "drover",
                    "job": "nightly",
                    "builtin": true,
                    "open_issue": { "number": 7, "title": "nightly red", "url": "https://anvil.local/7" },
                    "last_output": "tail line"
                }
            ]
        }"#;
        let wire: JobsWire = serde_json::from_str(wrapped).unwrap();
        let list: Vec<JobInfo> = wire.into();
        assert_eq!(list.len(), 2);
        let speed = list.first().unwrap();
        assert!(speed.enabled);
        assert!(speed.ratchet);
        assert_eq!(
            speed.parsed_open_issue(),
            Some(JobOpenIssue {
                number: 42,
                title: String::new(),
                url: String::new(),
            })
        );
        assert_eq!(speed.metrics.first().unwrap().history, vec![25.0, 22.0, 14.0]);

        let nightly = list.get(1).unwrap();
        assert_eq!(nightly.parsed_open_issue().map(|i| i.number), Some(7));
        assert_eq!(nightly.last_tail.as_deref(), Some("tail line"));

        let bare: JobsWire = serde_json::from_str(r#"[{"repo":"drover","job":"prune","open_issue":0}]"#).unwrap();
        let bare_list: Vec<JobInfo> = bare.into();
        assert_eq!(bare_list.len(), 1);
        assert_eq!(bare_list.first().unwrap().parsed_open_issue(), None);

        assert!(serde_json::from_str::<JobsWire>("{}").is_err());
    }

    #[test]
    fn metric_values_parse_finite_numbers_and_numeric_strings_only() {
        let cases = [
            (serde_json::json!(14), Some(14.0)),
            (serde_json::json!(-2.5), Some(-2.5)),
            (serde_json::json!(" 7.25 "), Some(7.25)),
            (serde_json::json!("NaN"), None),
            (serde_json::json!("inf"), None),
            (serde_json::json!("fast"), None),
            (serde_json::json!(true), None),
            (serde_json::json!(null), None),
        ];
        for (raw, want) in cases {
            let metric = JobMetric {
                value: Some(raw.clone()),
                prev_value: Some(raw.clone()),
                ..JobMetric::default()
            };
            assert_eq!(metric.value_f64(), want, "value {raw}");
            assert_eq!(metric.prev_value_f64(), want, "prev_value {raw}");
        }
        let split = JobMetric {
            value: Some(serde_json::json!(3)),
            prev_value: None,
            ..JobMetric::default()
        };
        assert_eq!((split.value_f64(), split.prev_value_f64()), (Some(3.0), None));
        let missing = JobMetric {
            value: None,
            prev_value: Some(serde_json::json!("9")),
            ..JobMetric::default()
        };
        assert_eq!((missing.value_f64(), missing.prev_value_f64()), (None, Some(9.0)));
    }

    #[test]
    fn open_issue_requires_a_positive_number_in_every_shape() {
        let parse = |raw: Value| {
            JobInfo {
                open_issue: Some(raw),
                ..JobInfo::default()
            }
            .parsed_open_issue()
        };
        assert_eq!(parse(serde_json::json!({ "number": 0, "title": "t" })), None);
        assert_eq!(parse(serde_json::json!({ "issue": 0 })), None);
        assert_eq!(parse(serde_json::json!({ "issue": 5 })).map(|i| i.number), Some(5));
        assert_eq!(
            parse(serde_json::json!({ "number": 1, "title": "t", "url": "u" })),
            Some(JobOpenIssue {
                number: 1,
                title: "t".into(),
                url: "u".into(),
            })
        );
        assert_eq!(parse(serde_json::json!(1)).map(|i| i.number), Some(1));
        assert_eq!(parse(serde_json::json!(-3)), None);
        assert_eq!(parse(serde_json::json!("12")), None);
        assert_eq!(JobInfo::default().parsed_open_issue(), None);
    }
}
