use super::{App, Badge, Icon, Sheet, Tone, fmt, icons};
use drover_presentation::signal::Signal;
use drover_presentation::work::Phase;
use fmt::transcript::safe_link;
use leptos::prelude::*;

pub(super) fn tone(t: Tone) -> &'static str {
    match t {
        Tone::Ok => "good",
        Tone::Need => "need",
        Tone::Bad => "bad",
        Tone::Accent => "link",
        Tone::Blue => "build",
        Tone::Pink => "fix",
        Tone::Purple => "role",
        Tone::Cyan => "model",
        Tone::Muted => "muted",
    }
}
pub(super) fn empty(text: &str) -> AnyView {
    view! {<p class="empty">{text.to_owned()}</p>}.into_any()
}
pub(super) fn link(label: impl Into<String>, raw: &str) -> AnyView {
    let label = label.into();
    if let Some(url) = safe_link(raw) {
        view! {<a class="link" href=url target="_blank" rel="noopener noreferrer">{label}</a>}.into_any()
    } else {
        view! {<span>{label}</span>}.into_any()
    }
}
pub(super) fn rhythm(phase: fmt::work::Phase) -> &'static str {
    use fmt::work::Rhythm;
    match phase.rhythm {
        Rhythm::Wave => "wave",
        Rhythm::Steps => "stepped",
        Rhythm::Breathe => "breathe",
    }
}
pub(super) fn activity(running: bool) -> AnyView {
    if running {
        view! {<span class="activity" aria-hidden="true"><i/><i/><i/></span>}.into_any()
    } else {
        view! {<span class="dot" aria-hidden="true">"●"</span>}.into_any()
    }
}
pub(super) fn selected(a: bool) -> &'static str {
    if a { "true" } else { "false" }
}
pub(super) fn contains(s: &str, filter: &str) -> bool {
    filter.is_empty() || s.to_lowercase().contains(&filter.to_lowercase())
}
pub(super) fn pressed(
    label: impl IntoView + 'static,
    on: impl Fn() -> bool + Send + Sync + 'static,
    act: impl Fn() + 'static,
) -> AnyView {
    view! {<button aria-pressed=move||selected(on()) on:click=move|_|act()>{label}</button>}.into_any()
}
pub(super) fn opens(a: App, sheet: Sheet, label: impl IntoView + 'static) -> AnyView {
    view! {<button on:click=move|_|a.show(sheet.clone())>{label}</button>}.into_any()
}
pub(super) fn badge(on: Badge) -> AnyView {
    view! {<span class="badge" role="img" aria-label=on.spoken.clone() title=on.spoken>{on.icon.map(icon)}<span>{on.label}</span></span>}
        .into_any()
}
pub(super) fn captioned(on: Badge) -> AnyView {
    view! {<span role="img" aria-label=on.spoken>{on.caption}" "{on.icon.map(icon)}{on.label}</span>}.into_any()
}
pub(super) fn state_end(mark: Signal, phase: Option<Phase>, age: String) -> AnyView {
    let motion = phase.map_or_else(String::new, |phase| format!(" {} moving", rhythm(phase)));
    let cycle = phase.map(|phase| format!("{}ms", phase.cycle_ms));
    view! {<span class="state-end">
        <span class=format!("phase-icon {}{motion}",tone(mark.tone)) role="img" aria-label=mark.label.clone() title=mark.label
            style:--cycle=cycle>{icon(mark.icon)}</span>
        {(!age.is_empty()).then(||view!{<small class="age">{age}</small>})}
    </span>}
    .into_any()
}
pub(super) fn state_word(mark: &Signal) -> Option<AnyView> {
    let word = mark.word.clone()?;
    Some(view! {<b class=format!("word {}",tone(mark.tone)) aria-hidden="true">{word}</b>}.into_any())
}
pub(super) fn pull_tag(number: u64) -> AnyView {
    view! {<span class="link">{icon(Icon::Pull)}{format!("PR #{number}")}</span>}.into_any()
}
pub(super) fn short_sha(sha: &str) -> AnyView {
    view! {<code>{sha.chars().take(8).collect::<String>()}</code>}.into_any()
}
pub(super) fn rows_or(rows: Vec<AnyView>, message: &str) -> AnyView {
    if rows.is_empty() {
        empty(message)
    } else {
        rows.into_any()
    }
}
pub(super) fn section(heading: impl IntoView + 'static, rows: Vec<AnyView>) -> Option<AnyView> {
    soft(rows).map(|rows| view! {<section>{heading}{rows}</section>}.into_any())
}
pub(super) fn soft(rows: Vec<AnyView>) -> Option<AnyView> {
    (!rows.is_empty()).then(|| view! {<div class="soft">{rows}</div>}.into_any())
}
pub(super) fn icon(key: Icon) -> impl IntoView {
    view! {<svg class="icon" width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d=icons::named(key)/></svg>}
}
pub(super) fn filter(q: RwSignal<String>, label: &'static str) -> impl IntoView {
    view! {<input type="search" placeholder=label aria-label=label prop:value=move||q.get() on:input=move|e|q.set(event_target_value(&e))/>}
}
