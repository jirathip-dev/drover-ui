use drover_client::{HostIssue, IssueStage, RecentDoneItem};
use serde_json::{Value, json};

use super::backend::BackendEvent;
use super::config::OriginToken;
use super::controller::{ActiveSheet, NewIssueState, UiState};
use super::fmt::Tone;
use super::test_kit::{board, desk, issue_sheet, toast};

fn queued(extra: &Value) -> Value {
    let mut entry = json!({"repo": "atlas", "issue": 7, "stage": "queued"});
    let fields = extra.as_object().expect("fields").clone();
    entry.as_object_mut().expect("entry").extend(fields);
    json!({ "queue": [entry] })
}

#[test]
fn only_an_open_unstarted_issue_can_be_linked() {
    let fleet = |repo: &str, number: u64, state: &str| json!({"issues": [{"repo": repo, "number": number, "title": "Fix", "state": state}]});
    for (label, snapshot, linkable) in [
        ("queued", queued(&json!({})), true),
        ("started", queued(&json!({"stage": "impl"})), false),
        ("has a pull request", queued(&json!({"pr_number": 3})), false),
        ("has a lane", queued(&json!({"lane": "lane-1"})), false),
        ("is blocked", queued(&json!({"blocked_by": [2]})), false),
        ("is waiting", queued(&json!({"waiting": "checks"})), false),
        ("open", fleet("atlas", 7, "open"), true),
        ("closed", fleet("atlas", 7, "closed"), false),
        ("another issue", fleet("atlas", 8, "open"), false),
        ("another repo", fleet("beta", 7, "open"), false),
        ("unknown", json!({}), false),
    ] {
        let mut ui = desk(&snapshot);
        assert_eq!(ui.can_link("atlas", 7), linkable, "{label}");
        assert_eq!(ui.begin_link("atlas", 7), linkable, "{label}");
        assert_eq!(ui.is_issue_enqueuing("atlas", 7), linkable, "{label}");
        assert!(!ui.can_link("atlas", 7) && !ui.begin_link("atlas", 7), "{label}");
    }
}

fn open_backlog(repo: &str) -> UiState {
    let mut ui = desk(&queued(&json!({"issue": 9})));
    ui.open_backlog_sheet(repo.to_owned());
    ui
}

fn backlog_marks(ui: &UiState) -> (bool, bool) {
    match &ui.sheet {
        Some(ActiveSheet::Backlog(backlog)) => (backlog.enqueuing.contains(&7), backlog.queued_now.contains(&7)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_backlog_row_is_queued_once() {
    let mut other = open_backlog("beta");
    assert!(!other.begin_backlog_enqueue("atlas", 7) && !other.is_issue_enqueuing("atlas", 7));
    let mut ui = open_backlog("atlas");
    assert!(!ui.begin_backlog_enqueue("atlas", 9), "it is in the queue");
    assert!(ui.begin_backlog_enqueue("atlas", 7));
    assert_eq!(
        (backlog_marks(&ui), ui.is_issue_enqueuing("atlas", 7)),
        ((true, false), true)
    );
    assert!(!ui.begin_backlog_enqueue("atlas", 7));
    ui.enqueuing_issues.clear();
    assert!(!ui.begin_backlog_enqueue("atlas", 7), "the row itself is busy");

    let failed = Err("enqueue failed".to_owned());
    assert!(!ui.finish_queue_add("beta", 7, None, failed.clone()));
    assert_eq!(backlog_marks(&ui), (true, false), "another repo's answer");
    assert!(!ui.finish_queue_add("atlas", 7, None, failed));
    assert_eq!(
        (backlog_marks(&ui), toast(&ui)),
        ((false, false), Some("enqueue failed"))
    );
    assert!(ui.begin_backlog_enqueue("atlas", 7));
    assert!(ui.finish_queue_add("atlas", 7, None, Ok("queued atlas#7".to_owned())));
    assert_eq!(
        (backlog_marks(&ui), toast(&ui)),
        ((false, true), Some("queued atlas#7"))
    );
    assert!(!ui.begin_backlog_enqueue("atlas", 7), "it was queued a moment ago");
    let mut direct = desk(&queued(&json!({})));
    assert!(!direct.begin_issue_enqueue("atlas", 7) && direct.begin_issue_enqueue("atlas", 8));
    assert!(!direct.begin_issue_enqueue("atlas", 8));
}

fn form(repo: &str, title: &str) -> NewIssueState {
    NewIssueState {
        repo: repo.to_owned(),
        title: title.to_owned(),
        labels: "bug, ui".to_owned(),
        body: "Now".to_owned(),
        enqueue: true,
        submitting: false,
    }
}

fn repos() -> Value {
    json!({"status": {"repos": [{"name": "atlas"}, {"name": "beta"}]}})
}

#[test]
fn a_new_issue_needs_a_title_and_a_repo_this_server_knows() {
    let unknown = Some("select a configured repository on this server");
    for (repo, title, submitting, sent, told) in [
        (" beta ", " Fix ", false, true, None),
        ("beta", " ", false, false, None),
        ("gamma", "Fix", false, false, unknown),
        (" ", "Fix", false, false, unknown),
        ("", "", false, false, None),
        ("beta", "Fix", true, false, None),
        ("gamma", "Fix", true, false, None),
    ] {
        let mut ui = desk(&repos());
        let form = NewIssueState {
            submitting,
            ..form(repo, title)
        };
        assert_eq!(ui.can_submit_new_issue(&form), sent, "{repo:?} {title:?}");
        ui.open_sheet(ActiveSheet::NewIssue(form));
        let begun = ui.begin_new_issue_submit();
        assert_eq!((begun.is_some(), toast(&ui)), (sent, told), "{repo:?} {title:?}");
        assert_eq!(ui.submitted(), sent || submitting);
        if let Some((repo, request, sheet)) = begun {
            assert_eq!((repo.as_str(), request.title.as_str(), sheet), ("beta", "Fix", 1));
            assert_eq!((request.body.as_str(), request.enqueue), ("Now", true));
            assert_eq!(
                (request.labels, request.actor),
                (vec!["bug".to_owned(), "ui".to_owned()], Some("desktop".to_owned()))
            );
        }
    }
    assert_eq!(desk(&repos()).begin_new_issue_submit(), None);
    let mut nameless = desk(&json!({"status": {"repos": [{"name": ""}]}}));
    let blank = form("", "Fix");
    assert!(!nameless.can_submit_new_issue(&blank));
    nameless.open_sheet(ActiveSheet::NewIssue(blank));
    assert_eq!(nameless.begin_new_issue_submit(), None);
}

#[test]
fn a_refused_new_issue_can_be_sent_again_from_the_same_sheet() {
    for (answers, submitting) in [(Some(1), false), (None, false), (Some(2), true)] {
        let mut ui = desk(&repos());
        ui.open_sheet(ActiveSheet::NewIssue(form("beta", "Fix")));
        assert!(ui.begin_new_issue_submit().is_some());
        assert!(!ui.finish_new_issue_submit(answers, Err("no".to_owned())));
        assert_eq!((ui.submitted(), toast(&ui)), (submitting, Some("no")), "{answers:?}");
        assert!(ui.finish_new_issue_submit(Some(1), Ok("created beta#3".to_owned())));
        assert_eq!((ui.sheet.is_none(), toast(&ui)), (true, Some("created beta#3")));
    }
}

#[test]
fn a_new_issue_starts_in_the_selected_or_the_first_repo() {
    let mut ui = desk(&repos());
    assert_eq!(ui.default_repo().as_deref(), Some("atlas"));
    ui.select_repo("beta");
    assert_eq!(ui.default_repo().as_deref(), Some("beta"));
    ui.select_repo("gamma");
    assert_eq!(ui.default_repo().as_deref(), Some("atlas"));
    assert_eq!(desk(&json!({})).default_repo(), None);

    let repo = |ui: &UiState| match &ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => form.repo.clone(),
        other => panic!("{other:?}"),
    };
    for (typed, submitting, want) in [("", false, "atlas"), ("", true, ""), ("beta", false, "beta")] {
        let mut early = desk(&json!({}));
        early.open_new_issue_sheet();
        if let Some(ActiveSheet::NewIssue(form)) = &mut early.sheet {
            typed.clone_into(&mut form.repo);
            form.submitting = submitting;
        }
        early.apply_board_update(board(&repos()));
        assert_eq!(repo(&early), want);
    }
    ui.select_repo("beta");
    ui.open_new_issue_sheet();
    assert_eq!(repo(&ui), "beta");
}

#[test]
fn an_answer_clears_its_draft_and_a_failure_keeps_it() {
    let asks = json!({"asks": [
        {"id": "q0", "repo": "atlas", "status": "open", "kind": "approval", "question": "Ship?", "options": ["approve", "revise"], "created_at": 1},
        {"id": "q1", "repo": "atlas", "status": "open", "question": "Which?", "created_at": 1}
    ]});
    let mut ui = desk(&asks);
    ui.ask_drafts.insert("q1".to_owned(), " blue ".to_owned());
    assert_eq!(ui.resolve_ask_text_reply("q1"), Ok(Some("blue".to_owned())));
    assert_eq!(ui.resolve_ask_text_reply("q2"), Ok(None));
    assert_eq!(ui.resolve_ask_text_reply("q0"), Err("say what to revise first"));
    ui.ask_feedback_open.insert("q1".to_owned());
    assert!(ui.begin_ask_answer("q1") && !ui.begin_ask_answer("q1"));
    assert!(!ui.finish_ask_answer("q1", Err("no".to_owned())));
    assert_eq!(
        (ui.ask_drafts.len(), ui.ask_feedback_open.len(), toast(&ui)),
        (1, 1, Some("no"))
    );
    assert!(ui.begin_ask_answer("q1") && ui.finish_ask_answer("q1", Ok(())));
    assert_eq!(
        (ui.ask_drafts.len(), ui.ask_feedback_open.len(), toast(&ui)),
        (0, 0, Some("answered"))
    );
    assert_eq!(ui.ask_submitting.len(), 0);
}

const FULL: &str = "0123456789012345678901234567890123456789";

fn host(number: u64) -> HostIssue {
    serde_json::from_value(json!({
        "number": number, "title": "Host title", "state": "closed", "body": "Host body", "labels": ["host"]
    }))
    .expect("host issue")
}

fn done(issue: u64, merged_at: i64, title: Option<&str>) -> RecentDoneItem {
    serde_json::from_value(json!({
        "repo": "atlas", "issue": issue, "title": title, "merged_at": merged_at, "merge_sha": FULL
    }))
    .expect("done item")
}

fn fleet(repo: &str, number: u64) -> Value {
    json!({
        "repo": repo, "number": number, "title": format!("{repo} {number}"), "state": "open",
        "body": format!("body {repo} {number}"), "labels": [repo], "paused": true
    })
}

#[test]
fn an_issue_sheet_reads_the_fleet_row_of_exactly_its_issue() {
    let rows = json!({"issues": [fleet("beta", 7), fleet("atlas", 8), fleet("atlas", 7)]});
    let mut ui = desk(&rows);
    assert_eq!(ui.open_issue_sheet_for("atlas", 7), 1);
    let sheet = issue_sheet(&ui);
    assert_eq!((sheet.title.as_str(), sheet.body.as_str()), ("atlas 7", "body atlas 7"));
    assert_eq!(
        (sheet.labels.as_slice(), sheet.paused),
        (["atlas".to_owned()].as_slice(), true)
    );
    assert_eq!((sheet.state.as_str(), sheet.stage), ("open", None));

    assert_eq!(ui.open_host_issue_sheet("atlas", &host(7)), 2);
    let sheet = issue_sheet(&ui);
    assert_eq!((sheet.title.as_str(), sheet.body.as_str()), ("Host title", "Host body"));
    assert_eq!(
        (sheet.state.as_str(), sheet.labels.as_slice()),
        ("closed", ["host".to_owned()].as_slice())
    );
    assert!(!sheet.paused, "only the repo's own pause counts for a host issue");

    assert_eq!(ui.open_issue_sheet_for("gamma", 1), 3);
    let sheet = issue_sheet(&ui);
    assert_eq!(
        (sheet.title.as_str(), sheet.body.as_str(), sheet.paused),
        ("(issue #1)", "", false)
    );
}

#[test]
fn an_issue_sheet_takes_the_pause_of_its_own_repo() {
    let status = json!({"status": {"repos": [{"name": "beta", "paused": true}, {"name": "atlas"}]}});
    let paused = |repo: &str| {
        let mut ui = desk(&status);
        ui.open_issue_sheet_for(repo, 7);
        issue_sheet(&ui).paused
    };
    assert!(paused("beta") && !paused("atlas") && !paused("gamma"));
}

#[test]
fn an_issue_sheet_joins_the_queue_entry_and_the_finished_work() {
    let mut ui = desk(&queued(
        &json!({"title": "Queued title", "blocked_by": [2, 5], "stage": "review"}),
    ));
    ui.open_issue_sheet_for("atlas", 7);
    let sheet = issue_sheet(&ui);
    assert_eq!(
        (sheet.title.as_str(), sheet.stage),
        ("Queued title", Some(IssueStage::Review))
    );
    assert_eq!(
        (sheet.blockers_input.as_str(), sheet.original_blockers.as_str()),
        ("2, 5", "2, 5")
    );

    let opened = |recent: &[RecentDoneItem], item: Option<&RecentDoneItem>| {
        let mut ui = desk(&json!({}));
        ui.board.snapshot.recent_done = recent.to_vec();
        let id = match item {
            Some(item) => ui.open_done_issue_sheet(item),
            None => ui.open_issue_sheet_for("atlas", 7),
        };
        let sheet = issue_sheet(&ui);
        let facts = (sheet.title.clone(), sheet.merged_at, sheet.merge_sha.is_some());
        (id, facts, sheet.state.clone(), sheet.stage)
    };
    let merged = |title: &str, at: Option<i64>| {
        let facts = (title.to_owned(), at, true);
        (1, facts, "closed".to_owned(), Some(IssueStage::Merged))
    };
    let (recent, item) = (done(7, 100, Some("Recent")), done(7, 200, Some("Item")));
    let (undated, unknown) = (done(7, 0, None), done(7, 0, Some("Item")));
    assert_eq!(
        opened(&[done(8, 50, None), recent.clone()], None),
        merged("Recent", Some(100))
    );
    assert_eq!(opened(&[], Some(&item)), merged("Item", Some(200)));
    assert_eq!(
        opened(std::slice::from_ref(&recent), Some(&item)),
        merged("Recent", Some(100))
    );
    assert_eq!(
        opened(std::slice::from_ref(&undated), Some(&item)),
        merged("Item", Some(200))
    );
    assert_eq!(opened(&[undated], None), merged("(issue #7)", Some(0)));
    assert_eq!(opened(&[], Some(&unknown)), merged("Item", None));
    let other_repo = RecentDoneItem {
        repo: "beta".to_owned(),
        ..recent
    };
    let open = ("(issue #7)".to_owned(), None, false);
    assert_eq!(opened(&[other_repo], None), (1, open, "open".to_owned(), None));
}

#[test]
fn a_ready_answer_or_a_setup_refresh_says_what_happened() {
    let mut ui = desk(&json!({}));
    ui.ready_pending.insert(("atlas".to_owned(), 12));
    ui.ready_pending.insert(("atlas".to_owned(), 13));
    for (number, result, told) in [
        (12, Ok(()), "atlas PR #12 ready for review"),
        (13, Err("not a draft".to_owned()), "not a draft"),
    ] {
        ui.apply_backend_event(BackendEvent::ReadyFinished {
            repo: "atlas".to_owned(),
            number,
            result,
        });
        assert_eq!(toast(&ui), Some(told));
        assert!(!ui.ready_pending.contains(&("atlas".to_owned(), number)));
    }
    ui.toast.dismiss();
    for (applied, told) in [(false, None), (true, Some("setup gaps refreshed"))] {
        let snapshot = serde_json::from_value(json!({"repos": []})).expect("setup");
        ui.finish_setup_refresh(None, applied, Ok(snapshot));
        assert_eq!(toast(&ui), told);
    }
    ui.finish_setup_refresh(None, true, Err("busy".to_owned()));
    assert_eq!(toast(&ui), Some("setup refresh failed: busy"));
}

#[test]
fn settings_carry_a_token_only_to_the_origin_it_was_made_for() {
    let (a, b) = ("http://host-a:7780", "http://host-b:7780");
    let submit = |url: &str, typed: &str, clear: bool| {
        let mut ui = desk(&json!({}));
        ui.prefs.server_url = a.to_owned();
        ui.credential = OriginToken::bind(a, "saved");
        ui.open_settings_sheet();
        if let Some(ActiveSheet::Settings(form)) = &mut ui.sheet {
            assert_eq!((form.url.as_str(), form.actor.as_str()), (a, "desktop"));
            form.url = format!(" {url} ");
            typed.clone_into(&mut form.token);
            form.clear_token = clear;
        }
        let sent = ui.prepare_settings_submission().expect("settings");
        assert_eq!((sent.url.as_str(), sent.actor.as_str()), (url, "desktop"));
        sent.bearer_token().map(str::to_owned)
    };
    let token = |text: &str| Some(text.to_owned());
    assert_eq!(submit(a, "", false), token("saved"));
    assert_eq!(submit(a, "", true), None);
    assert_eq!(submit(b, "", false), None);
    assert_eq!(submit(b, " typed ", false), token("typed"));
    assert_eq!(submit(a, "typed", true), token("typed"));
    assert_eq!(desk(&json!({})).prepare_settings_submission(), None);
}

#[test]
fn a_reconnect_keeps_what_belongs_to_the_window_and_drops_the_rest() {
    let mut ui = desk(&repos());
    ui.overrides.actor = Some("cli".to_owned());
    ui.overrides.server_url = Some("http://host-c:7780".to_owned());
    ui.open_sheet(ActiveSheet::View);
    ui.open_lightbox("q1".to_owned(), vec![], 0);
    ui.job_run_hold_timeout = std::time::Duration::from_secs(2);
    ui.issue_limit = 200;
    ui.loading = false;
    ui.prefs.done_hours = 72;
    ui.update = super::updater::UpdateState::Checking;
    ui.show_toast("old", Tone::Ok);
    assert_eq!(ui.next_toast_timer().map(|(id, _)| id), Some(1));
    ui.on_reconnect(4);
    assert_eq!((ui.session_id, ui.issue_limit, ui.loading), (4, 80, true));
    assert_eq!((ui.prefs.done_hours, ui.overrides.actor.as_deref()), (72, Some("cli")));
    assert_eq!((ui.job_run_hold_timeout.as_secs(), ui.lightbox_id), (2, 1));
    assert_eq!(ui.next_toast_timer(), None);
    assert_eq!(toast(&ui), Some("old"));
    assert_eq!(ui.update, super::updater::UpdateState::Checking);
    assert_eq!((ui.sheet.as_ref(), ui.known_repos().len()), (None, 0));
    assert_eq!(
        ui.open_sheet(ActiveSheet::View),
        2,
        "a late answer never fits a new sheet"
    );
    assert!(ui.accepts_session(4) && !ui.accepts_session(1));

    let url = "http://host-a:7780";
    let token = OriginToken::bind(url, "t0");
    ui.apply_settings_reconnect(url.to_owned(), String::new(), token.clone(), 5);
    assert_eq!((ui.effective_server_url(), ui.effective_actor()), (url, "cli"));
    assert_eq!(
        (ui.credential.clone(), ui.session_id, toast(&ui)),
        (token.clone(), 5, Some("reconnected"))
    );
    ui.apply_settings_reconnect("http://host-b:7780".to_owned(), "me".to_owned(), token, 6);
    assert_eq!(
        (ui.effective_actor(), &ui.credential, &ui.overrides.actor),
        ("me", &None, &None)
    );
}

#[test]
fn a_pull_question_is_asked_only_for_a_listed_pull_request() {
    let pull = json!({"number": 12, "title": "Fix", "issue": 7});
    let mut ui = desk(&json!({
        "status": {"repos": [{"name": "atlas", "external_prs": [pull]}]},
        "setup": {"repos": [{"repo": "atlas", "gaps": []}, {"repo": "beta", "gaps": []}]}
    }));
    let listed = super::fmt::fleet::pull_rows(&ui.board.snapshot).remove(0);
    let gone = super::fmt::fleet::PullRow {
        number: 13,
        ..listed.clone()
    };
    assert!(ui.lists_pull(&listed) && !ui.lists_pull(&gone));
    let setup = ui.setup_gaps();
    assert_eq!((setup.available, setup.scanned_repos, setup.total), (true, 2, 0));

    ui.confirm_ready = Some(listed);
    ui.confirm_link = Some(("atlas".to_owned(), 7, 12));
    ui.cancel_pull_confirm();
    assert_eq!((ui.confirm_ready, ui.confirm_link), (None, None));
}
