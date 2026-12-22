pub(crate) mod board;
pub(crate) use drover_desktop_assets::localtime;
pub(crate) mod ops;

use std::time::{SystemTime, UNIX_EPOCH};

use drover_client::{AccountInfo, AccountSummary, AskRecord, UsageWindow};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Ok,
    Warn,
    Bad,
    Accent,
    Purple,
    Cyan,
    Muted,
}

#[must_use]
pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

#[must_use]
pub(crate) fn queue_key(repo: &str, issue: u64) -> String {
    format!("{repo}#{issue}")
}

#[must_use]
pub(crate) fn fmt_age(ts_sec: i64, now_sec: i64) -> String {
    if ts_sec <= 0 {
        return String::new();
    }
    let delta = now_sec.saturating_sub(ts_sec).max(0);
    if delta < 5 {
        return "just now".to_owned();
    }
    fmt_compact_dur(u64::try_from(delta).unwrap_or(0))
}

#[must_use]
pub(crate) fn fmt_compact_dur(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

#[must_use]
pub(crate) fn fmt_cadence(interval_secs: u64) -> String {
    if interval_secs == 0 {
        return String::new();
    }
    if interval_secs < 60 {
        return format!("{interval_secs}s");
    }
    if interval_secs < 3600 {
        let mins = interval_secs / 60;
        let rem = interval_secs % 60;
        return if rem == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m{rem}s")
        };
    }
    if interval_secs <= 86_400 {
        let hours = interval_secs / 3600;
        let rem = (interval_secs % 3600) / 60;
        return if rem == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h{rem}m")
        };
    }
    let days = interval_secs / 86_400;
    let rem = (interval_secs % 86_400) / 3600;
    if rem == 0 {
        format!("{days}d")
    } else {
        format!("{days}d{rem}h")
    }
}

#[must_use]
pub(crate) fn fmt_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if bytes < KIB {
        format!("{bytes}B")
    } else if bytes < MIB {
        format!("{}K", bytes / KIB)
    } else if bytes < GIB {
        format!("{}M", bytes / MIB)
    } else {
        let tenths = bytes.saturating_mul(10) / GIB;
        format!("{}.{}G", tenths / 10, tenths % 10)
    }
}

#[must_use]
pub(crate) fn fmt_tok_s(tok_s: u64) -> String {
    format!("{tok_s} tok/s")
}

#[must_use]
pub(crate) const fn done_window_label(hours: u64) -> &'static str {
    match hours {
        72 => "72h",
        168 => "7d",
        _ => "24h",
    }
}

#[must_use]
pub(crate) fn fmt_reset_in(resets_at: Option<u64>, now_sec: i64) -> Option<String> {
    let target = i64::try_from(resets_at?).ok()?;
    let rem = target.saturating_sub(now_sec);
    if rem <= 0 {
        return Some("resets soon".to_owned());
    }
    let secs = u64::try_from(rem).unwrap_or(0);
    if secs < 60 {
        return Some(format!("resets in {secs}s"));
    }
    if secs < 3600 {
        return Some(format!("resets in {}m", secs / 60));
    }
    if secs < 86_400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        return Some(if m > 0 {
            format!("resets in {h}h {m}m")
        } else {
            format!("resets in {h}h")
        });
    }
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    Some(if h > 0 {
        format!("resets in {d}d {h}h")
    } else {
        format!("resets in {d}d")
    })
}

#[must_use]
pub(crate) const fn window_left_pct(win: &UsageWindow) -> u32 {
    100_u32.saturating_sub(win.used_pct)
}

#[must_use]
pub(crate) fn pace_left_pct(win: &UsageWindow, now_sec: i64) -> Option<u32> {
    let span_secs: u64 = match win.label.to_ascii_lowercase().as_str() {
        "5h" => 5 * 3600,
        "7d" => 7 * 86_400,
        "30d" => 30 * 86_400,
        _ => return None,
    };
    let target = i64::try_from(win.resets_at?).ok()?;
    let rem = target.saturating_sub(now_sec);
    if rem <= 0 {
        return Some(0);
    }
    let rem_u = u64::try_from(rem).unwrap_or(0).min(span_secs);
    let pct = rem_u.saturating_mul(100) / span_secs;
    u32::try_from(pct.min(100)).ok()
}

#[must_use]
pub(crate) const fn quota_tone(left_pct: u32) -> Tone {
    if left_pct >= 50 {
        Tone::Ok
    } else if left_pct >= 15 {
        Tone::Warn
    } else {
        Tone::Bad
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_quota_left_pct_and_tone_partition() {
        let used_a: u32 = kani::any();
        let used_b: u32 = kani::any();
        let win_a = UsageWindow {
            label: String::new(),
            used_pct: used_a,
            resets_at: None,
        };
        let win_b = UsageWindow {
            label: String::new(),
            used_pct: used_b,
            resets_at: None,
        };
        let left_a = window_left_pct(&win_a);
        let left_b = window_left_pct(&win_b);
        assert!(left_a <= 100 && left_b <= 100);
        if used_a <= used_b {
            assert!(left_a >= left_b);
        }

        let left: u32 = kani::any();
        let tone = quota_tone(left);
        if left >= 50 {
            assert_eq!(tone, Tone::Ok);
        } else if left >= 15 {
            assert_eq!(tone, Tone::Warn);
        } else {
            assert_eq!(tone, Tone::Bad);
        }
    }

    #[kani::proof]
    #[kani::unwind(8)]
    fn verify_pace_left_pct_bounded_and_overflow_free() {
        let label_choice: u8 = kani::any();
        kani::assume(label_choice < 4);
        let label = match label_choice {
            0 => "5h",
            1 => "7d",
            2 => "30d",
            _ => "1h",
        };
        let has_reset: bool = kani::any();
        let resets_val: u64 = kani::any();
        let now_sec: i64 = kani::any();
        let win = UsageWindow {
            label: label.to_owned(),
            used_pct: 0,
            resets_at: has_reset.then_some(resets_val),
        };
        let out = pace_left_pct(&win, now_sec);
        if label_choice == 3 || !has_reset {
            assert_eq!(out, None);
        } else if let Some(pct) = out {
            assert!(pct <= 100);
            if let Ok(target) = i64::try_from(resets_val)
                && target <= now_sec
            {
                assert_eq!(pct, 0);
            }
        }
    }
}

#[must_use]
pub(crate) fn provider_short(provider: &str) -> &str {
    match provider.to_ascii_lowercase().as_str() {
        "claude" | "anthropic" => "claude",
        "codex" | "openai" => "codex",
        "gemini" | "google" => "gemini",
        _ => provider,
    }
}

#[must_use]
pub(crate) fn account_left_pct(acct: &AccountInfo) -> Option<u32> {
    if let Some(left) = acct.left_pct {
        return Some(left.min(100));
    }
    if let Some(used) = acct.max_used_pct {
        return Some(100_u32.saturating_sub(used));
    }
    acct.windows.iter().map(window_left_pct).min()
}

#[must_use]
pub(crate) fn account_is_signed_out(acct: &AccountInfo) -> bool {
    let lower = acct.state.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words
        .iter()
        .any(|&w| matches!(w, "signedout" | "loggedout") || w.starts_with("unauth"))
    {
        return true;
    }
    words
        .windows(2)
        .any(|pair| matches!(pair, ["signed" | "logged", "out"]))
}

#[must_use]
pub(crate) fn provider_lead_account(group: &AccountSummary) -> Option<&AccountInfo> {
    let signed_in: Vec<&AccountInfo> = group.accounts.iter().filter(|a| !account_is_signed_out(a)).collect();
    if signed_in.is_empty() {
        return None;
    }
    if let Some(active) = group.active.as_deref()
        && let Some(hit) = signed_in.iter().find(|a| a.name == active)
    {
        return Some(hit);
    }
    signed_in
        .into_iter()
        .max_by_key(|a| (account_left_pct(a).unwrap_or(0), a.runs))
}

#[must_use]
pub(crate) fn parse_blockers(raw: &str, self_issue: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for token in raw.split(|c: char| !c.is_ascii_digit()) {
        if token.is_empty() {
            continue;
        }
        if let Ok(num) = token.parse::<u64>()
            && num > 0
            && num != self_issue
            && !out.contains(&num)
        {
            out.push(num);
        }
    }
    out
}

#[must_use]
pub(crate) fn parse_labels(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub(crate) fn epic_of(labels: &[String]) -> Option<&str> {
    for label in labels {
        let trimmed = label.trim();
        if trimmed.len() >= 5 && trimmed.is_char_boundary(5) && trimmed[..5].eq_ignore_ascii_case("epic:") {
            let slug = trimmed[5..].trim();
            if !slug.is_empty() {
                return Some(slug);
            }
        }
    }
    None
}

#[must_use]
pub(crate) fn is_approval_ask(ask: &AskRecord) -> bool {
    let kind = ask.kind.to_ascii_lowercase();
    kind.contains("approval") || kind == "design" || kind == "architect"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalVerb {
    Approve,
    Revise,
    Park,
}

impl ApprovalVerb {
    pub(crate) const ALL: [Self; 3] = [Self::Approve, Self::Revise, Self::Park];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Approve => "Approve and continue",
            Self::Revise => "Request revisions",
            Self::Park => "Park issue",
        }
    }

    #[must_use]
    pub(crate) fn matches_option(self, option: &str) -> bool {
        let lower = option.trim().to_ascii_lowercase();
        match self {
            Self::Approve => lower.starts_with("approve"),
            Self::Revise => lower.starts_with("revis") || lower.starts_with("request revis"),
            Self::Park => lower.starts_with("park"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AskOptionPick {
    pub number: usize,
    pub label: String,
    pub answer: String,
}

#[must_use]
pub(crate) fn approval_choice(options: &[String], verb: ApprovalVerb, feedback: &str) -> Option<String> {
    let idx = options.iter().position(|opt| verb.matches_option(opt));
    if verb == ApprovalVerb::Revise {
        let trimmed = feedback.trim();
        if trimmed.is_empty() {
            return None;
        }
        let prefix = idx.and_then(|i| options.get(i)).map_or(verb.label(), |o| o.trim());
        return Some(format!("{prefix}: {trimmed}"));
    }
    Some(idx.map_or_else(|| verb.label().to_owned(), |i| (i + 1).to_string()))
}

#[must_use]
pub(crate) fn approval_verb_label(options: &[String], verb: ApprovalVerb) -> String {
    options
        .iter()
        .find(|opt| verb.matches_option(opt))
        .map_or_else(|| verb.label().to_owned(), |opt| opt.trim().to_owned())
}

#[must_use]
pub(crate) fn approval_extra_options(options: &[String]) -> Vec<AskOptionPick> {
    let matched: [Option<usize>; 3] = ApprovalVerb::ALL.map(|verb| options.iter().position(|o| verb.matches_option(o)));
    options
        .iter()
        .enumerate()
        .filter(|(idx, _)| !matched.contains(&Some(*idx)))
        .map(|(idx, opt)| {
            let number = idx + 1;
            AskOptionPick {
                number,
                label: opt.clone(),
                answer: number.to_string(),
            }
        })
        .collect()
}

#[must_use]
pub(crate) fn ask_option_picks(options: &[String]) -> Vec<AskOptionPick> {
    options
        .iter()
        .enumerate()
        .map(|(idx, opt)| {
            let number = idx + 1;
            AskOptionPick {
                number,
                label: opt.clone(),
                answer: number.to_string(),
            }
        })
        .collect()
}

pub(crate) fn resolve_ask_text_reply(ask: Option<&AskRecord>, draft: &str) -> Result<Option<String>, &'static str> {
    if let Some(record) = ask
        && is_approval_ask(record)
    {
        return approval_choice(&record.options, ApprovalVerb::Revise, draft)
            .map(Some)
            .ok_or("say what to revise first");
    }
    let trimmed = draft.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
}

#[must_use]
pub(crate) fn day_bucket(ts_sec: i64) -> String {
    if ts_sec <= 0 {
        return "earlier".to_owned();
    }
    let days = ts_sec.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

pub(crate) use drover_desktop_assets::civil_from_days;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostHealth {
    pub name: String,
    pub facts: Vec<(String, String)>,
    pub backup: Option<BackupHealth>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackupHealth {
    pub state: String,
    pub last_at: Option<i64>,
    pub error: String,
    pub tone: Tone,
}

#[must_use]
pub(crate) fn parse_host_health(host: Option<&Value>, backup: Option<&Value>) -> Option<HostHealth> {
    let host_obj = host.and_then(Value::as_object);
    let name = match host {
        Some(Value::String(s)) => s.trim().to_owned(),
        _ => host_obj
            .and_then(|o| o.get("name").or_else(|| o.get("hostname")))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned(),
    };
    let mut facts = Vec::new();
    if let Some(obj) = host_obj {
        for (k, v) in obj {
            if matches!(k.as_str(), "name" | "hostname" | "backup") {
                continue;
            }
            let val_str = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            facts.push((k.replace('_', " "), val_str));
        }
    }
    let backup_raw = backup.or_else(|| host_obj.and_then(|o| o.get("backup")));
    let parsed_backup = backup_raw.and_then(parse_backup_value);
    if name.is_empty() && facts.is_empty() && parsed_backup.is_none() {
        return None;
    }
    Some(HostHealth {
        name,
        facts,
        backup: parsed_backup,
    })
}

fn parse_backup_value(val: &Value) -> Option<BackupHealth> {
    match val {
        Value::String(s) if !s.trim().is_empty() => {
            let state = s.trim().to_owned();
            let tone = backup_tone(&state, "");
            Some(BackupHealth {
                state,
                last_at: None,
                error: String::new(),
                tone,
            })
        }
        Value::Object(obj) => {
            let state = obj
                .get("state")
                .or_else(|| obj.get("status"))
                .and_then(Value::as_str)
                .map_or_else(
                    || match obj.get("ok").and_then(Value::as_bool) {
                        Some(true) => "ok".to_owned(),
                        Some(false) => "failing".to_owned(),
                        None => String::new(),
                    },
                    |s| s.trim().to_owned(),
                );
            let last_at = obj
                .get("last_at")
                .or_else(|| obj.get("last_sync"))
                .or_else(|| obj.get("at"))
                .or_else(|| obj.get("ts"))
                .and_then(Value::as_i64);
            let error = obj.get("error").and_then(Value::as_str).unwrap_or("").trim().to_owned();
            let tone = backup_tone(&state, &error);
            Some(BackupHealth {
                state,
                last_at,
                error,
                tone,
            })
        }
        _ => None,
    }
}

fn backup_tone(state: &str, error: &str) -> Tone {
    if !error.is_empty() {
        return Tone::Bad;
    }
    let lower = state.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let is_bad = words.iter().any(|w| {
        w.starts_with("fail")
            || w.starts_with("err")
            || matches!(
                *w,
                "stale" | "down" | "off" | "offline" | "missing" | "broken" | "unhealthy" | "degraded" | "not"
            )
    });
    if is_bad {
        return Tone::Bad;
    }
    let is_ok = words
        .iter()
        .any(|w| w.starts_with("stream") || matches!(*w, "ok" | "fresh" | "healthy" | "up"));
    if is_ok { Tone::Ok } else { Tone::Muted }
}

#[must_use]
pub(crate) fn ops_summary(label: &str, res: &Value) -> String {
    let Some(obj) = res.as_object() else {
        return format!("{label}: done");
    };
    for key in ["summary", "message"] {
        if let Some(text) = obj.get(key).and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return format!("{label}: {trimmed}");
            }
        }
    }
    let mut parts = Vec::new();
    for key in [
        "started",
        "ran",
        "queued",
        "pruned",
        "removed",
        "synced",
        "pushed",
        "filed",
        "published",
    ] {
        if let Some(n) = obj.get(key).and_then(Value::as_u64) {
            parts.push(format!("{n} {key}"));
        } else if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            parts.push(format!("{} {key}", arr.len()));
        }
    }
    if parts.is_empty() {
        format!("{label}: done")
    } else {
        format!("{label}: {}", parts.join(", "))
    }
}
