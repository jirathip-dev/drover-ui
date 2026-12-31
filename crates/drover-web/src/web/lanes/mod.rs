use super::{
    App, Badge, BoardSnapshot, ForgeItem, Icon, Sheet, Tone, activity, api, badge, clipboard, confirm, contains, empty,
    every, fleet, fmt, forge_url, icon, link, model, pressed, pull_tag, rich, rows_or, section, spawn_local, state_end,
    state_word, tone,
};
use drover_client::LaneInfo;
use drover_presentation::row_pets;
use drover_presentation::run::{RunBinding, TailFollow};
use drover_presentation::testing::{self, TestRow};
use fmt::board::LaneGroup;
use leptos::prelude::*;

use super::pets::{Motion, motion, row_pet};
fn metadata(row: &fleet::LaneRow, url: &str, expanded: bool) -> AnyView {
    let parts = row
        .details
        .iter()
        .filter(|field| expanded || !field.detail_only)
        .map(|field| {
            let label = if expanded { field.full_text() } else { &field.label };
            let tip = field.full.clone().filter(|_| !expanded);
            let glyph = field.icon;
            let pr = glyph == Some(Icon::Pull);
            if let Some(spoken) = &field.spoken {
                return badge(Badge {
                    caption: String::new(),
                    label: field.label.clone(),
                    icon: glyph,
                    spoken: spoken.clone(),
                });
            }
            let mark = glyph.filter(|_| expanded || !field.agent);
            let secondary = glyph.is_none() && field.tone == fmt::Tone::Muted;
            let item = if pr && !url.is_empty() {
                link(label, url)
            } else {
                label.to_owned().into_any()
            };
            view! {<span class=tone(field.tone) class:secondary=secondary title=tip>{mark.map(icon)}{item}</span>}
                .into_any()
        })
        .collect_view();
    let word = if expanded { None } else { state_word(&row.signal) };
    view! {<div class="meta">{word}{parts}</div>}.into_any()
}
fn row(a: App, s: &BoardSnapshot, l: &LaneInfo, r: fleet::LaneRow, motion: Motion) -> AnyView {
    let name = l.name.clone();
    let pet = row_pets::lane(s, l, &r);
    let meta = metadata(&r, "", false);
    let age = l.since.map_or_else(String::new, |t| fmt::fmt_age(t, s.fetched_at));
    view!{
        <button class="item lane" on:click=move|_|a.show(Sheet::Lane(name.clone()))>
            {row_pet(a,motion,pet)}
            <div class="grow"><div class="headline" title=r.title.clone()><strong>{r.reference}</strong>" "{r.title.clone()}</div>{meta}
                {r.reason.map(|text|view!{<div class=format!("reason {}",tone(r.tone))>{text}</div>})}</div>
            {state_end(r.signal,r.moving.then_some(r.phase),age)}
        </button>
    }.into_any()
}
fn test_row(a: App, s: &BoardSnapshot, t: TestRow, motion: Motion) -> AnyView {
    let age = fmt::fmt_age(t.since, s.fetched_at);
    let sheet = Sheet::Issue(t.repo, t.issue);
    let title = (t.title != t.reference).then(|| format!(" {}", t.title));
    view! {
        <button class="item compact-row test" title=t.title on:click=move|_|a.show(sheet.clone())>
            {row_pet(a,motion,Some(t.pet))}
            <div class="grow"><div class="headline"><strong>{t.reference}</strong>{title}</div>
                <div class="meta">{t.pr.map(pull_tag)}{t.machine.map(badge)}</div></div>
            {state_end(t.signal,a.recent().then_some(t.phase),age)}
        </button>
    }
    .into_any()
}
fn testing_section(a: App, s: &BoardSnapshot, motion: Motion) -> Option<AnyView> {
    let view = a.repo_view(s);
    let search = a.query.get();
    let shown = |t: &TestRow| view.shows(&t.repo) && contains(&t.search, &search);
    let tests = testing::rows(s).into_iter().filter(shown);
    let rows: Vec<_> = tests.map(|t| test_row(a, s, t, motion)).collect();
    section(view! {<h2>{testing::LABEL}" · "{rows.len()}</h2>}, rows)
}
fn content(a: App, s: &BoardSnapshot, motion: Motion) -> AnyView {
    let view = a.repo_view(s);
    let search = a.query.get();
    let sorted = model::group_lanes(&s.lanes, &s.queue, &s.asks);
    let fresh = a.recent();
    let views = [
        (LaneGroup::Needs, sorted.needs),
        (LaneGroup::Working, sorted.working),
        (LaneGroup::Gate, sorted.gate),
        (LaneGroup::Recent, sorted.recent),
    ]
    .into_iter()
    .flat_map(|(group, lanes)| {
        let rows = lanes
            .into_iter()
            .filter(|l| view.shows(l.repo.as_deref().unwrap_or_default()))
            .filter_map(|l| {
                let r = fleet::lane_row(s, l, fresh);
                let named = [&l.name, &r.title, &r.reference, &l.state];
                let hit = |text: &str| contains(text, &search);
                (named.into_iter().any(|v| hit(v)) || r.details.iter().any(|v| hit(v.full_text())))
                    .then(|| row(a, s, l, r, motion))
            })
            .collect::<Vec<_>>();
        let lanes = section(view! {<h2>{group.label()}" · "{rows.len()}</h2>}, rows);
        let tests = (group == LaneGroup::Working).then(|| testing_section(a, s, motion));
        [lanes, tests.flatten()]
    })
    .flatten()
    .collect::<Vec<_>>();
    if views.is_empty() && view.none_active() {
        return ().into_any();
    }
    rows_or(views, "No matching lanes")
}
pub(super) fn page(a: App) -> impl IntoView {
    let motion = motion(a);
    move || a.read(|s| content(a, s, motion))
}
#[derive(Clone, Copy, Default)]
struct Tail {
    run: StoredValue<RunBinding>,
    tick: StoredValue<TailFollow>,
    text: RwSignal<String>,
    error: RwSignal<String>,
    lines: RwSignal<usize>,
    follow: RwSignal<bool>,
    raw: RwSignal<bool>,
    serial: RwSignal<u64>,
    busy: RwSignal<bool>,
    loaded: RwSignal<bool>,
    scroll: RwSignal<bool>,
}
impl Tail {
    fn new(run: RunBinding) -> Self {
        Self {
            run: StoredValue::new(run),
            lines: RwSignal::new(140),
            follow: RwSignal::new(true),
            ..Self::default()
        }
    }
    fn name(self) -> String {
        self.run.with_value(|r| r.name.clone())
    }
    fn bottom(self) {
        self.scroll.set(true);
        request_animation_frame(move || {
            if self.scroll.is_disposed() {
                return;
            }
            if let Some(el) = document().get_element_by_id("tail") {
                el.set_scroll_top(el.scroll_height());
            }
            self.scroll.set(false);
        });
    }
    fn fetch(self) {
        if self.replaced() {
            return;
        }
        let lines = self.lines.get_untracked();
        let name = self.name();
        let sequence = self.serial.get_untracked().wrapping_add(1);
        self.serial.set(sequence);
        self.busy.set(true);
        spawn_local(async move {
            let result = api().lane_tail(&name, Some(lines)).await;
            if self.serial.try_get_untracked() != Some(sequence) || self.replaced() {
                return;
            }
            self.busy.set(false);
            self.loaded.set(true);
            match result {
                Ok(data) => {
                    self.error.set(String::new());
                    if self.text.with_untracked(|v| *v != data.tail) {
                        self.text.set(data.tail);
                    }
                    if self.follow.get_untracked() {
                        self.bottom();
                    }
                }
                Err(e) => self.error.set(e.to_string()),
            }
        });
    }
    fn halt(self) {
        self.follow.set(false);
        self.serial.update(|n| *n = n.wrapping_add(1));
        self.busy.set(false);
    }
    fn pause(self) {
        if self.follow.get_untracked() {
            self.halt();
        }
    }
    fn live(self, s: &BoardSnapshot) -> bool {
        self.run.with_value(|r| r.controllable(&s.lanes))
    }
    fn active(self, a: App) -> bool {
        a.read_untracked(|s| self.live(s))
    }
    fn due(self, a: App) -> bool {
        let following = self.follow.get_untracked();
        let run = self.run.get_value();
        let tick = |s: &BoardSnapshot| self.tick.try_update_value(|f| f.tick(&run, &s.lanes, following));
        a.read_untracked(tick).unwrap_or(false)
    }
    fn replaced(self) -> bool {
        self.run.try_with_value(RunBinding::replaced).unwrap_or(true)
    }
}
fn controls(a: App, t: Tail) -> impl IntoView {
    view! {<div class="actions tail-tools">
        <div class="segmented">{[("Activity",false),("Raw",true)].into_iter().map(|(label,raw)|
            pressed(label,move||t.raw.get()==raw,move||{t.raw.set(raw);if t.follow.get_untracked(){t.bottom();}})
        ).collect_view()}</div>
        <select aria-label="Tail length" on:change=move|e|{t.lines.set(event_target_value(&e).parse().unwrap_or(140));t.fetch();}>
            <option value="140">"140 lines"</option><option value="300">"300 lines"</option><option value="500">"500 lines"</option>
        </select>
        {pressed(move||if t.follow.get(){"Following"}else{"Follow latest"},move||t.follow.get(),
            move||if t.follow.get_untracked(){t.pause();}else{t.follow.set(true);t.fetch();t.bottom();})}
        <div class="secondary-tools"><button aria-label="Copy raw transcript" on:click=move|_|clipboard(a,&t.text.get_untracked())>{icon(Icon::Copy)}</button>
        <button aria-label="Refresh log" disabled=move||t.busy.get() on:click=move|_|t.fetch()>{icon(Icon::Refresh)}</button></div>
    </div>}
}
fn lane_header(a: App, s: &BoardSnapshot, t: Tail) -> AnyView {
    let name = t.name();
    let Some(lane) = t.run.with_value(|r| r.current(&s.lanes)) else {
        let status = if t.run.with_value(|r| r.replaced_in(&s.lanes)) {
            "Replaced by a newer run"
        } else {
            "No longer active"
        };
        return empty(&format!("{name} · {status}"));
    };
    let r = fleet::lane_row(s, lane, a.recent());
    let repo = lane.repo.as_deref();
    let issue = repo.zip(lane.issue);
    let queued = issue.and_then(|(repo, n)| model::pick_queue_entry(&s.queue, repo, n));
    let pr = repo.zip(fleet::lane_pr(lane, queued));
    let pr = pr.map(|(repo, (n, url))| forge_url(s, ForgeItem::Pull, repo, n, url));
    let issue_url = queued.and_then(|q| q.issue_url.as_deref());
    let issue = issue.map(|(repo, n)| forge_url(s, ForgeItem::Issue, repo, n, issue_url));
    let meta = metadata(&r, pr.as_deref().unwrap_or_default(), true);
    let branch = lane.branch.clone().unwrap_or_default();
    let since = lane.since.map_or_else(String::new, |t| fmt::fmt_age(t, s.fetched_at));
    view!{<div class="between"><strong>{link(r.reference,issue.as_deref().unwrap_or_default())}" "{r.title}</strong><span class=tone(r.tone)>{activity(r.moving)}" "{r.state}" "{since}</span></div>
        {meta}{r.reason.map(|text|view!{<p class=tone(r.tone)>{text}</p>})}
        <div class="meta">{(!branch.is_empty()).then(||view!{<span>{icon(Icon::Branch)}<code>{branch}</code></span>})}<code>{name}</code>
        {(!lane.cwd.is_empty()).then(||view!{<code>{lane.cwd.clone()}</code>})}</div>
    }.into_any()
}
fn stop(a: App, t: Tail, kill: bool) {
    if !a.recent() || !t.active(a) {
        return;
    }
    if let Some(notice) = t.run.with_value(RunBinding::unconfirmed_notice) {
        t.run.update_value(RunBinding::acknowledge);
        t.fetch();
        a.message(&notice, Tone::Muted);
        return;
    }
    let name = t.name();
    let action = if kill { "Kill immediately" } else { "Stop gracefully" };
    if !confirm(&format!("{action} · {name}?")) || !a.recent() || !t.active(a) {
        return;
    }
    let run = t.run.get_value();
    a.action(
        async move { api().lane_control_bound(&run, kill, Some("ui")).await },
        "Lane control requested",
        false,
    );
}
pub(super) fn detail(a: App, name: &str) -> AnyView {
    let t = Tail::new(a.read_untracked(|s| RunBinding::bind(&s.lanes, name)));
    Effect::new(move |_| {
        let known = t.replaced();
        a.read(|s| t.run.update_value(|r| r.observe(&s.lanes)));
        if !known && t.replaced() {
            t.halt();
        }
    });
    t.fetch();
    every(3, move || {
        if !t.busy.get_untracked() && t.due(a) {
            t.fetch();
        }
    });
    view!{
        {move||a.read(|s|lane_header(a,s,t))}
        {controls(a,t)}
        {move||(!t.error.with(String::is_empty)).then(||view!{<p class="bad">{t.error.get()}</p>})}
        <div id="tail" tabindex="0" on:scroll=move|_|{
            if let Some(el)=document().get_element_by_id("tail")&&!t.scroll.get_untracked()&&el.scroll_height()-el.client_height()-el.scroll_top()>32{t.pause();}
        }>
            {move||if !t.loaded.get(){empty("Loading output…")}else if t.text.with(String::is_empty){empty("No output yet")}else if t.raw.get(){view!{<pre>{t.text.get()}</pre>}.into_any()}else{t.text.with(|text|rich::text(a,text,true))}}
        </div>
        {move||a.read(|s|t.live(s)).then(||view!{
            <div class="actions"><button disabled=move||!a.recent() on:click=move|_|stop(a,t,false)>"Stop gracefully"</button>
                <button class="bad" disabled=move||!a.recent() on:click=move|_|stop(a,t,true)>"Kill…"</button></div>
        })}
    }.into_any()
}
