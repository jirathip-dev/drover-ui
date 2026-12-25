use std::collections::BTreeMap;
use std::time::Duration;

use drover_presentation::overview::{LanePet, Link, NeedRow, Opens, Overview};
use drover_presentation::pets::{self, Act, Picture, Stance};
use leptos::leptos_dom::helpers::IntervalHandle;
use leptos::{ev, html::Canvas, prelude::*};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

use super::{App, Icon, Sheet, Tab, Tone, empty, fmt, icon, listen, pull_tag, soft, tone};

const TICK_MS: u64 = 50;
const ROW_PET: f32 = 30.0;

#[derive(Clone)]
enum Art {
    Loading,
    Missing,
    Ready(HtmlImageElement, Stance),
}

pub(super) struct Gallery(RwSignal<BTreeMap<String, Art>, LocalStorage>);

impl Default for Gallery {
    fn default() -> Self {
        Self(RwSignal::new_local(BTreeMap::new()))
    }
}

#[derive(Clone, Copy)]
struct Motion {
    running: Memo<bool>,
    clock: RwSignal<u64>,
}

fn source(picture: &Picture) -> String {
    let own = || format!("/pet-{}.png", pets::stand_in(&picture.id));
    picture.sheet.clone().unwrap_or_else(own)
}

fn brush(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas.set_width(pets::CELL_WIDTH);
    canvas.set_height(pets::CELL_HEIGHT);
    canvas.get_context("2d").ok()??.dyn_into().ok()
}

fn draw(brush: &CanvasRenderingContext2d, image: &HtmlImageElement, column: u32, row: u32) -> Result<(), JsValue> {
    let (width, height) = (f64::from(pets::CELL_WIDTH), f64::from(pets::CELL_HEIGHT));
    let (left, top) = (f64::from(column) * width, f64::from(row) * height);
    brush.clear_rect(0., 0., width, height);
    brush.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        image, left, top, width, height, 0., 0., width, height,
    )
}

fn measure(image: &HtmlImageElement) -> Option<Stance> {
    pets::sheet_rows(image.natural_width(), image.natural_height())?;
    let brush = brush(&document().create_element("canvas").ok()?.dyn_into().ok()?)?;
    draw(&brush, image, Stance::COLUMN, Stance::ROW).ok()?;
    let (width, height) = (f64::from(pets::CELL_WIDTH), f64::from(pets::CELL_HEIGHT));
    let pixels = brush.get_image_data(0., 0., width, height).ok()?;
    Some(Stance::read(&pixels.data(), false))
}

fn fetch(a: App, picture: &Picture) {
    let from = source(picture);
    if a.pets.0.with_untracked(|art| art.contains_key(&from)) {
        return;
    }
    let Ok(image) = HtmlImageElement::new() else { return };
    let settle = |art: Art| {
        let from = from.clone();
        Closure::once_into_js(move || {
            a.pets.0.update(|known| {
                known.insert(from, art);
            });
        })
    };
    let failed = settle(Art::Missing);
    let loaded = {
        let (from, image) = (from.clone(), image.clone());
        Closure::once_into_js(move || {
            let art = measure(&image).map_or(Art::Missing, |stance| Art::Ready(image, stance));
            a.pets.0.update(|known| {
                known.insert(from, art);
            });
        })
    };
    a.pets.0.update(|known| {
        known.insert(from.clone(), Art::Loading);
    });
    image.set_onload(Some(loaded.unchecked_ref()));
    image.set_onerror(Some(failed.unchecked_ref()));
    image.set_src(&from);
}

fn wanted(a: App, picture: &Picture) -> Picture {
    let missing = a
        .pets
        .0
        .with(|art| matches!(art.get(&source(picture)), Some(Art::Missing)));
    Picture {
        id: picture.id.clone(),
        sheet: picture.sheet.clone().filter(|_| !missing),
    }
}

fn with_art<T>(a: App, picture: &Picture, read: impl FnOnce(&HtmlImageElement, Stance) -> T) -> Option<T> {
    let from = source(&wanted(a, picture));
    a.pets.0.with(|art| match art.get(&from) {
        Some(Art::Ready(image, stance)) => Some(read(image, *stance)),
        _ => None,
    })
}

fn portrait(a: App, motion: Motion, picture: Picture, (act, moves, offset): (Act, bool, u64), size: f32) -> AnyView {
    let canvas = NodeRef::<Canvas>::new();
    let picture = StoredValue::new(picture);
    Effect::new(move |_| fetch(a, &picture.with_value(|picture| wanted(a, picture))));
    let stance = Memo::new(move |_| {
        let measured = picture.with_value(|picture| with_art(a, picture, |_, stance| stance));
        measured.unwrap_or_default()
    });
    let pose = Memo::new(move |_| {
        let moving = moves && motion.running.get();
        pets::pose(act, moving, if moving { motion.clock.get() + offset } else { 0 })
    });
    let cell = Memo::new(move |_| (pose.get().column, pose.get().row));
    Effect::new(move |_| {
        let (column, row) = cell.get();
        let Some(brush) = canvas.get().and_then(|canvas| brush(&canvas)) else {
            return;
        };
        let paint = |image: &HtmlImageElement, _| draw(&brush, image, column, row).is_ok();
        picture.with_value(|picture| with_art(a, picture, paint));
    });
    let place = move || stance.get().place(size);
    view! {<canvas node_ref=canvas class="portrait" class:dark=move||stance.get().dark aria-hidden="true"
    style:width=move||format!("{}px",place().width) style:height=move||format!("{}px",place().height)
    style:margin-bottom=move||format!("-{}px",place().below)
    style:transform=move||format!("translate(-50%,{}px)",pose.get().hop * -size)></canvas>}
    .into_any()
}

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

fn still() -> bool {
    let query = window().match_media("(prefers-reduced-motion:reduce)");
    query.ok().flatten().is_some_and(|query| query.matches())
}

fn motion(a: App) -> Motion {
    let visible = RwSignal::new(!document().hidden());
    listen(ev::visibilitychange, move |_| visible.set(!document().hidden()));
    let running = Memo::new(move |_| a.recent() && visible.get() && !still());
    let clock = RwSignal::new(0);
    Effect::new(move |_| {
        if running.get() {
            let tick = move || clock.update(|ms| *ms += TICK_MS);
            let timer = set_interval_with_handle(tick, Duration::from_millis(TICK_MS)).ok();
            on_cleanup(move || timer.iter().for_each(IntervalHandle::clear));
        }
    });
    Motion { running, clock }
}

pub(super) fn page(a: App) -> impl IntoView {
    let motion = motion(a);
    Effect::new(move |before: Option<bool>| {
        let recent = a.recent();
        if recent && before == Some(false) {
            a.pets.0.update(|art| art.retain(|_, art| !matches!(art, Art::Missing)));
        }
        recent
    });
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
