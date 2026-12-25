use drover_presentation::overview::{LanePet, Link, NeedRow, Opens, Overview};
use drover_presentation::pets::{Act, ROW_PET};
use leptos::prelude::*;

use super::pets::{Motion, motion, portrait};
use super::{App, Icon, Sheet, Tab, Tone, empty, fmt, icon, pull_tag, soft, tone};

fn lane(a: App, motion: Motion, pet: LanePet, size: u16) -> AnyView {
    let LanePet {
        lane,
        spoken,
        picture,
        act,
        needs,
        moving,
        offset_ms,
        lift,
    } = pet;
    let alarm = tone(Tone::Need);
    view! {<li><button class="pet" aria-label=spoken.clone() title=spoken style:transform=format!("translateY({lift}px)")
        on:click=move|_|a.show(Sheet::Lane(lane.clone()))>
        <i class="ground"></i>
        {needs.then(||view!{<i class=format!("glow {alarm}")></i>})}
        {portrait(a,motion,picture,(act,moving,offset_ms),f32::from(size))}
        {needs.then(||view!{<b class=format!("call {alarm}") aria-hidden="true">"?"</b>})}
    </button></li>}
    .into_any()
}

fn need(a: App, motion: Motion, row: NeedRow) -> AnyView {
    let sheet = match row.opens {
        Opens::Requests => Some(Sheet::Requests),
        Opens::Lane { name } => Some(Sheet::Lane(name)),
        Opens::Issue { repo, issue } => Some(Sheet::Issue(repo, issue)),
        Opens::Nothing => None,
    };
    let alarm = tone(Tone::Need);
    let since = row.since;
    let content = view! {
        <span class="row-pet">{portrait(a,motion,row.picture,(Act::Waiting,true,0),ROW_PET)}</span>
        <div class="grow"><div class="headline" title=row.title.clone()><strong>{row.reference}</strong>" "{row.title.clone()}</div>
            <div class="meta"><b class=alarm>{row.state}</b>{row.pr.map(pull_tag)}</div></div>
        <div class="state-end"><span class=format!("phase-icon {alarm}")>{icon(Icon::Alert)}</span>
            <small class="age">{move||fmt::fmt_age(since,a.clock.get())}</small></div>
    };
    match sheet {
        Some(sheet) => {
            view! {<button class="item need-row" on:click=move|_|a.show(sheet.clone())>{content}</button>}.into_any()
        }
        None => view! {<div class="item need-row">{content}</div>}.into_any(),
    }
}

pub(super) fn page(a: App) -> impl IntoView {
    let motion = motion(a);
    let screen = Memo::new(move |_| a.read(Overview::new));
    let headline = Memo::new(move |_| {
        let link = Link::new(a.recent(), a.board.with(|board| board.connection));
        screen.with(|screen| screen.headline(link, a.clock.get()))
    });
    let herd = move || {
        let view = screen.get();
        let size = u16::try_from(view.pet_size).unwrap_or(u16::MAX);
        let rest = view.more;
        view.quiet.map_or_else(
            || {
                let pets = view.lanes.into_iter().map(|pet| lane(a, motion, pet, size)).collect_view();
                view! {<ul class="herd" style:--columns=view.columns.to_string() style:--row=format!("{}px",view.row_height)
                    style:--pet=format!("{size}px")>{pets}
                    {(rest>0).then(||view!{<li><button class="pet rest" aria-label=format!("{rest} more lanes")
                        on:click=move|_|a.navigate(Tab::Lanes)>{format!("+{rest}")}</button></li>})}</ul>}
                .into_any()
            },
            |quiet| view! {<div class="quiet">{empty(&quiet)}</div>}.into_any(),
        )
    };
    view! {<section class="fleet" aria-label="Fleet">
        {herd}
        <div class="verdict" role="status"><h2>{move||headline.get().title}</h2><p class="muted">{move||headline.get().detail}</p></div>
        {move||soft(screen.with(|screen|screen.items.clone()).into_iter().map(|row|need(a,motion,row)).collect())}
    </section>}
}
