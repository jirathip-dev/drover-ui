use drover_protocol::BoardSnapshot;
use serde_json::{Value, json};

use crate::Tone;
use crate::fleet::Edge;
use crate::rails::*;
use crate::repos::RepoView;
use crate::test_board::{board, with};

fn slot(in_progress: bool, epic: &str, bundle: &str) -> Slot {
    let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
    Slot {
        in_progress,
        epic: named(epic),
        bundle: named(bundle),
    }
}

fn arranged(slots: &[Slot], folded: &str) -> Vec<String> {
    let line = |placed| match placed {
        Placed::Section { title, count } => format!("{title} {count}"),
        Placed::Epic { slug, visible, folded } => {
            format!("epic {slug} {visible}{}", if folded { " folded" } else { "" })
        }
        Placed::Bundle { key, shown, indented } => format!("bundle {key} {shown} {indented}"),
        Placed::Row { index, nest } => format!("{index} {}{}", u8::from(nest.epic), u8::from(nest.bundle)),
    };
    arrange(slots, |slug| slug == folded).into_iter().map(line).collect()
}

#[test]
fn rows_sit_under_their_section_epic_and_bundle() {
    let slots = [
        slot(true, "", ""),
        slot(true, "a", "x"),
        slot(true, "b", ""),
        slot(true, "a", "x"),
        slot(false, "a", ""),
        slot(false, "b", "x"),
        slot(false, "", "y"),
        slot(false, "a", ""),
    ];
    assert_eq!(
        arranged(&slots, ""),
        [
            "In progress 5",
            "0 00",
            "bundle x 3 false",
            "1 01",
            "3 01",
            "5 01",
            "epic b 1",
            "2 10",
            "Queued 3",
            "epic a 2",
            "4 10",
            "7 10",
            "bundle y 1 false",
            "6 01",
        ]
    );
}

#[test]
fn a_bundle_inside_one_epic_is_indented_and_folds_with_it() {
    let slots = [
        slot(false, "a", "x"),
        slot(false, "", ""),
        slot(false, "a", "x"),
        slot(false, "a", ""),
    ];
    let open = [
        "Queued 4",
        "epic a 3",
        "bundle x 2 true",
        "0 11",
        "2 11",
        "3 10",
        "1 00",
    ];
    assert_eq!(arranged(&slots, "b"), open);
    assert_eq!(arranged(&slots, "a"), ["Queued 4", "epic a 3 folded", "1 00"]);
    assert_eq!(arranged(&[], ""), Vec::<String>::new());
}

fn grouped_board() -> BoardSnapshot {
    let member = |issue: u64, pr: u64| json!({ "issue": issue, "pr": pr });
    let batch = json!({ "id": "b1", "state": "waiting", "members": [member(1, 11), member(2, 12)] });
    let checking = |issue: u64| json!({ "repo": "app", "issue": issue, "stage": "checking", "batch": batch });
    let issue = |number: u64, labels: Value| json!({ "repo": "app", "number": number, "title": "t", "labels": labels });
    board(json!({
        "queue": [checking(1), checking(2), { "repo": "app", "issue": 3 }, { "repo": "app", "issue": 4 }],
        "issues": [issue(1, json!(["epic:auth"])), issue(2, json!(["epic:auth"])), issue(3, json!(["epic:auth"]))],
        "closed_epic_issues": [with(issue(9, json!(["epic:auth"])), &json!({ "state": "closed" }))],
    }))
}

fn shown(s: &BoardSnapshot, query: &str, only_queued: bool, group: bool, folded: bool) -> Vec<String> {
    let line = |line: QueueLine| match &line {
        QueueLine::Section(title, count) => format!("{title} {count}"),
        QueueLine::Epic { slug, progress, folded } => format!("epic {slug} {progress} {folded}"),
        QueueLine::Bundle {
            bundle,
            shown,
            indented,
        } => format!("bundle {} {shown} {indented}", bundle.key),
        QueueLine::Issue(_, nest) => format!("{} {}{}", line.key(), u8::from(nest.epic), u8::from(nest.bundle)),
    };
    lines(s, &RepoView::default(), query, only_queued, group, |_| folded)
        .into_iter()
        .map(line)
        .collect()
}

#[test]
fn queue_lines_follow_the_board() {
    let s = grouped_board();
    let queued = ["Queued 2", "epic auth 1/4 merged false", "app#3 10", "app#4 00"];
    let mut all = vec![
        "In progress 2",
        "epic auth 1/4 merged false",
        "bundle app/b1 2 true",
        "app#1 11",
        "app#2 11",
    ];
    all.extend(queued);
    assert_eq!(shown(&s, "", false, true, false), all);
    assert_eq!(shown(&s, "", true, true, false), queued);
    assert_eq!(
        shown(&s, "app#3", false, true, true),
        ["Queued 1", "epic auth 1/4 merged true"]
    );
    let flat = [
        "In progress 2",
        "bundle app/b1 2 false",
        "app#1 01",
        "app#2 01",
        "Queued 2",
        "app#3 00",
        "app#4 00",
    ];
    assert_eq!(shown(&s, "", false, false, false), flat);
    assert_eq!(QueueLine::Section("Queued", 1).key(), "");
}

fn keys(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("app#{n}")).collect()
}

fn edges(pairs: &[(u64, u64)]) -> Vec<Edge> {
    let edge = |&(prerequisite, dependent): &(u64, u64)| Edge {
        repo: "app".to_owned(),
        prerequisite,
        dependent,
    };
    pairs.iter().map(edge).collect()
}

fn drawn(rows: &[RailRow]) -> Vec<String> {
    let mark = |track: &Track| {
        let stroke = match track.stroke {
            Stroke::Through => '|',
            Stroke::Up => '^',
            Stroke::Down => 'v',
            Stroke::Fork => '+',
        };
        format!("{}{stroke}{}", track.x, if track.dim { "." } else { "" })
    };
    rows.iter()
        .map(|row| row.tracks.iter().map(mark).collect::<Vec<_>>().join(" "))
        .collect()
}

const PAIRS: [(u64, u64); 3] = [(0, 2), (0, 4), (1, 3)];

#[test]
fn a_rail_runs_from_its_first_to_its_last_row() {
    let rows = layout(&keys(6), &edges(&PAIRS), None, true);
    assert_eq!(drawn(&rows), ["14v", "14| 21v", "14+ 21|", "14| 21^", "14^", ""]);
    assert!(rows.iter().all(|row| row.width == 36 && !row.focused));
    let flags = |of: fn(&RailRow) -> bool| rows.iter().map(of).collect::<Vec<_>>();
    assert_eq!(flags(RailRow::has_node), [true, true, true, true, true, false]);
    assert_eq!(flags(|row| row.blocked), [false, false, true, true, true, false]);
    let tones: Vec<_> = rows[1].tracks.iter().map(|track| track.tone).collect();
    assert_eq!(tones, [Tone::Cyan, Tone::Purple]);
    let middle = layout(&keys(5), &edges(&[(2, 0), (2, 4)]), None, true);
    assert_eq!(drawn(&middle), ["14v", "14|", "14+", "14|", "14^"]);
    assert_eq!(
        drawn(&layout(&keys(5), &edges(&[(0, 2), (2, 4)]), None, true)),
        ["14v", "14|", "14^ 14v", "14|", "14^"]
    );
}

#[test]
fn a_focused_row_keeps_only_its_own_path_bright() {
    let focused = |key: &str| {
        let rows = layout(&keys(6), &edges(&PAIRS), Some(key), true);
        let at = rows.iter().position(|row| row.focused);
        (at, drawn(&rows))
    };
    let row = |lines: [&str; 6]| lines.map(str::to_owned).to_vec();
    assert_eq!(
        focused("app#0"),
        (Some(0), row(["14v", "14| 21v.", "14+ 21|.", "14| 21^.", "14^", ""]))
    );
    assert_eq!(
        focused("app#2"),
        (Some(2), row(["14v", "14| 21v.", "14+ 21|.", "14|. 21^.", "14^.", ""]))
    );
    assert_eq!(
        focused("app#3"),
        (Some(3), row(["14v.", "14|. 21v", "14+. 21|", "14|. 21^", "14^.", ""]))
    );
    for other in ["app#5", "app#9"] {
        assert_eq!(
            focused(other),
            (None, row(["14v", "14| 21v", "14+ 21|", "14| 21^", "14^", ""]))
        );
    }
    let behind = layout(&keys(5), &edges(&[(3, 0), (3, 1), (3, 4)]), Some("app#1"), true);
    assert_eq!(drawn(&behind), ["14v.", "14+", "14|", "14+", "14^."]);
}

#[test]
fn nothing_is_drawn_without_an_edge_between_two_listed_rows() {
    let blank = vec![RailRow::default(); 3];
    let mut headings = keys(3);
    headings[1] = String::new();
    for (keys, pairs) in [
        (keys(3), vec![]),
        (keys(3), vec![(1, 1)]),
        (keys(3), vec![(0, 9), (9, 0)]),
        (headings, vec![(0, 1)]),
    ] {
        assert_eq!(layout(&keys, &edges(&pairs), None, true), blank);
    }
    let mut other = edges(&[(0, 1)]);
    other[0].repo = "web".to_owned();
    assert_eq!(layout(&keys(3), &other, None, true), blank);
    let twice = [keys(2), keys(2)].concat();
    assert_eq!(
        drawn(&layout(&twice, &edges(&[(0, 1)]), None, true)),
        ["14v", "14^", "", ""]
    );
}

fn nested(count: u64) -> Vec<(u64, u64)> {
    (0..count).map(|n| (n, 2 * count - 1 - n)).collect()
}

fn columns(count: u64, focus: Option<&str>, compact: bool) -> (Vec<u16>, u16) {
    let size = usize::try_from(2 * count).unwrap();
    let rows = layout(&keys(size), &edges(&nested(count)), focus, compact);
    assert!(rows.iter().all(RailRow::has_node));
    let middle = &rows[size / 2 - 1];
    (middle.tracks.iter().map(|track| track.x).collect(), middle.width)
}

#[test]
fn columns_share_the_gutter_and_the_rest_are_left_out() {
    let evenly =
        |count: u16, from: u16, spread: u16| (0..count).map(|c| from + c * spread / (count - 1)).collect::<Vec<_>>();
    assert_eq!(columns(4, None, true), (evenly(4, 14, 21), 43));
    assert_eq!(columns(5, None, true), (evenly(5, 14, 28), 50));
    assert_eq!(columns(9, None, true), (evenly(9, 14, 28), 50));
    assert_eq!(columns(15, None, true), (evenly(15, 14, 28), 50));
    assert_eq!(columns(18, None, true), (evenly(15, 14, 28), 50));
    assert_eq!(columns(3, None, false), (evenly(3, 17, 20), 45));
    assert_eq!(columns(12, None, false), (evenly(12, 17, 110), 135));
    assert_eq!(columns(56, None, false), (evenly(56, 17, 110), 135));
    assert_eq!(columns(57, None, false), (evenly(56, 17, 110), 135));
    let tones: Vec<_> = layout(&keys(10), &edges(&nested(5)), None, true)[4]
        .tracks
        .iter()
        .map(|track| track.tone)
        .collect();
    assert_eq!(tones, [Tone::Cyan, Tone::Purple, Tone::Blue, Tone::Accent, Tone::Cyan]);
}

#[test]
fn a_focused_row_past_the_gutter_takes_the_first_column() {
    let bright = |focus: &str| {
        let rows = layout(&keys(34), &edges(&nested(17)), Some(focus), true);
        let at = rows.iter().position(|row| row.focused).unwrap();
        rows[at]
            .tracks
            .iter()
            .filter(|track| !track.dim)
            .map(|track| track.x)
            .collect::<Vec<_>>()
    };
    assert_eq!(bright("app#15"), [14]);
    assert_eq!(bright("app#16"), [14]);
    assert_eq!(bright("app#14"), [42]);
    assert_eq!(bright("app#3"), [20]);
}
