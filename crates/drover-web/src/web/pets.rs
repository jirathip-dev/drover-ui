use std::collections::BTreeMap;
use std::time::Duration;

use drover_presentation::pets::{self, Act, NAP, Picture, Stance};
use drover_presentation::row_pets::{self, Mark, RowPet};
use leptos::leptos_dom::helpers::IntervalHandle;
use leptos::{ev, html::Canvas, prelude::*};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

use super::{App, icon, listen, tone};

const TICK_MS: u64 = 50;

#[derive(Clone)]
enum Art {
    Loading,
    Missing,
    Ready(HtmlCanvasElement, Stance),
}

pub(super) struct Gallery(RwSignal<BTreeMap<String, Art>, LocalStorage>);

impl Default for Gallery {
    fn default() -> Self {
        Self(RwSignal::new_local(BTreeMap::new()))
    }
}

impl Gallery {
    pub(super) fn forget(&self, source: &str) {
        self.0.update(|art| drop(art.remove(source)));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Motion {
    running: Memo<bool>,
    clock: RwSignal<u64>,
}

fn source(picture: &Picture) -> String {
    let own = || format!("/pet-{}.png", pets::stand_in(&picture.id));
    picture.sheet.clone().unwrap_or_else(own)
}

fn brush(canvas: &HtmlCanvasElement, width: u32, height: u32) -> Option<CanvasRenderingContext2d> {
    canvas.set_width(width);
    canvas.set_height(height);
    canvas.get_context("2d").ok()??.dyn_into().ok()
}

fn draw(brush: &CanvasRenderingContext2d, sheet: &HtmlCanvasElement, column: u32, row: u32) -> Result<(), JsValue> {
    let (width, height) = (f64::from(pets::CELL_WIDTH), f64::from(pets::CELL_HEIGHT));
    let (left, top) = (f64::from(column) * width, f64::from(row) * height);
    brush.clear_rect(0., 0., width, height);
    brush.draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        sheet, left, top, width, height, 0., 0., width, height,
    )
}

fn decode(image: &HtmlImageElement) -> Option<Art> {
    let (width, height) = (image.natural_width(), image.natural_height());
    pets::sheet_rows(width, height)?;
    let sheet: HtmlCanvasElement = document().create_element("canvas").ok()?.dyn_into().ok()?;
    let pixels = brush(&sheet, width, height)?;
    pixels.draw_image_with_html_image_element(image, 0., 0.).ok()?;
    let (width, height) = (f64::from(pets::CELL_WIDTH), f64::from(pets::CELL_HEIGHT));
    let cell = |column: u32, row: u32| {
        let (left, top) = (f64::from(column) * width, f64::from(row) * height);
        Some(pixels.get_image_data(left, top, width, height).ok()?.data())
    };
    let (standing, nap) = (cell(Stance::COLUMN, Stance::ROW)?, cell(NAP.column, NAP.row)?);
    let stance = Stance::read(&standing, &nap, false);
    Some(Art::Ready(sheet, stance))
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
            let art = decode(&image).unwrap_or(Art::Missing);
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

fn with_art<T>(a: App, picture: &Picture, read: impl FnOnce(&HtmlCanvasElement, Stance) -> T) -> Option<T> {
    let from = source(&wanted(a, picture));
    a.pets.0.with(|art| match art.get(&from) {
        Some(Art::Ready(sheet, stance)) => Some(read(sheet, *stance)),
        _ => None,
    })
}

pub(super) fn portrait(a: App, motion: Motion, picture: Picture, doing: (Act, bool, u64), size: f32) -> AnyView {
    marked_portrait(a, motion, picture, doing, None, size)
}

fn marked_portrait(
    a: App,
    motion: Motion,
    picture: Picture,
    (act, moves, offset): (Act, bool, u64),
    mark: Option<Mark>,
    size: f32,
) -> AnyView {
    let canvas = NodeRef::<Canvas>::new();
    let picture = StoredValue::new(picture);
    Effect::new(move |_| fetch(a, &picture.with_value(|picture| wanted(a, picture))));
    let stance = Memo::new(move |_| {
        let measured = picture.with_value(|picture| with_art(a, picture, |_, stance| stance));
        measured.unwrap_or_default()
    });
    let pose = Memo::new(move |_| {
        let moving = moves && motion.running.get();
        let ms = if moving { motion.clock.get() + offset } else { 0 };
        stance.get().shown(row_pets::pose(act, mark, moving, ms))
    });
    let cell = Memo::new(move |_| (pose.get().column, pose.get().row));
    Effect::new(move |_| {
        let (column, row) = cell.get();
        let Some(brush) = canvas
            .get()
            .and_then(|canvas| brush(&canvas, pets::CELL_WIDTH, pets::CELL_HEIGHT))
        else {
            return;
        };
        let paint = |sheet: &HtmlCanvasElement, _| draw(&brush, sheet, column, row).is_ok();
        picture.with_value(|picture| with_art(a, picture, paint));
    });
    let place = move || stance.get().place(size);
    view! {<canvas node_ref=canvas class="portrait" class:dim=mark.is_some_and(Mark::dim) class:dark=move||stance.get().dark aria-hidden="true"
    style:width=move||format!("{}px",place().width) style:height=move||format!("{}px",place().height)
    style:margin-bottom=move||format!("-{}px",place().below)
    style:transform=move||format!("translate(-50%,{}px)",pose.get().hop * -size)></canvas>}
    .into_any()
}

fn still() -> bool {
    let query = window().match_media("(prefers-reduced-motion:reduce)");
    query.ok().flatten().is_some_and(|query| query.matches())
}

pub(super) fn motion(a: App) -> Motion {
    Effect::new(move |before: Option<bool>| {
        let recent = a.recent();
        if recent && before == Some(false) {
            a.pets.0.update(|art| art.retain(|_, art| !matches!(art, Art::Missing)));
        }
        recent
    });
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

pub(super) fn row_pet(a: App, motion: Motion, pet: Option<RowPet>) -> AnyView {
    let Some(pet) = pet else {
        return view! {<span class="row-pet"></span>}.into_any();
    };
    let doing = (pet.act, pet.moving, 0);
    let art = marked_portrait(a, motion, pet.picture, doing, pet.mark, pets::ROW_PET);
    let badge = pet
        .mark
        .map(|mark| view! {<span class=format!("mark {}",tone(mark.tone()))>{icon(mark.icon())}</span>});
    view! {<span class="row-pet" role="img" aria-label=pet.agent.clone() title=pet.agent>{art}{badge}</span>}.into_any()
}
