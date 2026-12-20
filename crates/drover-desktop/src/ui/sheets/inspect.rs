//! Inspection sheets: Limits & Barn (`#45`/`#64`), Structured Event Drawer (`#56`), Lane Tail (`#48`), and Job Detail (`#58`).

use std::collections::HashSet;

use drover_client::{AccountInfo, AccountSummary, UsageWindow};
use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, FontWeight, div, px};

use crate::model::controller::{ActiveSheet, EventSheetState, LaneTailState};
use crate::model::fmt::board::{
    DiffLineKind, TranscriptLine, classify_diff_lines, diff_stats, event_lane_name, event_pr_number, event_sha,
    lane_state_tone, lane_telemetry_tags, parse_lane_transcript,
};
use crate::model::fmt::ops::{effective_job_status, job_events_for, job_open_issue, job_timing, metric_trend};
use crate::model::fmt::{
    Tone, account_is_signed_out, fmt_age, fmt_cadence, fmt_reset_in, now_unix_secs, pace_left_pct, parse_host_health,
    provider_short, quota_tone, window_left_pct,
};
use crate::model::theme::Palette;

use super::super::DroverApp;
use super::super::style::{bracket_btn, card, empty_line, hsla, limit_bar, pill, section_heading, tone_hsla};

/// Renders the Limits & Barn sheet (`#45`/`#64`): 5h + 7d quota bars, pace markers, reset timers, signed-out disclosure, heavy slots, host/backup health.
pub(crate) fn render_limits_sheet(
    app: &DroverApp,
    signed_out_expanded: &HashSet<String>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let now = now_unix_secs();
    let Some(st) = app.ui.board.snapshot.status.as_ref() else {
        return div().child(empty_line("no status snapshot loaded yet", palette));
    };
    let mut col = div().w_full().flex().flex_col().gap(px(10.0));

    for group in &st.accounts {
        col = col.child(render_provider_card(group, signed_out_expanded, now, palette, cx));
    }
    col = col.child(render_heavy_slots_card(st, palette, cx));
    if let Some(hh) = parse_host_health(st.host.as_ref(), st.backup.as_ref()) {
        col = col.child(render_host_health_card(&hh, now, palette));
    }
    col
}

fn render_provider_card(
    group: &AccountSummary,
    signed_out_expanded: &HashSet<String>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (signed_out, signed_in): (Vec<&AccountInfo>, Vec<&AccountInfo>) =
        group.accounts.iter().partition(|a| account_is_signed_out(a));
    let mut box_div = card(palette, None).flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .flex_row()
            .justify_between()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hsla(palette.fg))
                    .child(provider_short(&group.provider).to_owned()),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(format!("{} signed in", signed_in.len())),
            ),
    );
    for acct in signed_in {
        let is_active = group.active.as_deref() == Some(acct.name.as_str());
        box_div = box_div.child(render_account_row(acct, is_active, now, palette));
    }
    if !signed_out.is_empty() {
        box_div = box_div.child(render_signed_out_disclosure(
            &group.provider,
            &signed_out,
            signed_out_expanded.contains(&group.provider),
            palette,
            cx,
        ));
    }
    box_div
}

fn render_signed_out_disclosure(
    provider: &str,
    signed_out: &[&AccountInfo],
    expanded: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let prov = provider.to_owned();
    let chevron = if expanded { "▾" } else { "▸" };
    let mut col = div().flex().flex_col().gap(px(4.0)).child(
        div()
            .id(format!("lim-so-{prov}"))
            .cursor_pointer()
            .text_size(px(11.0))
            .text_color(hsla(palette.mute))
            .child(format!("{chevron} signed out ({})", signed_out.len()))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ActiveSheet::Limits { signed_out_expanded }) = &mut this.ui.sheet
                    && !signed_out_expanded.remove(&prov)
                {
                    signed_out_expanded.insert(prov.clone());
                }
                cx.notify();
            })),
    );
    if expanded {
        for acct in signed_out {
            col = col.child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(format!("• {} ({})", acct.name, acct.state)),
            );
        }
    }
    col
}

fn render_account_row(acct: &AccountInfo, is_active: bool, now: i64, palette: &Palette) -> Div {
    let mut header = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0)).child(
        div()
            .text_size(px(12.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.fg))
            .child(acct.name.clone()),
    );
    if is_active {
        header = header.child(pill("active", hsla(palette.ok)));
    }
    if acct.runs > 0 {
        header = header.child(pill(format!("{} runs", acct.runs), hsla(palette.mute)));
    }
    if acct.ending {
        header = header.child(pill("ending", hsla(palette.warn)));
    }
    let now_u64 = u64::try_from(now.max(0)).unwrap_or(0);
    if let Some(until) = acct.limited_until.filter(|&ts| ts > now_u64) {
        let rem = fmt_reset_in(Some(until), now).unwrap_or_else(|| "rate-limited".to_owned());
        header = header.child(pill(rem, hsla(palette.bad)));
    }

    let mut col = div().flex().flex_col().gap(px(4.0)).child(header);
    for win in &acct.windows {
        col = col.child(render_usage_window(win, now, palette));
    }
    col
}

fn render_usage_window(win: &UsageWindow, now: i64, palette: &Palette) -> Div {
    let left = window_left_pct(win);
    let pace = pace_left_pct(win, now);
    let reset = fmt_reset_in(win.resets_at, now).unwrap_or_default();
    let tone = quota_tone(left);
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_size(px(11.0))
                .child(
                    div()
                        .text_color(tone_hsla(palette, tone))
                        .child(format!("{} · {left}% left", win.label)),
                )
                .child(div().text_color(hsla(palette.mute)).child(reset)),
        )
        .child(limit_bar(left, pace, palette))
}

fn render_heavy_slots_card(st: &drover_client::StatusSnapshot, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let max = st.heavy.max.max(st.heavy_cap);
    let active = st.heavy.active.max(st.heavy_in_flight);
    let mut box_div = card(palette, None).flex().flex_col().gap(px(6.0)).child(
        div()
            .text_size(px(12.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.fg))
            .child(format!("heavy slots · {active}/{max}")),
    );
    if st.heavy.holders.is_empty() {
        return box_div.child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child("all heavy slots idle"),
        );
    }
    for (idx, h) in st.heavy.holders.iter().enumerate() {
        let lane = h.lane.clone();
        box_div = box_div.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(div().text_size(px(11.0)).text_color(hsla(palette.fg)).child(format!(
                    "slot {} · {} ({}/{})",
                    idx + 1,
                    h.lane,
                    h.repo,
                    h.role
                )))
                .child(
                    bracket_btn(
                        format!("heavy-lane-{idx}"),
                        "tail",
                        palette,
                        false,
                        Some(Tone::Cyan),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_lane_tail(lane.clone(), cx);
                    })),
                ),
        );
    }
    box_div
}

fn render_host_health_card(hh: &crate::model::fmt::HostHealth, now: i64, palette: &Palette) -> Div {
    let mut box_div = card(palette, hh.backup.as_ref().map(|b| b.tone))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(if hh.name.is_empty() {
                    "host & backup".to_owned()
                } else {
                    format!("host · {}", hh.name)
                }),
        );
    if let Some(bk) = &hh.backup {
        let age = bk.last_at.map_or_else(String::new, |ts| fmt_age(ts, now));
        let line = if !bk.error.is_empty() {
            format!("backup {}: {}", bk.state, bk.error)
        } else if !age.is_empty() {
            format!("backup {} ({age} ago)", bk.state)
        } else {
            format!("backup {}", bk.state)
        };
        box_div = box_div.child(
            div()
                .text_size(px(11.0))
                .text_color(tone_hsla(palette, bk.tone))
                .child(line),
        );
    }
    for (k, v) in &hh.facts {
        box_div = box_div.child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(format!("{k}: {v}")),
        );
    }
    box_div
}

/// Renders the Structured Event Drawer (`#56`: metadata, copy SHA, jump-to-lane, inline PR summary, collapsible syntax-colored diff, collapsed raw JSON).
pub(crate) fn render_event_sheet(state: &EventSheetState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ev = &state.event;
    let now = now_unix_secs();
    let mut col = div().w_full().flex().flex_col().gap(px(8.0));

    col = col.child(render_event_meta_and_actions(ev, now, palette, cx));
    col = col.child(render_event_structured_fields(ev, palette));
    if let Some(pr_num) = event_pr_number(ev) {
        col = col.child(render_event_pr_section(state, pr_num, palette, cx));
    }
    col.child(render_event_raw_json(state, palette, cx))
}

fn render_event_meta_and_actions(
    ev: &drover_client::EventRecord,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let age = fmt_age(ev.ts, now);
    let mut actions = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(pill(ev.kind.clone(), hsla(palette.accent)))
        .child(pill(ev.repo.clone(), hsla(palette.cyan)))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(format!("#{} · {age}", ev.seq)),
        );

    if let Some(issue) = ev.issue {
        let repo = ev.repo.clone();
        actions = actions.child(
            bracket_btn(
                "ev-open-iss",
                format!("issue #{issue}"),
                palette,
                false,
                Some(Tone::Ok),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_issue_detail(&repo, issue, cx);
            })),
        );
    }
    append_event_sha_and_lane_buttons(actions, ev, palette, cx)
}

fn append_event_sha_and_lane_buttons(
    mut actions: Div,
    ev: &drover_client::EventRecord,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if let Some(sha) = event_sha(ev) {
        let full = sha.to_owned();
        let short: String = sha.chars().take(8).collect();
        actions = actions.child(
            bracket_btn(
                "ev-copy-sha",
                format!("copy {short}"),
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                this.ui.show_toast(format!("copied {full}"), Tone::Ok);
                cx.notify();
            })),
        );
    }
    if let Some(lane) = event_lane_name(ev) {
        let lane_owned = lane.to_owned();
        actions = actions.child(
            bracket_btn(
                "ev-jump-lane",
                format!("lane: {lane}"),
                palette,
                false,
                Some(Tone::Purple),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_lane_tail(lane_owned.clone(), cx);
            })),
        );
    }
    actions
}

fn render_event_structured_fields(ev: &drover_client::EventRecord, palette: &Palette) -> Div {
    let Some(obj) = ev.data.as_object() else {
        return div();
    };
    if obj.is_empty() {
        return div();
    }
    let mut box_div = card(palette, None).flex().flex_col().gap(px(4.0));
    for (k, v) in obj {
        let val = match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        box_div = box_div.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .text_size(px(11.0))
                .child(div().text_color(hsla(palette.mute)).child(format!("{k}:")))
                .child(div().flex_1().text_color(hsla(palette.fg)).child(val)),
        );
    }
    box_div
}

fn render_event_pr_section(
    state: &EventSheetState,
    pr_num: u64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let seq = state.event.seq;
    let repo = state.event.repo.clone();
    let label = if state.diff_expanded {
        "hide diff"
    } else {
        "show unified diff"
    };
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_heading(format!("PR #{pr_num}"), Tone::Purple, palette))
        .child(render_event_pr_summary(state, palette))
        .child(
            bracket_btn(
                "ev-diff-toggle",
                label,
                palette,
                state.diff_expanded,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let load_sheet_id = if let Some(ActiveSheet::Event(ev_st)) = &mut this.ui.sheet {
                    ev_st.diff_expanded = !ev_st.diff_expanded;
                    let load = ev_st.diff_expanded && ev_st.diff.is_none() && !ev_st.diff_loading;
                    if load {
                        ev_st.diff_loading = true;
                        this.ui.current_sheet_id()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(sheet_id) = load_sheet_id {
                    this.backend.load_event_diff(sheet_id, seq, repo.clone(), pr_num);
                }
                cx.notify();
            })),
        );
    if state.diff_expanded {
        col = col.child(render_diff_viewer(state, palette));
    }
    col
}

fn render_event_pr_summary(state: &EventSheetState, palette: &Palette) -> Div {
    if state.pr_loading {
        return div()
            .text_size(px(11.0))
            .text_color(hsla(palette.mute))
            .child("loading PR summary…");
    }
    if let Some(pr) = &state.pr {
        return card(palette, None)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hsla(palette.fg))
                    .child(pr.title.clone()),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(format!("{} · {} → {}", pr.state, pr.head_branch, pr.base_branch)),
            );
    }
    if let Some(err) = &state.pr_error {
        return div()
            .text_size(px(11.0))
            .text_color(hsla(palette.bad))
            .child(err.clone());
    }
    div()
}

fn render_diff_viewer(state: &EventSheetState, palette: &Palette) -> Div {
    if state.diff_loading {
        return div()
            .text_size(px(11.0))
            .text_color(hsla(palette.mute))
            .child("loading diff…");
    }
    if let Some(err) = &state.diff_error {
        return div()
            .text_size(px(11.0))
            .text_color(hsla(palette.bad))
            .child(err.clone());
    }
    let Some(diff) = &state.diff else {
        return div()
            .text_size(px(11.0))
            .text_color(hsla(palette.mute))
            .child("empty diff");
    };
    let summary = diff_stats(diff);
    let mut box_div = card(palette, None).flex().flex_col().gap(px(2.0)).child(
        div()
            .pb(px(4.0))
            .text_size(px(11.0))
            .text_color(hsla(palette.mute))
            .child(format!(
                "{} files · +{} -{}",
                summary.files, summary.additions, summary.deletions
            )),
    );
    for (kind, line) in classify_diff_lines(diff).into_iter().take(240) {
        let color = match kind {
            DiffLineKind::File => hsla(palette.accent),
            DiffLineKind::Hunk => hsla(palette.cyan),
            DiffLineKind::Add => hsla(palette.ok),
            DiffLineKind::Del => hsla(palette.bad),
            DiffLineKind::Meta => hsla(palette.purple),
            DiffLineKind::Context => hsla(palette.fg),
        };
        box_div = box_div.child(div().text_size(px(11.0)).text_color(color).child(line.to_owned()));
    }
    box_div
}

fn render_event_raw_json(state: &EventSheetState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut col = div().flex().flex_col().gap(px(6.0)).child(
        bracket_btn(
            "ev-raw-json",
            if state.raw_json_expanded {
                "hide raw JSON"
            } else {
                "raw JSON"
            },
            palette,
            state.raw_json_expanded,
            Some(Tone::Muted),
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(ActiveSheet::Event(ev_st)) = &mut this.ui.sheet {
                ev_st.raw_json_expanded = !ev_st.raw_json_expanded;
            }
            cx.notify();
        })),
    );
    if state.raw_json_expanded {
        let pretty = serde_json::to_string_pretty(&state.event).unwrap_or_default();
        col = col.child(
            card(palette, None)
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(pretty),
        );
    }
    col
}

/// Renders the Lane Detail & Live Log Tail sheet (`#48`: telemetry, `[view issue]`, `[refresh]`, `[stop]`, 2-step `[kill]`, structured transcript).
pub(crate) fn render_lane_tail_sheet(
    app: &DroverApp,
    state: &LaneTailState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let lane = app.ui.board.snapshot.lanes.iter().find(|l| l.name == state.name);
    let q = lane
        .and_then(|l| l.repo.as_deref().zip(l.issue))
        .and_then(|(r, n)| app.ui.find_queue_entry(r, n));
    let now = now_unix_secs();

    let mut col = div().w_full().flex().flex_col().gap(px(8.0));
    if let Some(l) = lane {
        let mut tags_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(pill(l.state.clone(), tone_hsla(palette, lane_state_tone(&l.state))));
        for t in lane_telemetry_tags(l, q, now) {
            tags_row = tags_row.child(pill(t, hsla(palette.mute)));
        }
        col = col.child(tags_row);
    }

    let lane_busy = app.ui.is_lane_action_busy(&state.name);
    col = col.child(render_lane_controls(state, lane, lane_busy, palette, cx));
    col.child(render_lane_transcript_card(state, palette))
}

fn render_lane_controls(
    state: &LaneTailState,
    lane: Option<&drover_client::LaneInfo>,
    lane_busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let name_ref = state.name.clone();
    let is_live = lane.is_some_and(drover_client::LaneInfo::is_live);

    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    if let Some((repo, issue)) = lane.and_then(|l| l.repo.clone().zip(l.issue)) {
        row = row.child(
            bracket_btn(
                "lt-view-iss",
                format!("issue {repo}#{issue}"),
                palette,
                false,
                Some(Tone::Accent),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_issue_detail(&repo, issue, cx);
            })),
        );
    }
    row = row.child(
        bracket_btn("lt-refresh", "refresh tail", palette, false, None, state.loading).on_click(cx.listener(
            move |this, _, _, cx| {
                let load_sheet_id = if let Some(ActiveSheet::LaneTail(lt)) = &mut this.ui.sheet
                    && !lt.loading
                {
                    lt.loading = true;
                    this.ui.current_sheet_id()
                } else {
                    None
                };
                if let Some(sheet_id) = load_sheet_id {
                    this.backend.load_lane_tail(sheet_id, name_ref.clone());
                    cx.notify();
                }
            },
        )),
    );
    if is_live {
        row = row.child(render_lane_live_controls(state, lane_busy, palette, cx));
    }
    row
}

fn render_lane_live_controls(state: &LaneTailState, busy: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let name_stop = state.name.clone();
    let name_kill = state.name.clone();
    let mut row = div().flex().flex_row().items_center().gap(px(6.0)).child(
        bracket_btn("lt-stop", "stop", palette, false, Some(Tone::Warn), busy).on_click(cx.listener(
            move |this, _, _, cx| {
                if !busy && this.ui.begin_lane_action(&name_stop) {
                    let actor = this.ui.effective_actor().to_owned();
                    let sheet_id = this.ui.current_sheet_id();
                    this.backend.lane_control(name_stop.clone(), false, actor, sheet_id);
                    cx.notify();
                }
            },
        )),
    );
    if state.kill_confirm {
        row = row
            .child(
                bracket_btn("lt-kill-yes", "confirm kill", palette, false, Some(Tone::Bad), busy).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if !busy && this.ui.begin_lane_action(&name_kill) {
                            let actor = this.ui.effective_actor().to_owned();
                            let sheet_id = this.ui.current_sheet_id();
                            this.backend.lane_control(name_kill.clone(), true, actor, sheet_id);
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                bracket_btn("lt-kill-no", "cancel", palette, false, Some(Tone::Muted), busy).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !busy && let Some(ActiveSheet::LaneTail(lt)) = &mut this.ui.sheet {
                            lt.kill_confirm = false;
                        }
                        cx.notify();
                    },
                )),
            );
    } else {
        row = row.child(
            bracket_btn("lt-kill", "kill", palette, false, Some(Tone::Bad), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !busy && let Some(ActiveSheet::LaneTail(lt)) = &mut this.ui.sheet {
                        lt.kill_confirm = true;
                    }
                    cx.notify();
                },
            )),
        );
    }
    row
}

fn render_lane_transcript_card(state: &LaneTailState, palette: &Palette) -> Div {
    if state.loading {
        return card(palette, None).child(empty_line("loading lane log tail…", palette));
    }
    if let Some(err) = &state.error {
        return card(palette, Some(Tone::Bad))
            .text_size(px(12.0))
            .text_color(hsla(palette.bad))
            .child(err.clone());
    }
    let Some(tail) = &state.tail else {
        return card(palette, None).child(empty_line("no log output yet", palette));
    };
    let mut box_div = card(palette, None).flex().flex_col().gap(px(2.0));
    for line in parse_lane_transcript(tail) {
        box_div = match line {
            TranscriptLine::Tool { title, status } => {
                let tone = match status.as_str() {
                    "completed" => Tone::Ok,
                    "failed" => Tone::Bad,
                    _ => Tone::Cyan,
                };
                box_div.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(pill("tool", tone_hsla(palette, tone)))
                        .child(div().text_size(px(11.0)).text_color(hsla(palette.fg)).child(title))
                        .when(!status.is_empty(), |r| {
                            r.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(tone_hsla(palette, tone))
                                    .child(status),
                            )
                        }),
                )
            }
            TranscriptLine::Heading(h) => box_div.child(
                div()
                    .pt(px(4.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hsla(palette.accent))
                    .child(h),
            ),
            TranscriptLine::Code(c) => box_div.child(
                div()
                    .pl(px(8.0))
                    .text_size(px(11.0))
                    .text_color(hsla(palette.cyan))
                    .child(c),
            ),
            TranscriptLine::Text(t) => box_div.child(div().text_size(px(11.0)).text_color(hsla(palette.fg)).child(t)),
        };
    }
    box_div
}

/// Renders the Job Detail sheet (`#58`: status, timing, active lane jump, ratchet metrics table, recent `job-<name>` events, `[run now]`).
pub(crate) fn render_job_detail_sheet(
    app: &DroverApp,
    repo: &str,
    job_name: &str,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let Some(job) = app.ui.find_job(repo, job_name) else {
        return div().child(empty_line("job not found in current snapshot", palette));
    };
    let now = now_unix_secs();
    let eff = effective_job_status(job, &app.ui.board.snapshot.lanes, &app.ui.job_running);
    let timing = job_timing(job, now, eff.is_running);

    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_job_detail_actions(repo, job_name, job, &eff, palette, cx))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(format!("{} · {}", timing.last_text, timing.next_text)),
        );

    if !job.metrics.is_empty() {
        col = col
            .child(section_heading("ratchet metrics", Tone::Purple, palette))
            .child(render_job_metrics_table(&job.metrics, palette));
    }

    let recent = job_events_for(&app.ui.board.snapshot.events, repo, job_name);
    col.child(section_heading(
        format!("recent runs ({})", recent.len()),
        Tone::Muted,
        palette,
    ))
    .child(render_job_recent_runs(&recent, now, palette, cx))
}

fn render_job_detail_actions(
    repo: &str,
    job_name: &str,
    job: &drover_client::JobInfo,
    eff: &crate::model::fmt::ops::EffectiveJobStatus,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let cadence = fmt_cadence(job.interval_secs);
    let r_run = repo.to_owned();
    let j_run = job_name.to_owned();
    let actions = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(pill(eff.status, tone_hsla(palette, eff.tone)))
        .when(!cadence.is_empty(), |r| r.child(pill(cadence, hsla(palette.mute))))
        .child({
            let is_running = eff.is_running;
            bracket_btn(
                "jd-run",
                if is_running { "running" } else { "run now" },
                palette,
                false,
                Some(Tone::Ok),
                is_running,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !is_running && this.ui.begin_job_run(&r_run, &j_run) {
                    this.backend.run_job(r_run.clone(), j_run.clone());
                    cx.notify();
                }
            }))
        });
    append_job_jump_buttons(actions, repo, job, eff.active_lane.as_deref(), palette, cx)
}

fn append_job_jump_buttons(
    mut actions: Div,
    repo: &str,
    job: &drover_client::JobInfo,
    active_lane: Option<&str>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if let Some(lane) = active_lane {
        let lane_owned = lane.to_owned();
        actions = actions.child(
            bracket_btn(
                "jd-lane",
                format!("lane: {lane}"),
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_lane_tail(lane_owned.clone(), cx);
            })),
        );
    }
    if let Some(oi) = job_open_issue(job) {
        let r_iss = repo.to_owned();
        let n = oi.number;
        actions = actions.child(
            bracket_btn(
                "jd-issue",
                format!("open issue #{n}"),
                palette,
                false,
                Some(Tone::Warn),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_issue_detail(&r_iss, n, cx);
            })),
        );
    }
    actions
}

fn render_job_metrics_table(metrics: &[drover_client::JobMetric], palette: &Palette) -> Div {
    let mut table = card(palette, None).flex().flex_col().gap(px(4.0));
    for m in metrics {
        let tr = metric_trend(m);
        let prev = if tr.prev_text.is_empty() {
            String::new()
        } else {
            format!(" (prev {})", tr.prev_text)
        };
        table = table.child(
            div()
                .text_size(px(11.0))
                .text_color(tone_hsla(palette, tr.tone))
                .child(format!("{}{prev}", tr.label)),
        );
    }
    table
}

fn render_job_recent_runs(
    recent: &[&drover_client::EventRecord],
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if recent.is_empty() {
        return div().child(empty_line("no recent run events loaded", palette));
    }
    let mut col = div().flex().flex_col();
    for ev in recent.iter().take(10) {
        let ev_click = (*ev).clone();
        col = col.child(
            div()
                .id(format!("jd-ev-{}", ev.seq))
                .py(px(4.0))
                .border_b_1()
                .border_color(hsla(palette.line))
                .cursor_pointer()
                .text_size(px(11.0))
                .text_color(hsla(palette.fg))
                .child(format!("#{} · {} · {}", ev.seq, ev.kind, fmt_age(ev.ts, now)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_event_sheet(ev_click.clone(), cx);
                })),
        );
    }
    col
}
