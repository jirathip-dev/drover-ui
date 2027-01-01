#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test helpers fail loudly on a bad shape"
)]

use std::fmt::Debug;

use drover_ffi::UniFfiTag;
use drover_ffi::bundles::*;
use drover_ffi::error::FfiError;
use drover_ffi::events::*;
use drover_ffi::links::*;
use drover_ffi::look::*;
use drover_ffi::models::*;
use drover_ffi::overview::*;
use drover_ffi::pet_settings::*;
use drover_ffi::presentation::*;
use drover_ffi::push::*;
use drover_ffi::repos::*;
use drover_ffi::toast::*;
use drover_ffi::wire::{Wire, receive, send};
use proptest::collection::vec;
use proptest::prelude::*;
use uniffi::{Lift, Lower};

pub struct Tape {
    bytes: Vec<u64>,
    at: usize,
}

impl Tape {
    pub const fn new(bytes: Vec<u64>) -> Self {
        Self { bytes, at: 0 }
    }

    fn next(&mut self) -> u64 {
        let value = self.bytes.get(self.at % self.bytes.len()).copied().unwrap_or_default();
        self.at += 1;
        value.rotate_left(u32::try_from(self.at % 64).unwrap())
    }

    fn below(&mut self, count: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(count).unwrap()).unwrap()
    }

    fn any<T: Made>(&mut self) -> T {
        T::made(self)
    }
}

trait Made {
    fn made(tape: &mut Tape) -> Self;
}

macro_rules! numbers {
    ($($number:ident)+) => {$(
        impl Made for $number {
            fn made(tape: &mut Tape) -> Self {
                let value = tape.next().to_be_bytes();
                match tape.below(4) {
                    0 => Self::MAX,
                    1 => Self::MIN,
                    _ => Self::from_be_bytes(*value.first_chunk().unwrap()),
                }
            }
        }
    )+};
}

numbers! { u8 u16 u32 u64 i16 i32 i64 }

impl Made for bool {
    fn made(tape: &mut Tape) -> Self {
        tape.below(2) == 1
    }
}

macro_rules! floats {
    ($($number:ident from $bits:ident)+) => {$(
        impl Made for $number {
            fn made(tape: &mut Tape) -> Self {
                let value = Self::from_bits(tape.any::<$bits>());
                if value.is_finite() { value } else { Self::MIN_POSITIVE }
            }
        }
    )+};
}

floats! { f32 from u32 f64 from u64 }

impl Made for String {
    fn made(tape: &mut Tape) -> Self {
        let letters = ['a', 'Z', '0', ' ', '"', '\n', '\0', '\\', 'é', '語', '🐎', '\u{202e}'];
        (0..tape.below(6)).map(|_| letters[tape.below(letters.len())]).collect()
    }
}

impl<T: Made> Made for Vec<T> {
    fn made(tape: &mut Tape) -> Self {
        (0..tape.below(3)).map(|_| tape.any()).collect()
    }
}

impl<T: Made> Made for Option<T> {
    fn made(tape: &mut Tape) -> Self {
        (tape.below(3) > 0).then(|| tape.any())
    }
}

fn sent<T: Wire + Debug + PartialEq>(value: &T) -> Result<Vec<u8>, TestCaseError> {
    let sent = send(value);
    let back = receive::<T>(&sent);
    prop_assert_eq!(back.as_ref(), Ok(value));
    Ok(sent)
}

fn same<T: Wire + PartialEq>(sent: &[u8], back: &[u8]) -> bool {
    receive::<T>(back).is_ok_and(|back| receive(sent) == Ok(back))
}

fn lowered<T: Lower<UniFfiTag> + Lift<UniFfiTag> + Clone + Debug + PartialEq>(
    value: &T,
) -> Result<Vec<u8>, TestCaseError> {
    let mut sent = Vec::new();
    <T as Lower<UniFfiTag>>::write(value.clone(), &mut sent);
    let mut wire = sent.as_slice();
    let back = <T as Lift<UniFfiTag>>::try_read(&mut wire).ok();
    prop_assert_eq!(back.as_ref(), Some(value));
    prop_assert!(wire.is_empty(), "bytes were left over");
    Ok(sent)
}

fn identical(sent: &[u8], back: &[u8]) -> bool {
    sent == back
}

type Maker = fn(&mut Tape) -> Result<Vec<u8>, TestCaseError>;

pub struct Shape {
    pub name: &'static str,
    pub variants: &'static [&'static str],
    pub by_uniffi: bool,
    pub crossed: fn(&[u8], &[u8]) -> bool,
    makers: &'static [Maker],
}

impl Shape {
    pub fn each_variant(&self, bytes: &[u64]) -> Result<Vec<Vec<u8>>, TestCaseError> {
        let made = self.makers.iter().map(|make| make(&mut Tape::new(bytes.to_vec())));
        made.collect::<Result<_, _>>()
            .map_err(|why| TestCaseError::fail(format!("{}: {why}", self.name)))
    }
}

macro_rules! made {
    (record $name:ident { $($field:ident),+ }) => {
        impl Made for $name {
            fn made(tape: &mut Tape) -> Self {
                Self { $($field: tape.any()),+ }
            }
        }
    };
    (choice $name:ident [ $($variant:ident $({ $($part:tt),+ })?),+ ]) => {
        impl Made for $name {
            fn made(tape: &mut Tape) -> Self {
                let makers: &[fn(&mut Tape) -> Self] = &[$(|_tape| Self::$variant $({ $($part: _tape.any()),+ })?),+];
                makers[tape.below(makers.len())](tape)
            }
        }
    };
}

macro_rules! shapes {
    (
        records { $($record:ident { $($field:ident),+ })+ }
        enums { $($choice:ident [ $($variant:ident $({ $($part:tt),+ })?),+ ])+ }
        uniffi_record $kept:ident { $($kept_field:ident),+ }
        uniffi_enum $error:ident [ $($case:ident { $($case_part:ident),+ }),+ ]
    ) => {
        $(made! { record $record { $($field),+ } })+
        $(made! { choice $choice [ $($variant $({ $($part),+ })?),+ ] })+
        made! { record $kept { $($kept_field),+ } }
        pub const SHAPES: &[Shape] = &[
            $(Shape {
                name: stringify!($record),
                variants: &[],
                by_uniffi: false,
                crossed: same::<$record>,
                makers: &[|tape| sent(&tape.any::<$record>())],
            },)+
            $(Shape {
                name: stringify!($choice),
                variants: &[$(stringify!($variant)),+],
                by_uniffi: false,
                crossed: same::<$choice>,
                makers: &[$(|_tape| sent(&$choice::$variant $({ $($part: _tape.any()),+ })?)),+],
            },)+
            Shape {
                name: stringify!($kept),
                variants: &[],
                by_uniffi: true,
                crossed: identical,
                makers: &[|tape| lowered(&tape.any::<$kept>())],
            },
            Shape {
                name: stringify!($error),
                variants: &[$(stringify!($case)),+],
                by_uniffi: true,
                crossed: identical,
                makers: &[$(|tape| lowered(&$error::$case { $($case_part: tape.any()),+ })),+],
            },
        ];
    };
}

shapes! {
records {
    FfiAccountInfo { name, state, limited_until, max_used_pct, left_pct, windows, ending, runs }
    FfiAccountSummary { provider, active, rotation, accounts }
    FfiActivityBlock { kind, label, status, command, folds, lines, marker, indent, quoted, columns }
    FfiActivityLine { kind, spans }
    FfiActivitySpan { text, ink, strong, emphasis, strike, link }
    FfiAgentPet { agent, name, pet, picture, act }
    FfiApnsRegistration { registered, enabled }
    FfiAskButton { label, answer }
    FfiAskRecord { id, repo, issue, kind, question, options, status, answer, answered_by, created_at,
        answered_at, images }
    FfiBadge { caption, label, icon, spoken }
    FfiBoardSnapshot { fetched_at, status, stats, queue, recent_done, done_hours, lanes, asks, events, issues,
        setup, jobs, presentation }
    FfiBoardState { revision, connection, snapshot, stale, refresh_needed, last_error, sse_reconnects,
        last_event_id }
    FfiBundle { key, state, since, machine, size, running }
    FfiBundleHeading { label, spoken, phase }
    FfiCheckGate { name, status, time, tone }
    FfiChecks { heading, tone, tail, summary, gates }
    FfiDashboardStats { merged_7d, merged_daily, done_today, busy, approval, owner, rate_limited,
        rounds_per_issue, in_flight, in_flight_cap, needs_you, in_progress, queued }
    FfiDriveReport { repo, actions, recovery_active, effective_cap, in_flight }
    FfiEdge { repo, prerequisite, dependent }
    FfiEpicProgress { slug, label }
    FfiEventRecord { seq, ts, repo, issue, kind, actor, data_json }
    FfiEventRow { signal, title, text, reference, pr }
    FfiEventsRequest { repo, limit, before_seq, kinds }
    FfiExternalPrInfo { number, title, head_branch, base_branch, draft, issue, author, url, updated_at }
    FfiFleetCounters { open_asks, active_lanes, checking, alerts }
    FfiFleetGlance { counters, needs, headline, warnings, url, lanes, more, updated_at, keeps_board, age, stale
        }
    FfiFleetIssue { repo, paused, number, title, body, state, labels, url, queued, stage, round, pr_number,
        pr_draft, lane, blocked_by, waiting }
    FfiFleetPet { picture, row, icon, tone, label }
    FfiFleetUpdate { glance, changed }
    FfiHeadline { title, detail }
    FfiHealth { ok, version, sha }
    FfiHeavyHolder { repo, issue, lane, role }
    FfiHeavySlots { active, max, holders }
    FfiHiddenRepos { text, action, none_active }
    FfiHostIssue { number, title, body, state, labels, url, created_at }
    FfiHostPr { number, issue, title, body, state, head_branch, head_sha, base_branch, mergeable, draft, url }
    FfiJobMetric { name, value, prev_value, unit, better, slipped, history }
    FfiJobOpenIssue { number, title, url }
    FfiJobRecord { repo, job, kind, builtin, ratchet, enabled, repo_paused, interval_secs, last_run_at,
        next_run_at, due, status, active_lane, skip_reason, last_summary, last_tail, open_issue, metrics }
    FfiLaneActionResult { ok, name, action }
    FfiLaneField { label, tone, icon, detail_only, spoken, agent, full }
    FfiLaneInfo { name, repo, issue, role, state, cwd, exit, acp, account, model, effort, since, tok_s,
        rss_bytes, cpu_pct, branch, pr_number, is_live, model_name }
    FfiLanePet { lane, spoken, picture, act, needs, moving, offset_ms, lift }
    FfiLaneRow { phase, signal, name, title, reference, state, tone, section, moving, reason, details, pet, pr,
        pr_url }
    FfiLaneTail { name, tail }
    FfiMarkLook { icon, tone, dim }
    FfiNeedRow { id, reference, title, state, pr, since, picture, opens }
    FfiOffer { id, name, in_drover }
    FfiOfferText { detail, accept, refuse }
    FfiOverview { loaded, fetched_at, lanes, more, columns, pet_size, row_height, quiet, items, unread }
    FfiPatch { files, additions, deletions, files_shown, lines, lines_shown, totals, notice, block }
    FfiPetSettings { agents, shelf }
    FfiPetWords { title, agents_title, shelf_title, add, remove, remove_hint, add_hint, made_by_others,
        too_large, max_bytes }
    FfiPhase { icon, tone, rhythm, cycle_ms }
    FfiPicture { id, sheet }
    FfiPlaced { width, height, below }
    FfiPose { column, row, hop }
    FfiPresentation { active_repos, summary, blocked, lanes, entries, graph, pulls, epics, slots, bundles,
        overview, pets, tests, lanes_count }
    FfiPullRow { repo, number, issue, title, branch, url, draft, tracked, hold, link_target }
    FfiPushAlert { link, shown_in_app }
    FfiPushStatus { on, note }
    FfiQueueEntry { repo, issue, position, stage, round, blocked_by, lane, pr_number, pr_url, pr_draft,
        issue_url, title, head_sha, failed_heads, last_verdict, waiting, updated_at, is_spike }
    FfiQueueParkResult { ok, parked, changed }
    FfiQueueResponse { items, recent_done, done_hours }
    FfiQueueRow { repo, issue, in_progress, rank, repo_rank, pending, completed, unknown, checks_running,
        status, checks, wait_reason, pr_wait, tone, steps, search, verdicts, row_status, bundle, companions,
        alone_note, alone_reason, pet }
    FfiQueueSlot { in_progress, epic, bundle }
    FfiQueueStatus { signal, label, phase, moving, reason, reason_tone, started, machine }
    FfiRailRow { width, tracks, blocked, focused, node }
    FfiRecentDone { repo, issue, title, pr_number, merge_sha, merged_at }
    FfiRemoval { question, detail }
    FfiRepoSetup { repo, scanned_at, gaps }
    FfiRepoStatus { name, provider, slug, integration, paused, auto_recovery, recovery_active, in_flight,
        effective_cap, configured_cap, queued, open_asks, web_url, max_rounds, heavy, external_prs }
    FfiRowPet { picture, agent, act, moving, mark }
    FfiRunBinding { name, repo, issue, role, cwd, state, since, ended, phase, confirmed }
    FfiServerConfig { base_url, bearer_token, retry_ms, timeout_secs, cache_path }
    FfiSetupGap { id, gap, fix, scope, required, feature }
    FfiSetupSnapshot { repos }
    FfiShadow { inset, y, blur, spread, rgb, opacity }
    FfiShelfPet { id, name, picture, removable }
    FfiSignal { icon, tone, label, word }
    FfiSlotCount { label, tone }
    FfiSoftLook { raised, sunk, card_radius, control_radius, field_radius }
    FfiStance { fit, foot, dark, naps }
    FfiStatusSnapshot { now, heavy, heavy_in_flight, heavy_cap, repos, active_lanes, open_asks, recent_events,
        recent_done, accounts }
    FfiTestRow { repo, issue, reference, title, pr, since, machine, signal, phase, pet, search }
    FfiTrack { x, stroke, tone, dim }
    FfiUsageWindow { label, used_pct, resets_at }
    FfiVerdict { kind, verdict, body, tone, ts }
    FfiWorkflowStep { label, state }
}
enums {
    FfiAct [ Idle, Failed, Waiting, Working, Reviewing ]
    FfiActivityToken [ Start, Update { activity_id, pinned } ]
    FfiApnsEnv [ Sandbox, Production ]
    FfiConnectionState [ Disconnected, Connecting, Live, Reconnecting, Offline ]
    FfiDeepLink [ Ask { id }, Status, Lanes, Fleet ]
    FfiEventsEnd [ More, PageLimit { reached }, Failed, History, Full ]
    FfiForgeItem [ Issue, Pull, Diff ]
    FfiIcon [ Pull, Branch, Queue, Events, Lanes, Ops, Alert, Check, Claude, Codex, Gemini, Provider, Refresh,
        Setup, Settings, Copy, Graph, Repo, Search, Fix, Review, Merge, Inbox, Jobs, Code, Host, Cloud, Anvil,
        Github, Gitlab, Pass, Fail, Tick, Cross, Talk, Pause, Dot, Fleet ]
    FfiIssueStage [ Queued, Spike, Design, Architect, Impl, Checking, Review, Verify, Fix, ReadyToMerge, Merged,
        WaitingAsk, Parked, Closed, Unknown ]
    FfiMark [ Checking, Waiting, Held, NeedsYou ]
    FfiOpens [ Requests, Lane { name }, Issue { repo, issue }, Nothing ]
    FfiQueueLine [ Section { title, count }, Epic { slug, visible, folded }, Bundle { key, shown, indented },
        Row { index, epic, bundle } ]
    FfiRepoFilter [ Active, All, One { 0 } ]
    FfiRhythm [ Wave, Steps, Breathe ]
    FfiRunPhase [ Unseen, Seen, Missing, Replaced ]
    FfiStreamEvent [ Update { reason, id }, Other { event, data, id } ]
    FfiStroke [ Through, Up, Down, Fork ]
    FfiToastCause [ Notice, BoardRead ]
    FfiTone [ Ok, Need, Bad, Accent, Blue, Pink, Purple, Cyan, Muted ]
    FfiWorkflowStateKind [ Done, Active, Fail, Todo ]
}
uniffi_record FfiPetFile { id, name, picture }
uniffi_enum FfiError [ Http { status, message }, Network { message, offline }, Decode { message }, BadUrl { url }, Local
        { message }, Cache { message } ]
}

proptest! {
    #[test]
    fn prop_every_shape_reads_back_in_rust(bytes in vec(any::<u64>(), 1..60)) {
        for shape in SHAPES {
            let values = shape.each_variant(&bytes)?;
            prop_assert_eq!(values.len(), shape.variants.len().max(1), "{}", shape.name);
            for value in values {
                prop_assert!((shape.crossed)(&value, &value), "{}", shape.name);
                let json = serde_json::from_slice::<serde_json::Value>(&value).is_ok();
                prop_assert_eq!(json, !shape.by_uniffi, "{}", shape.name);
            }
        }
    }
}
