use drover_client::{IssueCreateRequest, QueueAddRequest};
use drover_presentation::run::RunBinding;
use serde_json::{Value, json};

use super::super::DesktopBackend;
use super::backend_bench::{Bench, Server};
use crate::model::updater::{AvailableUpdate, BuildInfo, UpdaterConfig};

struct Command {
    run: fn(&DesktopBackend),
    call: &'static str,
    body: Value,
    reply: Value,
    event: &'static str,
    done: &'static str,
    failed: &'static str,
}

fn check(commands: &[Command]) {
    let mut bench = Bench::open(Server::default());
    for command in commands {
        for (status, want) in [(500, command.failed), (200, command.done)] {
            let refusal = json!({"error": "the disk is full"});
            let body = if status == 200 { &command.reply } else { &refusal };
            bench.server.reply(command.call, status, body.to_string());
            (command.run)(&bench.backend);
            let got = format!("{:?}", bench.reported());
            assert_eq!(got, command.event.replace('%', want), "{} {status}", command.call);
            assert_eq!(
                bench.server.take_calls(),
                [(command.call.to_owned(), command.body.clone())]
            );
        }
    }
}

fn me() -> String {
    "me".to_owned()
}

fn atlas() -> String {
    "atlas".to_owned()
}

#[test]
fn a_queue_command_sends_one_request_and_reports_what_the_server_said() {
    check(&[
        Command {
            run: |backend| backend.queue_add(atlas(), 7, me(), Some(3)),
            call: "POST /queue",
            body: json!({"repo": "atlas", "issue": 7, "actor": "me", "spike": false}),
            reply: json!({"repo": "atlas", "issue": 7, "stage": "queued"}),
            event: r#"QueueAddFinished { repo: "atlas", issue: 7, close_sheet: Some(3), result: % }"#,
            done: r#"Ok("queued atlas#7")"#,
            failed: r#"Err("enqueue failed: the disk is full")"#,
        },
        Command {
            run: |backend| {
                backend.enqueue(QueueAddRequest::backlog(atlas(), 8, me(), true), None);
            },
            call: "POST /queue",
            body: json!({"repo": "atlas", "issue": 8, "actor": "me", "spike": true, "spike_timebox_secs": 1800}),
            reply: json!({"repo": "atlas", "issue": 8, "stage": "queued"}),
            event: r#"QueueAddFinished { repo: "atlas", issue: 8, close_sheet: None, result: % }"#,
            done: r#"Ok("queued atlas#8")"#,
            failed: r#"Err("enqueue failed: the disk is full")"#,
        },
        Command {
            run: |backend| backend.queue_set_parked(atlas(), 7, true, me(), Some(3)),
            call: "POST /queue/atlas/7/park",
            body: json!({"parked": true, "actor": "me"}),
            reply: json!({"ok": true, "parked": true, "changed": true}),
            event: r#"MutationFinished { mutation: Issue("atlas", 7), % }"#,
            done: r#"message: "parked atlas#7", tone: Ok, close_sheet: Some(3)"#,
            failed: r#"message: "park failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
        Command {
            run: |backend| backend.queue_set_parked(atlas(), 7, false, me(), None),
            call: "POST /queue/atlas/7/park",
            body: json!({"parked": false, "actor": "me"}),
            reply: json!({"ok": true, "parked": false, "changed": true}),
            event: r#"MutationFinished { mutation: Issue("atlas", 7), % }"#,
            done: r#"message: "unparked atlas#7", tone: Ok, close_sheet: None"#,
            failed: r#"message: "park failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
        Command {
            run: |backend| backend.queue_set_blockers(atlas(), 7, vec![2, 5], me(), Some(3)),
            call: "POST /queue/atlas/7/blockers",
            body: json!({"blockers": [2, 5], "actor": "me"}),
            reply: json!({"ok": true}),
            event: r#"MutationFinished { mutation: Issue("atlas", 7), % }"#,
            done: r#"message: "updated blockers for atlas#7", tone: Ok, close_sheet: Some(3)"#,
            failed: r#"message: "set blockers failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
        Command {
            run: |backend| backend.queue_remove(atlas(), 7, Some(3)),
            call: "DELETE /queue/atlas/7",
            body: Value::Null,
            reply: json!({"removed": true}),
            event: r#"MutationFinished { mutation: Issue("atlas", 7), % }"#,
            done: r#"message: "removed atlas#7 from queue", tone: Ok, close_sheet: Some(3)"#,
            failed: r#"message: "remove failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
    ]);
}

#[test]
fn a_repo_or_ask_command_sends_one_request_and_reports_what_the_server_said() {
    check(&[
        Command {
            run: |backend| backend.mark_ready(atlas(), 12),
            call: "POST /repos/atlas/pulls/12/ready",
            body: json!({"actor": "ui"}),
            reply: json!({}),
            event: r#"ReadyFinished { repo: "atlas", number: 12, result: % }"#,
            done: "Ok(())",
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.set_repo_paused(atlas(), true, me()),
            call: "POST /repos/atlas/pause",
            body: json!({"paused": true, "actor": "me"}),
            reply: json!({"name": "atlas", "paused": true}),
            event: "MutationFinished { mutation: RepoPause, % }",
            done: r#"message: "paused atlas", tone: Ok, close_sheet: None"#,
            failed: r#"message: "pause/resume failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
        Command {
            run: |backend| backend.set_repo_paused(atlas(), false, me()),
            call: "POST /repos/atlas/pause",
            body: json!({"paused": false, "actor": "me"}),
            reply: json!({"name": "atlas", "paused": false}),
            event: "MutationFinished { mutation: RepoPause, % }",
            done: r#"message: "resumed atlas", tone: Ok, close_sheet: None"#,
            failed: r#"message: "pause/resume failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
        Command {
            run: |backend| backend.answer_ask("q1".to_owned(), "yes".to_owned(), me()),
            call: "POST /asks/q1/answer",
            body: json!({"choice": "yes", "actor": "me"}),
            reply: json!({"id": "q1", "repo": "atlas", "status": "answered", "question": "Ship?", "created_at": 1}),
            event: r#"AskAnswerFinished { ask_id: "q1", result: % }"#,
            done: "Ok(())",
            failed: r#"Err("answer failed: the disk is full")"#,
        },
    ]);
}

#[test]
fn a_new_issue_or_a_drive_sends_one_request_and_reports_what_the_server_said() {
    check(&[
        Command {
            run: |backend| {
                let req = IssueCreateRequest {
                    title: "Fix it".to_owned(),
                    body: "Now".to_owned(),
                    labels: vec!["bug".to_owned()],
                    enqueue: true,
                    actor: Some(me()),
                };
                backend.create_issue(atlas(), req, Some(4));
            },
            call: "POST /repos/atlas/issues",
            body: json!({"title": "Fix it", "body": "Now", "labels": ["bug"], "enqueue": true, "actor": "me"}),
            reply: json!({"number": 31, "title": "Fix it", "state": "open"}),
            event: "IssueCreateFinished { sheet_id: Some(4), result: % }",
            done: r#"Ok("created atlas#31")"#,
            failed: r#"Err("create issue failed: the disk is full")"#,
        },
        Command {
            run: |backend| backend.drive(Some(atlas())),
            call: "POST /drive",
            body: json!({"repo": "atlas"}),
            reply: json!([{"repo": "atlas", "actions": ["a", "b"]}, {"repo": "beta", "actions": ["c"]}]),
            event: "MutationFinished { mutation: Drive, % }",
            done: r#"message: "drive tick done (3 actions)", tone: Ok, close_sheet: None"#,
            failed: r#"message: "drive failed: the disk is full", tone: Bad, close_sheet: None"#,
        },
    ]);
}

#[test]
fn a_read_reports_its_result_to_the_sheet_that_asked() {
    let pull = |number: u64| json!({"number": number, "title": format!("PR {number}"), "state": "open"});
    check(&[
        Command {
            run: |backend| backend.load_lane_tail(5, "lane-1".to_owned(), 140),
            call: "GET /lanes/lane-1/tail?lines=140",
            body: Value::Null,
            reply: json!({"name": "lane-1", "tail": "all green"}),
            event: r#"LaneTailLoaded { sheet_id: 5, name: "lane-1", result: % }"#,
            done: r#"Ok("all green")"#,
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.load_backlog(5, atlas()),
            call: "GET /repos/atlas/issues",
            body: Value::Null,
            reply: json!([]),
            event: r#"BacklogLoaded { sheet_id: 5, repo: "atlas", result: % }"#,
            done: "Ok([])",
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.load_event_pr(5, 40, atlas(), 12),
            call: "GET /repos/atlas/prs?open=false",
            body: Value::Null,
            reply: json!([pull(11), pull(12), pull(13)]),
            event: "EventPrLoaded { sheet_id: 5, seq: 40, result: % }",
            done: r#"Ok(Some(HostPr { number: 12, issue: None, title: "PR 12", body: "", state: "open", head_branch: "", head_sha: "", base_branch: "", mergeable: false, draft: false, url: "" }))"#,
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.load_issue_diff(5, atlas(), 12),
            call: "GET /repos/atlas/prs/12/diff",
            body: Value::Null,
            reply: json!({"number": 12, "diff": "+one"}),
            event: "IssueDiffLoaded { sheet_id: 5, number: 12, result: % }",
            done: r#"Ok("+one")"#,
            failed: r#"Err("the disk is full")"#,
        },
    ]);
}

#[test]
fn a_diff_or_a_picture_reports_its_result_to_the_view_that_asked() {
    check(&[
        Command {
            run: |backend| backend.load_event_diff(5, 40, atlas(), 12),
            call: "GET /repos/atlas/prs/12/diff",
            body: Value::Null,
            reply: json!({"number": 12, "diff": "+one"}),
            event: "EventDiffLoaded { sheet_id: 5, seq: 40, result: % }",
            done: r#"Ok("+one")"#,
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.load_ask_image(5, "q1".to_owned(), "a.png".to_owned()),
            call: "GET /asks/q1/images/a.png",
            body: Value::Null,
            reply: json!(1),
            event: r#"AskImageLoaded { lightbox_id: 5, ask_id: "q1", image_name: "a.png", result: % }"#,
            done: "Ok([49])",
            failed: r#"Err("the disk is full")"#,
        },
        Command {
            run: |backend| backend.load_pet_sheet("/api/v1/pets/fox/sheet?rev=2".to_owned()),
            call: "GET /pets/fox/sheet?rev=2",
            body: Value::Null,
            reply: json!(1),
            event: r#"PetSheetLoaded { sheet: "/api/v1/pets/fox/sheet?rev=2", result: % }"#,
            done: "Ok([49])",
            failed: r#"Err("the disk is full")"#,
        },
    ]);
}

#[test]
fn a_fleet_op_reaches_its_own_endpoint() {
    let op = |call, run, body, event| Command {
        run,
        call,
        body,
        reply: json!({"summary": "2 done"}),
        event,
        done: r#"Run: 2 done", tone: Ok"#,
        failed: r#"Run failed: the disk is full", tone: Bad"#,
    };
    let repo = || json!({"repo": "atlas"});
    check(&[
        op(
            "POST /ops/housekeep",
            |backend| backend.run_fleet_op("housekeep".to_owned(), "Run".to_owned(), None),
            json!({}),
            r#"MutationFinished { mutation: FleetOp("housekeep"), message: "%, close_sheet: None }"#,
        ),
        op(
            "POST /ops/mirror-sync",
            |backend| backend.run_fleet_op("mirror".to_owned(), "Run".to_owned(), Some(atlas())),
            repo(),
            r#"MutationFinished { mutation: FleetOp("mirror"), message: "%, close_sheet: None }"#,
        ),
        op(
            "POST /ops/mirror-watch",
            |backend| backend.run_fleet_op("watch".to_owned(), "Run".to_owned(), Some(atlas())),
            repo(),
            r#"MutationFinished { mutation: FleetOp("watch"), message: "%, close_sheet: None }"#,
        ),
        op(
            "POST /ops/jobs-run",
            |backend| backend.run_fleet_op("run-due".to_owned(), "Run".to_owned(), Some(atlas())),
            repo(),
            r#"MutationFinished { mutation: FleetOp("run-due"), message: "%, close_sheet: None }"#,
        ),
    ]);
}

#[test]
fn moving_an_issue_to_the_top_sends_the_active_order_with_it_first() {
    let server = Server::default();
    let queued = |issue: u64| json!({"repo": "atlas", "issue": issue, "stage": "queued", "position": issue});
    server.json("GET /queue", &json!([queued(1), queued(2), queued(3)]));
    let mut bench = Bench::open(server);
    bench.server.json("POST /queue/atlas/reorder", &json!({"ok": true}));
    let move_top = |bench: &mut Bench, issue| {
        bench.backend.queue_move_top(atlas(), issue, me(), Some(3));
        (format!("{:?}", bench.reported()), bench.server.take_calls())
    };
    let issue_event = |issue: u64, rest: &str| {
        format!(r#"MutationFinished {{ mutation: Issue("atlas", {issue}), message: {rest} }}"#)
    };
    let sent = json!({"order": [3, 1, 2], "actor": "me"});
    assert_eq!(
        move_top(&mut bench, 3),
        (
            issue_event(3, r#""moved atlas#3 to top", tone: Ok, close_sheet: Some(3)"#),
            vec![("POST /queue/atlas/reorder".to_owned(), sent)]
        )
    );
    assert_eq!(
        move_top(&mut bench, 9),
        (
            issue_event(
                9,
                r#""reorder failed: atlas#9 is not actively queued", tone: Bad, close_sheet: None"#
            ),
            vec![]
        )
    );
}

#[test]
fn a_lane_is_stopped_or_killed_only_while_it_is_the_run_you_saw() {
    let server = Server::default();
    let lanes = json!([{"name": "lane-1", "repo": "atlas", "issue": 7, "state": "running", "since": 100}]);
    server.json("GET /lanes", &lanes);
    server.json(
        "POST /lanes/lane-1/stop",
        &json!({"name": "lane-1", "ok": true, "action": "stop"}),
    );
    server.json(
        "POST /lanes/lane-1/kill",
        &json!({"name": "lane-1", "ok": true, "action": "stop"}),
    );
    let mut bench = Bench::open(server);
    let seen: Vec<_> = serde_json::from_value(lanes).unwrap();
    let run = RunBinding::bind(&seen, "lane-1");
    let control = |bench: &mut Bench, kill| {
        bench.backend.lane_control(run.clone(), kill, me(), Some(3));
        (format!("{:?}", bench.reported()), bench.server.take_calls())
    };
    let event = |rest: &str| format!(r#"MutationFinished {{ mutation: Lane("lane-1"), message: {rest} }}"#);
    let sent = |call: &str| vec![(call.to_owned(), json!({"actor": "me"}))];
    assert_eq!(
        control(&mut bench, false),
        (
            event(r#""stopped lane lane-1", tone: Ok, close_sheet: Some(3)"#),
            sent("POST /lanes/lane-1/stop")
        )
    );
    assert_eq!(
        control(&mut bench, true),
        (
            event(r#""killed lane lane-1", tone: Ok, close_sheet: Some(3)"#),
            sent("POST /lanes/lane-1/kill")
        )
    );
    let restarted = json!([{"name": "lane-1", "repo": "atlas", "issue": 7, "state": "running", "since": 200}]);
    bench.server.json("GET /lanes", &restarted);
    assert_eq!(
        control(&mut bench, true),
        (
            event(
                r#""lane control failed: lane-1 changed since you opened it; check the lane and try again", tone: Bad, close_sheet: None"#
            ),
            vec![]
        )
    );
}

#[test]
fn an_update_check_reports_the_site_it_was_given_and_an_install_needs_the_app() {
    let mut bench = Bench::open(Server::default());
    let update = AvailableUpdate {
        tag: "build-1234567".to_owned(),
        target_commitish: None,
        asset_name: "Drover.dmg".to_owned(),
        asset_url: "https://example.com/Drover.dmg".to_owned(),
        sums_url: "https://example.com/SHA256SUMS".to_owned(),
        html_url: "https://example.com/release".to_owned(),
    };
    bench.backend.updater = UpdaterConfig {
        api_base: bench.url.clone(),
        repo: "example/drover".to_owned(),
        current: BuildInfo::current(),
    };
    bench.backend.check_for_updates(false);
    let first_page = "GET /repos/example/drover/releases?per_page=100&page=1";
    assert_eq!(
        format!("{:?}", bench.reported()),
        r#"UpdateStateChanged(Error("GitHub Releases returned HTTP 500 Internal Server Error"))"#
    );
    assert_eq!(bench.server.take_calls(), [(first_page.to_owned(), Value::Null)]);
    bench.server.json(first_page, &json!([]));
    bench.backend.check_for_updates(false);
    assert_eq!(
        format!("{:?}", bench.reported()),
        "UpdateStateChanged(UpToDate { latest_tag: None })"
    );
    bench.backend.install_update(update);
    assert_eq!(
        format!("{:?}", bench.reported()),
        r#"UpdateStateChanged(Error("in-app updates require running Drover.app; install via Homebrew or download the DMG"))"#
    );
}
