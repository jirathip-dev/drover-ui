use super::{
    App, BoardSnapshot, ClientError, Duration, Icon, Sheet, Tone, activity, api, clipboard, confirm, contains, empty,
    events, fleet, fmt, icon, icons, machines, queue, rich, rows_or, section, soft, spawn_local, tone,
};
use drover_client::{AccountInfo, JobInfo, OpsRepoRequest, StatusSnapshot};
use drover_presentation::ops as jobs;
use drover_presentation::repos::RepoFilter;
use leptos::prelude::*;

pub(super) fn spark(values: &[f64]) -> AnyView {
    let points: Vec<_> = values.iter().copied().filter(|n| n.is_finite()).collect();
    if points.len() < 2 {
        return ().into_any();
    }
    let max = points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = points.iter().copied().fold(f64::INFINITY, f64::min);
    let span = (max - min).max(f64::EPSILON);
    let step = 116. / f64::from(u32::try_from(points.len() - 1).unwrap_or(u32::MAX));
    let line = points.iter().scan(2., |x, n| {
        let v = format!("{:.2},{:.2}", *x, 2. + 24. * (max - n) / span);
        *x += step;
        Some(v)
    });
    let line = line.collect::<Vec<_>>().join(" ");
    view!{<svg class="spark" viewBox="0 0 120 28" width="120" height="28" role="img" aria-label=format!("Trend {points:?}")><polyline points=line stroke="currentColor" stroke-width="2" fill="none"/></svg>}.into_any()
}
fn left(account: Option<&AccountInfo>) -> AnyView {
    if account.is_some_and(fmt::account_is_signed_out) {
        return view! {<span class="bad">"Signed out"</span>}.into_any();
    }
    let Some(n) = account.and_then(fmt::account_left_pct) else {
        return view! {<small>"—"</small>}.into_any();
    };
    view! {<b class=tone(fmt::quota_tone(n))>{n}"%"</b>}.into_any()
}
fn heavy(s: &StatusSnapshot) -> String {
    let (used, max) = machines::heavy_slots(s);
    if max > 0 {
        format!("Heavy {used}/{max}")
    } else {
        "Limits".to_owned()
    }
}
pub(super) fn limits_strip(a: App) -> impl IntoView {
    view! {<div class="quota" aria-label="Limits and quotas">
        {move||a.read(|s|s.status.as_ref().map(|st|view!{{machines::slot_counts(st).into_iter().map(|slot|view!{<span class=tone(slot.tone)>{slot.label}</span>}).collect_view()}
        {st.accounts.iter().map(|group|view!{<span title=group.provider.clone()>{icon(icons::provider(&group.provider))}{fmt::provider_short(&group.provider).to_owned()}" "{left(fmt::provider_lead_account(group))}</span>}).collect_view()}
        <small>"remaining"</small>}))}
    </div>}
}

fn account_row(account: &AccountInfo, active: bool, ts: i64) -> AnyView {
    let reset = fmt::fmt_reset_in(account.limited_until, ts).map(|t| format!(" · resets {t}"));
    let detail = format!(
        "{} · {} runs{}",
        account.state,
        account.runs,
        if account.ending { " · ending" } else { "" }
    );
    view!{<article class="item"><div class="between"><b>{account.name.clone()}{if active{" · active"}else{""}}</b>{left(Some(account))}</div>
        <small>{detail}{reset}</small>
        {account.windows.iter().map(|w|{
            let remaining=fmt::window_left_pct(w);
            let pace=fmt::pace_left_pct(w,ts);
            let reset=fmt::fmt_reset_in(w.resets_at,ts);
            view!{<div class="window"><span>{w.label.clone()}</span>
                <span class=tone(fmt::quota_tone(remaining))>{remaining}"% left"</span>
                <meter class=tone(fmt::quota_tone(remaining)) min="0" max="100" value=remaining aria-label="Percent left"></meter>
                <small>{pace.map(|p|format!("{p}% of window left · "))}{reset.map(|v|format!("resets {v}"))}</small></div>}
        }).collect_view()}
    </article>}.into_any()
}
pub(super) fn limits(a: App, s: &BoardSnapshot) -> AnyView {
    let Some(st) = &s.status else {
        return empty("Waiting for fleet status");
    };
    let ts = a.clock.get();
    view!{<h3>{heavy(st)}</h3>{st.heavy.holders.iter().map(|h|{
        let lane=h.lane.clone();
        let text=format!("{}{} · {}",h.repo,h.issue.map_or_else(String::new,|n|format!("#{n}")),h.role);
        view!{<button class="link" on:click=move|_|a.show(Sheet::Lane(lane.clone()))>{text}</button>}
    }).collect_view()}
    {st.accounts.is_empty().then(||empty("No account quota data reported"))}
    {st.accounts.iter().map(|g|view!{
        <h3>{icon(icons::provider(&g.provider))}{g.provider.clone()}</h3>
        {(!g.rotation.is_empty()).then(||view!{<small>"Rotation · "{g.rotation.join(" → ")}</small>})}
        {soft(g.accounts.iter().map(|account|account_row(account,g.active.as_ref()==Some(&account.name),ts)).collect())}
    }).collect_view()}
    {fmt::parse_host_health(st.host.as_ref(),st.backup.as_ref()).map(|h|view!{<h3>{h.name}</h3>
        {h.facts.into_iter().map(|(k,v)|view!{<div class="between"><span>{k}</span><code>{v}</code></div>}).collect_view()}
        {h.backup.map(|b|view!{<div class=tone(b.tone)>"Backup · "{b.state}" "{b.last_at.map(|t|fmt::fmt_age(t,ts))}" "{b.error}</div>})}
    })}
    }.into_any()
}
pub(super) fn pause(a: App, repo: &str, paused: bool) -> AnyView {
    let name = repo.to_owned();
    let label = if paused { "Resume" } else { "Pause" };
    view!{<button class:good=paused on:click=move|_|{
        let r=name.clone();
        if confirm(&format!("{label} scheduling for {r}?")){
            a.action(async move{api().set_repo_paused(&r,!paused,Some("ui")).await},if paused{"Resumed"}else{"Paused"},false);
        }
    }>{label}</button>}.into_any()
}
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
pub(super) fn setup(a: App, s: &BoardSnapshot, query: &str) -> AnyView {
    let normalized = jobs::normalize_setup(s.setup.as_ref(), &s.issues);
    let summary = if normalized.available {
        format!(
            "{} · {} required · {} optional · {}",
            count(normalized.scanned_repos, "repository", "repositories"),
            normalized.required,
            normalized.optional,
            count(normalized.tool_count, "tool", "tools")
        )
    } else {
        "Setup data unavailable".to_owned()
    };
    view!{<p>{summary}</p>
        {s.setup_error.clone().map(|msg|view!{<p role="alert">{msg}</p>})}
        {normalized.scanned_at.map(|ts|view!{<small>"Scanned "{fmt::fmt_age(ts,a.clock.get())}</small>})}
        {(normalized.total==0&&normalized.available).then(||empty("No setup gaps"))}
        {normalized.groups.into_iter().filter_map(|(name,ts,gaps)|{
            let matched=gaps.into_iter().filter(|v|contains(&format!("{name} {} {} {} {}",v.gap,v.fix,v.scope,v.feature),query)).collect::<Vec<_>>();
            if matched.is_empty(){return None}
            Some(view!{<h3>{name}" "{ts.map(|t|fmt::fmt_age(t,a.clock.get()))}</h3>
            {soft(matched.into_iter().map(|gap|{
                let fix=gap.fix.clone();
                view!{<article class="item"><strong class=if gap.required{"bad"}else{"muted"}>{gap.status}" · "{gap.feature}</strong>
                <p>{gap.gap}</p><small>{gap.scope}</small>
                {(!fix.is_empty()).then(||view!{<pre>{gap.fix}</pre><button on:click=move|_|clipboard(a,&fix)>{icon(Icon::Copy)}"Copy fix"</button>})}
                {gap.linked_issue.map(|(repo,n)|queue::issue_button(a,&repo,n,"Linked issue",&[]))}
                </article>}.into_any()
            }).collect())}})
        }).collect_view()}
    }.into_any()
}
const ACTIONS: [(&str, &str); 5] = [
    ("Drive", "Start a scheduler pass for queued work and ready PRs"),
    ("Housekeep", "Prune stale worktrees and orphaned state across the fleet"),
    ("Mirror sync", "Sync configured mirrors"),
    ("Mirror watch", "Check for drift and pull remote updates"),
    ("Run due jobs", "Start scheduled jobs that are due"),
];
fn scope(a: App, label: &str) -> RepoFilter {
    if label == "Housekeep" {
        RepoFilter::All
    } else {
        a.repo.get_untracked()
    }
}
fn run_op(a: App, label: &'static str, summary: &'static str) {
    let scope = scope(a, label);
    let repo = scope.repo().map(str::to_owned);
    let target = scope.action_scope();
    if a.request.get_untracked() || !confirm(&format!("{label} for {target}? {summary}.")) {
        return;
    }
    a.request.set(true);
    spawn_local(async move {
        let req = OpsRepoRequest { repo, force: None };
        let result = match label {
            "Drive" => api().drive(req.repo.as_deref()).await.map(|v| serde_json::json!(v)),
            "Housekeep" => api().ops_housekeep().await,
            "Mirror sync" => api().ops_mirror_sync(&req).await,
            "Mirror watch" => api().ops_mirror_watch(&req).await,
            _ => api().ops_jobs_run(&req).await,
        };
        a.request.set(false);
        match result {
            Ok(data) => {
                a.message(&fmt::ops_summary(label, &data), Tone::Ok);
                a.refresh();
            }
            Err(e) => a.message(&e.to_string(), Tone::Bad),
        }
    });
}
fn start_job(a: App, repo: String, name: String) {
    let key = format!("{repo}/{name}");
    if a.jobs.with_untracked(|v| v.contains(&key)) || !confirm(&format!("Run {key} now, even if it is not due?")) {
        return;
    }
    a.jobs.update(|v| v.extend([key.clone()]));
    a.submitting.update(|n| *n += 1);
    spawn_local(async move {
        let result = api().job_run(&repo, &name, true).await;
        a.submitting.update(|n| *n = n.saturating_sub(1));
        let (message, tone, requested) = match result {
            Ok(_) => ("Job requested".to_owned(), Tone::Ok, true),
            Err(ClientError::Http { status: 409, .. }) => ("Job already running".to_owned(), Tone::Muted, true),
            Err(ClientError::Http {
                status: 404 | 405 | 501,
                ..
            }) => ("This server cannot start individual jobs".to_owned(), Tone::Bad, false),
            Err(e) => (e.to_string(), Tone::Bad, false),
        };
        a.message(&message, tone);
        let clear = move || {
            a.jobs.update(|v| v.retain(|k| *k != key));
            a.refresh();
        };
        if requested {
            a.refresh();
            set_timeout(clear, Duration::from_secs(15));
        } else {
            clear();
        }
    });
}
fn job_row(a: App, s: &BoardSnapshot, job: &JobInfo) -> AnyView {
    let status = a.jobs.with(|v| jobs::effective_job_status(job, &s.lanes, v));
    let when = jobs::job_timing(job, a.clock.get(), status.is_running);
    let repo = job.repo.clone();
    let name = job.job.clone();
    let r = repo.clone();
    let n = name.clone();
    let desc = job.error.clone().or_else(|| job.skip_reason.clone());
    let kind = match (job.ratchet, job.builtin) {
        (true, _) => "Ratchet",
        (_, true) => "Built-in",
        _ => &job.kind,
    };
    let cadence = if job.enabled {
        fmt::fmt_cadence(job.interval_secs)
    } else {
        "Disabled".to_string()
    };
    let fresh =
        status.is_running && !job.repo_paused && fleet::job_moving(s, status.active_lane.as_deref(), a.recent());
    let expanded = a
        .sheets
        .with_untracked(|open| matches!(open.last(), Some(Sheet::Job(..))));
    view!{<div class="split item"><button class="stretch" disabled=expanded on:click=move|_|a.show(Sheet::Job(repo.clone(),name.clone()))>
    <span class="between"><b>{job.job.clone()}</b><span class=tone(status.tone)>{activity(fresh)}{status.status}</span></span>
    <small>{kind.to_owned()}" · "{cadence}" · "{when.last_text}" · "{when.next_text}</small>
    {desc.map(|s|view!{<span class="excerpt">{s}</span>})}</button>
    <button class="link" disabled=status.is_running on:click=move|_|start_job(a,r.clone(),n.clone())>"Run"</button></div>}.into_any()
}
pub(super) fn detail(a: App, s: &BoardSnapshot, repo: &str, job: &str) -> AnyView {
    let Some(j) = s.jobs.iter().flatten().find(|j| j.repo == repo && j.job == job) else {
        return empty("No job data available");
    };
    let status = a.jobs.with(|v| jobs::effective_job_status(j, &s.lanes, v));
    let ts = a.clock.get();
    let recent = jobs::job_events_for(&s.events, repo, job);
    view!{<h3>{repo.to_owned()}</h3>{soft(vec![job_row(a,s,j)])}
        {status.active_lane.map(|lane|view!{<button class="link" on:click=move|_|a.show(Sheet::Lane(lane.clone()))>"View active lane"</button>})}
        {jobs::job_open_issue(j).map(|i|queue::issue_button(a,repo,i.number,&i.title,&[]))}
        {j.last_summary.as_ref().or(j.summary.as_ref()).map(|v|rich::text(a,v,false))}
        {soft(j.metrics.iter().map(|m|{
            let t=jobs::metric_trend(m);
            let value=m.value.as_ref().map_or_else(||"—".to_owned(),|v|v.as_str().map_or_else(||v.to_string(),str::to_owned));
            view!{<article class="item"><strong>{m.name.clone()}" · "{value}" "{m.unit.clone()}</strong>
                <div class="between"><span class=tone(t.tone)>{t.label}" "{t.prev_text}</span>{spark(&m.history)}</div></article>}.into_any()
        }).collect())}
        {j.last_tail.as_ref().map(|v|rich::text(a,v,true))}
        <h3>"Recent activity"</h3>{recent.is_empty().then(||empty("No recent job events"))}
        {soft(recent.into_iter().map(|e|events::row(a,e,ts)).collect())}
    }.into_any()
}
fn list(a: App, s: &BoardSnapshot) -> AnyView {
    let Some(items) = s.jobs.as_ref() else {
        return empty("Scheduled jobs unavailable");
    };
    let filter = a.repo.get();
    let query = a.jobs_query.get();
    let repos = s.status.as_ref().map_or(&[][..], |v| v.repos.as_slice());
    let now = a.clock.get();
    let (active, paused) = a
        .jobs
        .with(|keys| jobs::group_jobs_by_repo(items, repos, &s.lanes, keys, now));
    let mut ordered = active.into_iter().chain(paused).collect::<Vec<_>>();
    ordered.sort_by_key(|g| Some(g.repo.as_str()) != filter.repo());
    let groups = ordered.into_iter().filter_map(|g| {
        let rows = g
            .jobs
            .iter()
            .filter(|j| contains(&format!("{} {} {} {}", g.repo, j.job, j.kind, j.status), &query))
            .map(|j| job_row(a, s, j))
            .collect();
        let paused = if g.paused { " · Paused" } else { "" };
        let label = format!("{}{paused} · {} running · {} due", g.repo, g.running, g.due);
        section(view! {<h3>{label}</h3>}, rows)
    });
    rows_or(groups.collect(), "No matching jobs")
}
pub(super) fn page(a: App) -> impl IntoView {
    let query = a.jobs_query;
    view! {
        <input type="search" aria-label="Filter jobs" placeholder="Filter jobs or repositories" prop:value=move||query.get() on:input=move|e|query.set(event_target_value(&e))/>
        {move||a.read(|s|s.jobs_error.clone().map(|v|view!{<p role="alert">{v}</p>}))}
        {move||a.read(|s|list(a,s))}
        <details class="fleet-actions"><summary>"Fleet actions"</summary>
        <div class="ops">{ACTIONS.into_iter().map(|(label,summary)| {
            let scope=scope(a,label);let target=scope.action_scope();
            view!{
            <button on:click=move|_|run_op(a,label,summary) disabled=move||a.request.get()>
                <strong>{label}</strong><small>{format!("{target} · {summary}")}</small></button>
            }
        }).collect_view()}</div></details>
    }
}
pub(super) fn drive(a: App) {
    run_op(a, ACTIONS[0].0, ACTIONS[0].1);
}
