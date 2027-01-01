pub mod board;
pub mod bundles;
pub mod events;
pub mod fleet;
pub mod forge;
pub mod gates;
mod git_diff;
mod highlight;
mod inflate;
pub mod look;
pub mod machines;
pub mod older;
pub mod ops;
pub mod overview;
pub mod pet_file;
pub mod pet_settings;
pub mod pets;
pub mod rails;
pub mod repos;
pub mod row_pets;
pub mod signal;
pub use drover_protocol::{epic_of, run};
pub mod testing;
pub mod toast;
pub mod transcript;
pub mod work;

use drover_protocol::{AccountInfo, AccountSummary, AskRecord, UsageWindow};
use serde_json::Value;

/// What a color means. `Need` is amber and only ever says that something needs the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Need,
    Bad,
    Accent,
    Blue,
    Pink,
    Purple,
    Cyan,
    Muted,
}

fn field<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| data.get(key))
}

fn text<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a str> {
    field(data, keys)?.as_str()
}

fn number(data: &Value, keys: &[&str]) -> Option<u64> {
    field(data, keys)?.as_u64()
}

fn filled(value: Option<&str>) -> Option<&str> {
    value.filter(|s| !s.is_empty())
}

fn in_repo(filter: &str, repo: &str) -> bool {
    filter.is_empty() || filter == repo
}

fn words(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn to_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

fn secs_between(from: i64, to: i64) -> u64 {
    u64::try_from(to.saturating_sub(from)).unwrap_or(0)
}

const fn duration_parts(secs: u64) -> [(u64, char); 2] {
    match secs {
        0..60 => [(secs, 's'), (0, 's')],
        60..3600 => [(secs / 60, 'm'), (secs % 60, 's')],
        3600..86_400 => [(secs / 3600, 'h'), (secs % 3600 / 60, 'm')],
        _ => [(secs / 86_400, 'd'), (secs % 86_400 / 3600, 'h')],
    }
}

/// The next picture to show out of `len`, going round at both ends.
#[must_use]
pub const fn step_index(index: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = if index < len { index } else { index % len };
    if delta < 0 {
        if cur == 0 { len - 1 } else { cur - 1 }
    } else if cur + 1 == len {
        0
    } else {
        cur + 1
    }
}

/// Canonical `repo#issue` key.
#[must_use]
pub fn queue_key(repo: &str, issue: u64) -> String {
    format!("{repo}#{issue}")
}

/// Formats elapsed age since `ts_sec` (`just now`, `42s`, `12m`, `3h`, `4d`).
#[must_use]
pub fn fmt_age(ts_sec: i64, now_sec: i64) -> String {
    match secs_between(ts_sec, now_sec) {
        _ if ts_sec <= 0 => String::new(),
        0..5 => "just now".to_owned(),
        secs => fmt_compact_dur(secs),
    }
}

fn fmt_compact_dur(secs: u64) -> String {
    let [(count, unit), _] = duration_parts(secs);
    format!("{count}{unit}")
}

/// Compact schedule cadence label (`30m`, `1h30m`, `24h`, `7d`).
#[must_use]
pub fn fmt_cadence(interval_secs: u64) -> String {
    let [(count, unit), (rest, subunit)] = duration_parts(interval_secs);
    match (interval_secs, rest) {
        (0, _) => String::new(),
        (86_400, _) => "24h".to_owned(),
        (_, 0) => format!("{count}{unit}"),
        _ => format!("{count}{unit}{rest}{subunit}"),
    }
}

/// Formats byte count for RSS memory badges (`512B`, `42K`, `128M`, `1.2G`).
#[must_use]
pub fn fmt_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    match bytes {
        0..KIB => format!("{bytes}B"),
        KIB..MIB => format!("{}K", bytes / KIB),
        MIB..GIB => format!("{}M", bytes / MIB),
        _ => {
            let tenths = bytes.saturating_mul(10) / GIB;
            format!("{}.{}G", tenths / 10, tenths % 10)
        }
    }
}

fn fmt_tok_s(tok_s: u64) -> String {
    format!("{tok_s} tok/s")
}

/// Display label for a `done` lookback window (`24h`, `72h`, `7d`).
#[must_use]
pub const fn done_window_label(hours: u64) -> &'static str {
    match hours {
        72 => "72h",
        168 => "7d",
        _ => "24h",
    }
}

/// Formats a quota window reset countdown (`resets in 2h 15m`, `resets in 4d 3h`, `resets soon`).
#[must_use]
pub fn fmt_reset_in(resets_at: Option<u64>, now_sec: i64) -> Option<String> {
    let secs = secs_between(now_sec, i64::try_from(resets_at?).ok()?);
    let [(count, unit), (rest, subunit)] = duration_parts(secs);
    Some(match (secs, rest) {
        (0, _) => "resets soon".to_owned(),
        (3600.., 1..) => format!("resets in {count}{unit} {rest}{subunit}"),
        _ => format!("resets in {count}{unit}"),
    })
}

/// Quota percentage remaining (`100 - used_pct`, clamped `0..=100`).
#[must_use]
pub const fn window_left_pct(win: &UsageWindow) -> u32 {
    100_u32.saturating_sub(win.used_pct)
}

/// Expected remaining quota percentage at linear burn rate across the window (`5h` or `7d`), if computable.
#[must_use]
pub fn pace_left_pct(win: &UsageWindow, now_sec: i64) -> Option<u32> {
    let span_secs = match win.label.to_ascii_lowercase().as_str() {
        "5h" => 5 * 3600,
        "7d" => 7 * 86_400,
        "30d" => 30 * 86_400,
        _ => return None,
    };
    let left = secs_between(now_sec, i64::try_from(win.resets_at?).ok()?).min(span_secs);
    u32::try_from(left * 100 / span_secs).ok()
}

/// Remaining quota is grey, and red once less than 15 percent is left.
#[must_use]
pub const fn quota_tone(left_pct: u32) -> Tone {
    if left_pct >= 15 { Tone::Muted } else { Tone::Bad }
}

/// Short display prefix for a Shed provider name.
#[must_use]
pub fn provider_short(provider: &str) -> &str {
    match provider.to_ascii_lowercase().as_str() {
        "claude" | "anthropic" => "claude",
        "codex" | "openai" => "codex",
        "gemini" | "google" => "gemini",
        _ => provider,
    }
}

/// Computes the remaining percentage for one Shed account (preferring explicit `left_pct`, then `100 - max_used_pct`, then tightest window).
#[must_use]
pub fn account_left_pct(acct: &AccountInfo) -> Option<u32> {
    acct.left_pct
        .map(|left| left.min(100))
        .or_else(|| acct.max_used_pct.map(|used| 100_u32.saturating_sub(used)))
        .or_else(|| acct.windows.iter().map(window_left_pct).min())
}

/// Whether an account is signed out (`signed_out`, `signed-out`, `logged_out`, `logged-out`, `unauth*`).
#[must_use]
pub fn account_is_signed_out(acct: &AccountInfo) -> bool {
    let lower = acct.state.to_ascii_lowercase();
    let words = words(&lower);
    words
        .iter()
        .any(|w| matches!(*w, "signedout" | "loggedout") || w.starts_with("unauth"))
        || words
            .windows(2)
            .any(|pair| matches!(pair, ["signed" | "logged", "out"]))
}

/// Picks the lead account for a provider group (active signed-in, else highest remaining quota).
#[must_use]
pub fn provider_lead_account(group: &AccountSummary) -> Option<&AccountInfo> {
    let signed_in = || group.accounts.iter().filter(|a| !account_is_signed_out(a));
    signed_in()
        .find(|a| Some(&a.name) == group.active.as_ref())
        .or_else(|| signed_in().max_by_key(|a| (account_left_pct(a).unwrap_or(0), a.runs)))
}

/// Parses comma/space separated issue blocker numbers, omitting `self_issue` and duplicates.
#[must_use]
pub fn parse_blockers(raw: &str, self_issue: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for num in raw.split(|c: char| !c.is_ascii_digit()).filter_map(|t| t.parse().ok()) {
        if num > 0 && num != self_issue && !out.contains(&num) {
            out.push(num);
        }
    }
    out
}

/// Splits comma-separated labels into trimmed non-empty strings.
#[must_use]
pub fn parse_labels(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// True when an ask is a design/architect approval card (`Approve` / `Request revisions` / `Park` workflow).
#[must_use]
pub fn is_approval_ask(ask: &AskRecord) -> bool {
    let kind = ask.kind.to_ascii_lowercase();
    kind.contains("approval") || kind == "design" || kind == "architect"
}

/// The three built-in approval card verbs matching Web UI's `APPROVAL_VERBS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalVerb {
    Approve,
    Revise,
    Park,
}

impl ApprovalVerb {
    /// All built-in approval verbs in display order.
    pub const ALL: [Self; 3] = [Self::Approve, Self::Revise, Self::Park];

    /// Fallback label used when the server did not supply a matching option.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Approve => "Approve and continue",
            Self::Revise => "Request revisions",
            Self::Park => "Park issue",
        }
    }

    fn matches_option(self, option: &str) -> bool {
        let lower = option.trim().to_ascii_lowercase();
        match self {
            Self::Approve => lower.starts_with("approve"),
            Self::Revise => lower.starts_with("revis") || lower.starts_with("request revis"),
            Self::Park => lower.starts_with("park"),
        }
    }
}

/// One selectable numbered option button on an ask card, preserving its 1-based server index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskOptionPick {
    pub number: usize,
    pub label: String,
    pub answer: String,
}

fn option_number(options: &[String], verb: ApprovalVerb) -> Option<usize> {
    options.iter().position(|o| verb.matches_option(o)).map(|i| i + 1)
}

/// Resolves the `choice` sent to `POST /api/v1/asks/{id}/answer` for an approval verb.
#[must_use]
pub fn approval_choice(options: &[String], verb: ApprovalVerb, feedback: &str) -> Option<String> {
    if verb == ApprovalVerb::Revise {
        let feedback = feedback.trim();
        return (!feedback.is_empty()).then(|| format!("{}: {feedback}", approval_verb_label(options, verb)));
    }
    Some(option_number(options, verb).map_or_else(|| verb.label().to_owned(), |n| n.to_string()))
}

/// Display label for one approval verb button, preserving the server's option text when matched.
#[must_use]
pub fn approval_verb_label(options: &[String], verb: ApprovalVerb) -> String {
    let matched = options.iter().find(|opt| verb.matches_option(opt));
    matched.map_or(verb.label(), |opt| opt.trim()).to_owned()
}

/// Returns server options not bound to an approval verb, keeping each option's 1-based index.
#[must_use]
pub fn approval_extra_options(options: &[String]) -> Vec<AskOptionPick> {
    let bound = ApprovalVerb::ALL.map(|verb| option_number(options, verb));
    let mut picks = ask_option_picks(options);
    picks.retain(|pick| !bound.contains(&Some(pick.number)));
    picks
}

/// Returns numbered option picks for a non-approval ask using Web's 1-based option index answer contract.
#[must_use]
pub fn ask_option_picks(options: &[String]) -> Vec<AskOptionPick> {
    (1..)
        .zip(options)
        .map(|(number, label): (usize, _)| AskOptionPick {
            number,
            label: label.clone(),
            answer: number.to_string(),
        })
        .collect()
}

/// Answer buttons for an ask card: approve and park verbs plus unbound options, or every numbered option.
#[must_use]
pub fn ask_buttons(ask: &AskRecord) -> Vec<AskOptionPick> {
    if !is_approval_ask(ask) {
        return ask_option_picks(&ask.options);
    }
    [ApprovalVerb::Approve, ApprovalVerb::Park]
        .into_iter()
        .map(|verb| AskOptionPick {
            number: option_number(&ask.options, verb).unwrap_or(0),
            label: approval_verb_label(&ask.options, verb),
            answer: approval_choice(&ask.options, verb, "").unwrap_or_default(),
        })
        .chain(approval_extra_options(&ask.options))
        .collect()
}

/// Resolves an inline text reply for `ask`, or `Ok(None)` when there is nothing to send.
pub fn resolve_ask_text_reply(ask: Option<&AskRecord>, draft: &str) -> Result<Option<String>, &'static str> {
    if let Some(record) = ask.filter(|a| is_approval_ask(a)) {
        return approval_choice(&record.options, ApprovalVerb::Revise, draft)
            .map(Some)
            .ok_or("say what to revise first");
    }
    Ok(filled(Some(draft.trim())).map(str::to_owned))
}

/// Formats a UTC day label (`YYYY-MM-DD`) from Unix epoch seconds using Howard Hinnant's civil-from-days algorithm.
#[must_use]
pub fn day_bucket(ts_sec: i64) -> String {
    if ts_sec <= 0 {
        return "earlier".to_owned();
    }
    let z = ts_sec / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Parsed host and backup health from `StatusSnapshot.{host, backup}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHealth {
    pub name: String,
    pub facts: Vec<(String, String)>,
    pub backup: Option<BackupHealth>,
}

/// Parsed backup status from `StatusSnapshot.backup` or `status.host.backup`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupHealth {
    pub state: String,
    pub last_at: Option<i64>,
    pub error: String,
    pub tone: Tone,
}

/// Extracts [`HostHealth`] from `status.host` and `status.backup`, matching Web UI `hostHealth()`.
#[must_use]
pub fn parse_host_health(host: Option<&Value>, backup: Option<&Value>) -> Option<HostHealth> {
    let name = host
        .and_then(|h| h.as_str().or_else(|| text(h, &["name", "hostname"])))
        .unwrap_or_default()
        .trim()
        .to_owned();
    let facts: Vec<_> = host
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(key, _)| !matches!(key.as_str(), "name" | "hostname" | "backup"))
        .filter_map(|(key, value)| {
            let fact = match value {
                Value::String(s) => s.clone(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => return None,
            };
            Some((key.replace('_', " "), fact))
        })
        .collect();
    let backup = backup.or_else(|| host?.get("backup")).and_then(parse_backup_value);
    (!name.is_empty() || !facts.is_empty() || backup.is_some()).then_some(HostHealth { name, facts, backup })
}

fn parse_backup_value(val: &Value) -> Option<BackupHealth> {
    let state = match val {
        Value::String(s) if !s.trim().is_empty() => s.as_str(),
        Value::Object(_) => {
            text(val, &["state", "status"]).unwrap_or_else(|| match val.get("ok").and_then(Value::as_bool) {
                Some(true) => "ok",
                Some(false) => "failing",
                None => "",
            })
        }
        _ => return None,
    }
    .trim();
    let error = text(val, &["error"]).unwrap_or_default().trim();
    Some(BackupHealth {
        state: state.to_owned(),
        last_at: field(val, &["last_at", "last_sync", "at", "ts"]).and_then(Value::as_i64),
        error: error.to_owned(),
        tone: backup_tone(state, error),
    })
}

fn backup_tone(state: &str, error: &str) -> Tone {
    let lower = state.to_ascii_lowercase();
    let words = words(&lower);
    let is_bad = |w: &&str| {
        let listed = matches!(
            *w,
            "stale" | "down" | "off" | "offline" | "missing" | "broken" | "unhealthy" | "degraded" | "not"
        );
        listed || w.starts_with("fail") || w.starts_with("err")
    };
    let is_ok = |w: &&str| w.starts_with("stream") || matches!(*w, "ok" | "fresh" | "healthy" | "up");
    if !error.is_empty() || words.iter().any(is_bad) {
        Tone::Bad
    } else if words.iter().any(is_ok) {
        Tone::Ok
    } else {
        Tone::Muted
    }
}

/// Concise toast summary from a `/api/v1/ops/*` response payload.
#[must_use]
pub fn ops_summary(label: &str, res: &Value) -> String {
    let headline = ["summary", "message"]
        .iter()
        .find_map(|key| filled(res.get(key)?.as_str().map(str::trim)));
    if let Some(headline) = headline {
        return format!("{label}: {headline}");
    }
    let counts = [
        "started",
        "ran",
        "queued",
        "pruned",
        "removed",
        "synced",
        "pushed",
        "filed",
        "published",
    ]
    .iter()
    .filter_map(|key| {
        let value = res.get(key)?;
        let listed = value.as_array().map(|items| to_u64(items.len()));
        let count = listed.or_else(|| value.as_u64())?;
        Some(format!("{count} {key}"))
    })
    .collect::<Vec<_>>();
    let detail = if counts.is_empty() {
        "done".to_owned()
    } else {
        counts.join(", ")
    };
    format!("{label}: {detail}")
}

#[cfg(kani)]
#[path = "presentation_kani.rs"]
mod kani_proofs;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod ask_props;
#[cfg(test)]
mod ask_tests;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod bug_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod bundle_props;
#[cfg(test)]
mod event_kind_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod events_props;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod fleet_props;
#[cfg(test)]
mod fleet_tests;
#[cfg(test)]
mod forge_tests;
#[cfg(test)]
mod gate_report_tests;
#[cfg(test)]
mod highlight_tests;
#[cfg(test)]
mod inflate_form_tests;
#[cfg(test)]
mod label_tests;
#[cfg(test)]
mod markdown_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod older_props;
#[cfg(test)]
mod ops_tests;
#[cfg(test)]
mod pet_fixtures;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod pet_props;
#[cfg(test)]
mod pet_zip_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod prop_boards;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod queue_props;
#[cfg(test)]
mod rails_tests;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod signal_props;
#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test target uses a subset")]
#[path = "../../drover-protocol/src/sim.rs"]
mod sim;
#[cfg(test)]
mod test_board;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod transcript_props;
#[cfg(test)]
mod verdict_tests;
#[cfg(test)]
mod work_tests;
