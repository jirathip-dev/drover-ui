use std::time::Duration;

use drover_client::icons::{self, Icon};
use drover_presentation::overview::{LanePet, Link, NeedRow, Opens, Overview};
use drover_presentation::pets::{self, Act, ROW_PET};
use drover_presentation::row_pets::{self, Mark, RowPet};
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, App, Div, FontWeight, Hsla, SharedString, Stateful, Window, black, div, px,
};

use super::DroverApp;
use super::pets::points;
use super::style::{Tip, Ui, col, hsla, row, txt, wrap_row};
use crate::model::config::Tab;
use crate::model::controller::ActiveSheet;
use crate::model::fmt::{Tone, fmt_age};

const HERD: f32 = 400.;
const ROW_AT: (f32, f32) = (19., 3.);
pub(super) const GLOW: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><radialGradient id="g"><stop/><stop offset="1" stop-opacity="0"/></radialGradient><rect width="64" height="64" fill="url(#g)"/></svg>"#;
const GROUND: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 104 28"><radialGradient id="g"><stop/><stop offset="1" stop-opacity="0"/></radialGradient><rect width="104" height="28" fill="url(#g)"/></svg>"#;

#[derive(Clone, Copy)]
pub(super) struct Clock(Option<u64>);

impl Clock {
    pub(super) fn pose(self, act: Act, moves: bool, offset: u64) -> pets::Pose {
        let now = self.0.filter(|_| moves);
        pets::pose(act, now.is_some(), now.map_or(0, |ms| ms + offset))
    }

    fn row(self, pet: &RowPet) -> pets::Pose {
        let now = self.0.filter(|_| pet.moving);
        row_pets::pose(pet.act, pet.mark, now.is_some(), now.unwrap_or_default())
    }
}

fn row_slot(art: Option<AnyElement>) -> Div {
    div().relative().flex_shrink_0().w(px(38.)).h(px(36.)).children(art)
}

pub(super) fn cloud(
    art: &'static str,
    color: Hsla,
    (width, height): (f32, f32),
    (middle, center): (f32, f32),
) -> gpui::Svg {
    gpui::svg()
        .data(art.as_bytes())
        .absolute()
        .left(px(middle - width / 2.))
        .bottom(px(center - height / 2.))
        .w(px(width))
        .h(px(height))
        .text_color(color)
}

pub(super) fn call(size: f32, (middle, ground): (f32, f32), color: Hsla) -> Div {
    txt("?", size * 0.46, color)
        .absolute()
        .left(px(middle + size * 0.45))
        .bottom(px(ground + size * 0.68))
        .line_height(px(size * 0.46))
        .font_family(".AppleSystemUIFontRounded")
        .font_weight(FontWeight::EXTRA_BOLD)
}

impl DroverApp {
    pub(super) fn pet_clock(&self, window: &Window, cx: &App) -> Clock {
        let link = Link::new(self.fresh(), self.ui.board.connection);
        let moving = link == Link::Live && window.is_window_active() && !cx.reduce_motion();
        Clock(moving.then(|| u64::try_from(self.started.elapsed().as_millis()).unwrap_or_default()))
    }
}

impl Ui<'_> {
    pub(super) fn beat(self, id: impl Into<SharedString>, moves: bool) -> Option<AnyElement> {
        self.clock.0.filter(|_| moves)?;
        let tick = Animation::new(Duration::from_secs(1)).repeat_synced().with_max_fps(20.);
        let beat = div().with_animation(id.into(), tick, |tick, _| tick);
        Some(beat.into_any_element())
    }

    fn pet(self, pet: LanePet, (width, height): (f32, f32), size: f32) -> Stateful<Div> {
        let (middle, ground) = (width / 2., size * 0.25);
        let alarm = self.tint(Tone::Need);
        let shade = black().opacity(if self.p.dark { 0.5 } else { 0.16 });
        let (pose, lane) = (self.clock.pose(pet.act, pet.moving, pet.offset_ms), pet.lane);
        div()
            .id(format!("pet-{lane}"))
            .role(gpui::Role::Button)
            .aria_label(pet.spoken)
            .relative()
            .top(px(f32::from(i16::try_from(pet.lift).unwrap_or_default())))
            .w(px(width))
            .h(px(height))
            .cursor_pointer()
            .child(cloud(
                GROUND,
                shade,
                (size * 1.04, size * 0.28),
                (middle, ground - size * 0.03),
            ))
            .children(pet.needs.then(|| {
                let across = size * 1.42;
                cloud(
                    GLOW,
                    alarm.opacity(0.3),
                    (across, across),
                    (middle, ground + size * 0.38),
                )
            }))
            .children(self.portrait(&pet.picture, pose, size, (middle, ground)))
            .children(pet.needs.then(|| call(size, (middle, ground), alarm)))
            .on_click(self.on(move |app, cx| app.open_lane_tail(&lane, cx)))
    }

    fn herd(self, screen: &mut Overview, room: f32) -> Div {
        let across = room.min(HERD);
        let cell = (
            (across / points(screen.columns.max(1))).floor(),
            points(screen.row_height),
        );
        let size = points(screen.pet_size);
        let pets = std::mem::take(&mut screen.lanes).into_iter();
        let rest = (screen.more > 0).then(|| {
            let label = format!("+{}", screen.more);
            self.muted(label, 17.)
                .id("more-lanes")
                .role(gpui::Role::Button)
                .aria_label(format!("{} more lanes", screen.more))
                .w(px(cell.0))
                .h(px(cell.1))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(self.on(|app, _| app.select_tab_view(Tab::Lanes)))
        });
        wrap_row(0.)
            .w(px(across))
            .justify_center()
            .children(pets.map(|pet| self.pet(pet, cell, size)))
            .children(rest)
    }

    fn mark(self, mark: Mark) -> Div {
        let icon = gpui::svg().data(icons::badge_svg(mark.icon()).as_bytes());
        row(0.)
            .absolute()
            .right(px(-3.))
            .bottom(px(0.))
            .size(px(16.))
            .justify_center()
            .rounded_full()
            .bg(hsla(self.p.raised_end))
            .child(icon.size(px(11.)).flex_shrink_0().text_color(self.tint(mark.tone())))
    }

    pub(super) fn row_pet(self, id: &str, pet: Option<&RowPet>) -> AnyElement {
        let Some(pet) = pet else {
            return row_slot(None).into_any_element();
        };
        let (pose, at) = (self.clock.row(pet), ROW_AT);
        let art = if pet.mark.is_some_and(Mark::dim) {
            self.pale_portrait(&pet.picture, pose, ROW_PET, at)
        } else {
            self.portrait(&pet.picture, pose, ROW_PET, at)
        };
        let name = SharedString::from(pet.agent.clone());
        row_slot(art)
            .children(pet.mark.map(|mark| self.mark(mark)))
            .id(format!("pet-{id}"))
            .role(gpui::Role::Image)
            .aria_label(name.clone())
            .tooltip(move |_, cx| cx.new(|_| Tip(name.clone())).into())
            .children(self.beat(format!("pet-clock-{id}"), pet.moving))
            .into_any_element()
    }

    fn need_row(self, item: NeedRow) -> Stateful<Div> {
        let pose = self.clock.pose(Act::Waiting, true, 0);
        let pet = row_slot(self.portrait(&item.picture, pose, ROW_PET, ROW_AT));
        let state = row(10.)
            .child(self.pill(item.state, Tone::Need))
            .children(item.pr.map(|number| self.pull_ref(number)));
        let text = col(4.)
            .w_auto()
            .flex_1()
            .min_w(px(0.))
            .child(self.headline(&item.reference, &item.title, false))
            .child(state);
        let end = row(0.)
            .flex_col()
            .items_end()
            .gap(px(4.))
            .flex_shrink_0()
            .child(self.icon(Icon::Alert, Tone::Need, 20.))
            .child(self.muted(fmt_age(item.since, self.now), 12.));
        let line = self
            .list_row(SharedString::from(format!("need-{}", item.id)))
            .child(pet)
            .child(text)
            .child(end);
        match item.opens {
            Opens::Requests => line.on_click(self.on(|app, _| {
                app.ui.open_sheet(ActiveSheet::Requests);
            })),
            Opens::Lane { name } => line.on_click(self.on(move |app, cx| app.open_lane_tail(&name, cx))),
            Opens::Issue { repo, issue } => line.on_click(self.on(move |app, _| app.open_issue_detail(&repo, issue))),
            Opens::Nothing => line.cursor_default(),
        }
    }

    pub(super) fn fleet_tab(self, mut screen: Overview, window: &Window) -> Div {
        let link = Link::new(self.app.fresh(), self.s.board.connection);
        let headline = screen.headline(link, self.now);
        let beat = !(screen.lanes.is_empty() && screen.items.is_empty());
        let herd = match screen.quiet.take() {
            Some(quiet) => self.empty(quiet),
            None => self.herd(&mut screen, f32::from(window.viewport_size().width) - 32.),
        };
        let verdict = col(4.)
            .items_center()
            .mt(px(18.))
            .mb(px(22.))
            .child(txt(headline.title, 26., hsla(self.p.fg)).font_weight(FontWeight(680.)))
            .children((!headline.detail.is_empty()).then(|| self.muted(headline.detail, 14.)));
        let items = std::mem::take(&mut screen.items);
        col(0.)
            .items_center()
            .pt(px(26.))
            .child(herd)
            .child(verdict)
            .children(self.soft(items.into_iter().map(|item| self.need_row(item))))
            .children(self.beat("pet-clock", beat))
    }
}
