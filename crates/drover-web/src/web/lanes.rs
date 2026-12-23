use super::{
    App, BoardSnapshot, Duration, ForgeItem, Icon, Sheet, activity, api, clipboard, confirm, contains, empty, fleet,
    fmt, forge_url, icon, link, model, rich, selected, spawn_local, tone,
};
use drover_client::LaneInfo;
use drover_client::presentation::run::{RunBinding, TailFollow};
use fmt::board::LaneGroup;
use leptos::prelude::*;
fn metadata(row: &fleet::LaneRow, url: &str, expanded: bool) -> AnyView {
    let parts = row
        .details
        .iter()
        .filter(|field| expanded || !field.detail_only)
        .map(|field| {
            let label = &field.label;
            let glyph = field.icon;
            let pr = glyph == Some(Icon::Pull);
            let secondary = glyph.is_none() && field.tone == fmt::Tone::Muted;
            let item = if pr && !url.is_empty() {
                link(label, url)
            } else {
                label.clone().into_any()
            };
            view! {<span class=tone(field.tone) class:secondary=secondary>{glyph.map(icon)}{item}</span>}
        })
        .collect_view();
    view! {<div class="meta">{parts}</div>}.into_any()
}
fn row(a: App, s: &BoardSnapshot, l: &LaneInfo, fresh: bool) -> AnyView {
    let r = fleet::lane_row(s, l, fresh);
    let name = l.name.clone();
    let meta = metadata(&r, "", false);
    let age = l
        .since
        .map_or_else(|| "—".to_owned(), |t| fmt::fmt_age(t, s.fetched_at));
    view!{
        <button class="item lane" on:click=move|_|a.show(Sheet::Lane(name.clone()))>
            <span class=format!("{} {}",tone(if r.moving{r.phase.tone}else{r.tone}),super::rhythm(r.phase))
                style:--cycle=format!("{}ms",r.phase.cycle_ms)>{activity(r.moving)}</span>
            <div class="grow"><div class="headline" title=r.title.clone()><strong>{r.reference}</strong>" "{r.title.clone()}</div>{meta}
                {r.reason.map(|text|view!{<div class="reason warn">{text}</div>})}</div>
            <div class="end">{(!r.moving).then(||view!{<small class=tone(r.tone)>{r.state}</small>})}<small>{age}</small></div>
        </button>
    }.into_any()
}
fn content(a: App, s: &BoardSnapshot) -> AnyView {
    let filter = a.repo.get();
    let search = a.query.get();
    let sorted = model::group_lanes(&s.lanes, &s.queue, &s.asks);
    let fresh = a.recent();
    let mut views = vec![];
    for (group, lanes) in [
        (LaneGroup::Needs, sorted.needs),
        (LaneGroup::Working, sorted.working),
        (LaneGroup::Gate, sorted.gate),
        (LaneGroup::Recent, sorted.recent),
    ] {
        let rows = lanes
            .into_iter()
            .filter(|l| filter.is_empty() || l.repo.as_ref() == Some(&filter))
            .filter(|l| {
                let r = fleet::lane_row(s, l, fresh);
                contains(&l.name, &search)
                    || contains(&r.title, &search)
                    || contains(&r.reference, &search)
                    || contains(&l.state, &search)
                    || r.details.iter().any(|v| contains(&v.label, &search))
            })
            .map(|l| row(a, s, l, fresh))
            .collect::<Vec<_>>();
        let count = rows.len();
        if count > 0 {
            views.push(view! {<section><h2>{group.label()}" · "{count}</h2>{rows}</section>}.into_any());
        }
    }
    if views.is_empty() {
        return empty("No matching lanes");
    }
    views.into_any()
}
pub(super) fn page(a: App) -> impl IntoView {
    move || a.read(|s| content(a, s))
}
#[derive(Clone, Copy)]
struct Tail {
    name: StoredValue<String>,
    run: StoredValue<RunBinding>,
    tick: StoredValue<TailFollow>,
    gone: RwSignal<bool>,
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
    fn new(name: String, run: RunBinding) -> Self {
        Self {
            name: StoredValue::new(name),
            run: StoredValue::new(run),
            tick: StoredValue::new(TailFollow::default()),
            gone: RwSignal::new(false),
            text: RwSignal::new(String::new()),
            error: RwSignal::new(String::new()),
            lines: RwSignal::new(140),
            follow: RwSignal::new(true),
            raw: RwSignal::new(false),
            serial: RwSignal::new(0),
            busy: RwSignal::new(false),
            loaded: RwSignal::new(false),
            scroll: RwSignal::new(false),
        }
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
        let name = self.name.get_value();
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
    fn pause(self) {
        if self.follow.get_untracked() {
            self.follow.set(false);
            self.serial.update(|n| *n = n.wrapping_add(1));
            self.busy.set(false);
        }
    }
    fn live(self, s: &BoardSnapshot) -> bool {
        self.run.with_value(|r| r.controllable(&s.lanes))
    }
    fn active(self, a: App) -> bool {
        a.board.with_untracked(|b| self.live(&b.snapshot))
    }
    fn due(self, a: App) -> bool {
        let following = self.follow.get_untracked();
        a.board.with_untracked(|b| {
            self.run
                .with_value(|r| self.tick.try_update_value(|f| f.tick(r, &b.snapshot.lanes, following)))
                .unwrap_or(false)
        })
    }
    fn replaced(self) -> bool {
        self.gone.try_get_untracked().unwrap_or(true)
    }
    fn invalidate(self) {
        self.gone.set(true);
        self.serial.update(|n| *n = n.wrapping_add(1));
        self.follow.set(false);
        self.busy.set(false);
    }
}
fn controls(a: App, t: Tail) -> impl IntoView {
    view! {<div class="actions tail-tools">
        <div class="segmented">{[("Activity",false),("Raw",true)].into_iter().map(|(label,raw)|view!{
            <button aria-pressed=move||selected(t.raw.get()==raw) on:click=move|_|{t.raw.set(raw);if t.follow.get_untracked(){t.bottom();}}>{label}</button>
        }).collect_view()}</div>
        <select aria-label="Tail length" on:change=move|e|{t.lines.set(event_target_value(&e).parse().unwrap_or(140));t.fetch();}>
            <option value="140">"140 lines"</option><option value="300">"300 lines"</option><option value="500">"500 lines"</option>
        </select>
        <button aria-pressed=move||selected(t.follow.get()) on:click=move|_|if t.follow.get_untracked(){t.pause();}else{t.follow.set(true);t.fetch();t.bottom();}>{move||if t.follow.get(){"Following"}else{"Follow latest"}}</button>
        <div class="secondary-tools"><button aria-label="Copy raw transcript" on:click=move|_|clipboard(a,&t.text.get_untracked())>{icon(Icon::Copy)}</button>
        <button aria-label="Refresh log" disabled=move||t.busy.get() on:click=move|_|t.fetch()>{icon(Icon::Refresh)}</button></div>
    </div>}
}
fn lane_header(a: App, s: &BoardSnapshot, t: Tail) -> AnyView {
    let name = t.name.get_value();
    let Some(lane) = t.run.with_value(|r| r.current(&s.lanes)) else {
        let status = if t.run.with_value(|r| r.replaced_in(&s.lanes)) {
            "Replaced by a newer run"
        } else {
            "No longer active"
        };
        return empty(&format!("{name} · {status}"));
    };
    let r = fleet::lane_row(s, lane, a.recent());
    let queued = lane
        .repo
        .as_deref()
        .zip(lane.issue)
        .and_then(|(repo, n)| model::pick_queue_entry(&s.queue, repo, n));
    let pr = lane
        .repo
        .as_deref()
        .zip(fleet::lane_pr(lane, queued))
        .map_or_else(String::new, |(repo, (number, url))| {
            forge_url(s, ForgeItem::Pull, repo, number, url)
        });
    let issue = lane.repo.as_deref().zip(lane.issue).map(|(repo, n)| {
        forge_url(
            s,
            ForgeItem::Issue,
            repo,
            n,
            queued.and_then(|q| q.issue_url.as_deref()),
        )
    });
    let meta = metadata(&r, &pr, true);
    let branch = lane.branch.clone().unwrap_or_default();
    let since = lane.since.map_or_else(String::new, |t| fmt::fmt_age(t, s.fetched_at));
    view!{<div class="between"><strong>{link(r.reference,issue.as_deref().unwrap_or_default())}" "{r.title}</strong><span class=tone(r.tone)>{activity(r.moving)}" "{r.state}" "{since}</span></div>
        {meta}{r.reason.map(|text|view!{<p class="warn">{text}</p>})}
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
        a.message(&notice);
        return;
    }
    let name = t.name.get_value();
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
pub(super) fn detail(a: App, name: String) -> AnyView {
    let run = a.board.with_untracked(|b| RunBinding::bind(&b.snapshot.lanes, &name));
    let t = Tail::new(name, run);
    Effect::new(move |_| {
        a.read(|s| t.run.update_value(|r| r.observe(&s.lanes)));
        if !t.replaced() && t.run.with_value(RunBinding::replaced) {
            t.invalidate();
        }
    });
    t.fetch();
    let timer = set_interval_with_handle(
        move || {
            if !document().hidden() && !t.busy.get_untracked() && t.due(a) {
                t.fetch();
            }
        },
        Duration::from_secs(3),
    )
    .ok();
    on_cleanup(move || {
        if let Some(handle) = timer {
            handle.clear();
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
            <div class="actions"><button class="warn" disabled=move||!a.recent() on:click=move|_|stop(a,t,false)>"Stop gracefully"</button>
                <button class="bad" disabled=move||!a.recent() on:click=move|_|stop(a,t,true)>"Kill…"</button></div>
        })}
    }.into_any()
}
