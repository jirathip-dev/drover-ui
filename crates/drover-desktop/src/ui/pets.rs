use std::collections::BTreeMap;
use std::sync::Arc;

use drover_presentation::pets::{self, CELL_HEIGHT, CELL_WIDTH, COLUMNS, NAP, Picture, Pose, Stance};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Corners, Div, Image, ImageFormat, PathPromptOptions, Pixels, RenderImage, Window,
    canvas, div, point, px, size,
};

use super::DroverApp;
use super::sheets::image_format;
use super::style::Ui;
use crate::model::controller::ActiveSheet;
use crate::model::pets::{LOCAL, ReadPet};

const EDGE: f32 = 1.2;
const EDGE_ALPHA: u8 = 5;
const PALE_GRAY: f32 = 0.38;
const PALE_COLOR: f32 = 0.275;
const STILL_KEY: &str = "still:";
const STILL: Pose = Pose {
    column: 0,
    row: 8,
    hop: 0.0,
};

#[derive(Clone)]
struct Sheet {
    image: Arc<RenderImage>,
    edge: Option<Arc<RenderImage>>,
    stance: Stance,
}

enum Art {
    Loading,
    Missing,
    Ready(Sheet),
}

impl Art {
    fn drop_images(self, cx: &mut App) {
        if let Self::Ready(sheet) = self {
            for image in sheet.edge.into_iter().chain([sheet.image]) {
                cx.drop_image(image, None);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Gallery(BTreeMap<String, Art>);

fn key(picture: &Picture) -> String {
    let own = || pets::stand_in(&picture.id).to_owned();
    picture.sheet.clone().unwrap_or_else(own)
}

pub(super) fn points(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

fn cell(sheet: &RenderImage, column: u32, row: u32) -> Option<Vec<u8>> {
    let line = usize::try_from(CELL_WIDTH * COLUMNS * 4).ok()?;
    let from = usize::try_from(column * CELL_WIDTH * 4).ok()?;
    let to = from + usize::try_from(CELL_WIDTH * 4).ok()?;
    let top = usize::try_from(row * CELL_HEIGHT).ok()?;
    let lines = sheet.as_bytes(0)?.chunks(line).skip(top);
    let cut = lines.take(usize::try_from(CELL_HEIGHT).ok()?);
    Some(cut.filter_map(|line| line.get(from..to)).flatten().copied().collect())
}

fn bitmap(pixels: &[u8], (width, height): (u32, u32), ink: impl Fn([u8; 4]) -> [u8; 4]) -> Option<Image> {
    let mut bitmap = b"BM".to_vec();
    let mut put = |values: &[u32]| bitmap.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    put(&[u32::try_from(pixels.len()).ok()?.checked_add(70)?, 0, 70]);
    put(&[56, width, height.wrapping_neg(), 0x0020_0001]);
    put(&[3, 0, 0, 0, 0, 0]);
    put(&[0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]);
    for pixel in pixels.as_chunks::<4>().0 {
        bitmap.extend(ink(*pixel));
    }
    Some(Image::from_bytes(ImageFormat::Bmp, bitmap))
}

fn light([_, _, _, alpha]: [u8; 4]) -> [u8; 4] {
    [0xff, 0xff, 0xff, alpha / EDGE_ALPHA]
}

fn decode(bytes: Vec<u8>, still: bool, renderer: &gpui::SvgRenderer) -> Option<Sheet> {
    let format = image_format(&bytes, "");
    let image = Image::from_bytes(format, bytes).to_image_data(renderer.clone()).ok()?;
    let area = image.size(0);
    pets::sheet_rows(area.width.into(), area.height.into())?;
    let standing = cell(&image, Stance::COLUMN, Stance::ROW)?;
    let stance = Stance::read(&standing, &cell(&image, NAP.column, NAP.row)?, true);
    let ready = |image: Option<Image>| image?.to_image_data(renderer.clone()).ok();
    let image = if still {
        let one = cell(&image, STILL.column, STILL.row)?;
        ready(bitmap(&one, (CELL_WIDTH, CELL_HEIGHT), |pixel| pixel))?
    } else {
        image
    };
    let area = image.size(0);
    let edge = |pixels| bitmap(pixels, (area.width.into(), area.height.into()), light);
    Some(Sheet {
        edge: image
            .as_bytes(0)
            .filter(|_| stance.dark)
            .and_then(|pixels| ready(edge(pixels))),
        image,
        stance,
    })
}

impl Gallery {
    pub(super) fn retry_missing(&mut self) {
        self.0.retain(|_, art| !matches!(art, Art::Missing));
    }

    fn art(&self, picture: &Picture, still: bool) -> Option<&Art> {
        let source = key(picture);
        self.0.get(&if still { format!("{STILL_KEY}{source}") } else { source })
    }

    fn wanted(&self, picture: &Picture, still: bool) -> Picture {
        let missing = matches!(self.art(picture, still), Some(Art::Missing));
        Picture {
            id: picture.id.clone(),
            sheet: picture.sheet.clone().filter(|_| !missing),
        }
    }

    fn sheet(&self, picture: &Picture, still: bool) -> Option<&Sheet> {
        match self.art(&self.wanted(picture, still), still) {
            Some(Art::Ready(sheet)) => Some(sheet),
            _ => None,
        }
    }
}

impl DroverApp {
    pub(super) fn gather_pets(&mut self, pictures: &[Picture], cx: &Context<Self>) {
        for picture in pictures {
            self.gather(picture, false, cx);
        }
    }

    pub(super) fn gather_sheet_pets(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.ui.unwanted_pet.take() {
            self.backend.remove_pet(id);
        }
        let (mut moving, mut still) = (Vec::new(), Vec::new());
        match &self.ui.sheet {
            Some(ActiveSheet::Pets(_)) => {
                let Some(settings) = self.ui.pet_settings() else { return };
                moving.extend(settings.agents.into_iter().map(|card| card.picture));
                still.extend(settings.shelf.into_iter().map(|pet| pet.picture));
            }
            Some(ActiveSheet::AddPet(form)) => moving.extend(form.shown.iter().map(|shown| shown.picture.clone())),
            _ => {}
        }
        let kept =
            |key: &String| !key.starts_with(LOCAL) || moving.iter().any(|picture| picture.sheet.as_ref() == Some(key));
        for (_, art) in self.pets.0.extract_if(.., |key, _| !kept(key)) {
            art.drop_images(cx);
        }
        for picture in &moving {
            self.gather(picture, false, cx);
        }
        for picture in &still {
            self.gather(picture, true, cx);
        }
    }

    fn gather(&mut self, picture: &Picture, still: bool, cx: &Context<Self>) {
        let picture = self.pets.wanted(picture, still);
        let source = key(&picture);
        let twins = [source.clone(), format!("{STILL_KEY}{source}")];
        let place = if still { &twins[1] } else { &twins[0] };
        if self.pets.0.contains_key(place) || source.starts_with(LOCAL) {
            return;
        }
        let asked = twins
            .iter()
            .any(|twin| matches!(self.pets.0.get(twin), Some(Art::Loading)));
        self.pets.0.insert(place.clone(), Art::Loading);
        match picture.sheet {
            Some(sheet) if !asked => self.backend.load_pet_sheet(sheet),
            Some(_) => {}
            None => self.decode_pet(place.clone(), pets::built_in(&picture.id).to_vec(), still, cx),
        }
    }

    pub(super) fn receive_pet(&mut self, key: String, bytes: Option<&[u8]>, cx: &Context<Self>) {
        for (key, still) in [(format!("{STILL_KEY}{key}"), true), (key, false)] {
            if !matches!(self.pets.0.get(&key), Some(Art::Loading)) {
                continue;
            }
            match bytes {
                Some(bytes) => self.decode_pet(key, bytes.to_vec(), still, cx),
                None => drop(self.pets.0.insert(key, Art::Missing)),
            }
        }
    }

    pub(super) fn receive_pet_file(&mut self, sheet_id: u64, result: Result<ReadPet, String>, cx: &Context<Self>) {
        let picture = result.as_ref().ok().and_then(|read| read.pet.as_ref());
        let art = picture.map(|pet| (format!("{LOCAL}{}", pet.id), pet.picture.clone()));
        if let Some(source) = self.ui.show_pet_file(sheet_id, result) {
            self.backend.add_pet(sheet_id, source);
        } else if let Some((key, bytes)) = art {
            self.pets.0.insert(key.clone(), Art::Loading);
            self.decode_pet(key, bytes, false, cx);
        }
    }

    pub(super) fn submit_pet_link(&mut self) {
        if let Some((sheet_id, source)) = self.ui.begin_pet_link() {
            self.backend.add_pet(sheet_id, source);
        }
    }

    pub(super) fn pick_pet_file(&self, cx: &Context<Self>) {
        let Some(sheet_id) = self.ui.current_sheet_id() else {
            return;
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |weak, cx| {
            let paths = picked.await.ok().and_then(Result::ok).flatten().unwrap_or_default();
            if let Some(path) = paths.into_iter().next() {
                drop(weak.update(cx, |app, _| app.backend.read_pet_file(sheet_id, path)));
            }
        })
        .detach();
    }

    fn decode_pet(&self, key: String, bytes: Vec<u8>, still: bool, cx: &Context<Self>) {
        let (renderer, session) = (cx.svg_renderer(), self.ui.session_id);
        let sheet = cx
            .background_executor()
            .spawn(async move { decode(bytes, still, &renderer) });
        cx.spawn(async move |weak, cx| {
            let art = sheet.await.map_or(Art::Missing, Art::Ready);
            drop(weak.update(cx, |app, cx| {
                if app.ui.accepts_session(session) && app.pets.0.contains_key(&key) {
                    app.pets.0.insert(key, art);
                    cx.notify();
                }
            }));
        })
        .detach();
    }

    pub(super) fn forget_pets(&mut self, cx: &mut Context<Self>) {
        for art in std::mem::take(&mut self.pets).0.into_values() {
            art.drop_images(cx);
        }
    }
}

fn paint(sheet: &Sheet, (edge, gray): (bool, bool), pose: Pose, bounds: Bounds<Pixels>, window: &mut Window) {
    let whole = |bounds: Bounds<Pixels>| {
        let (columns, rows) = (
            points(u32::from(sheet.image.size(0).width) / CELL_WIDTH),
            points(u32::from(sheet.image.size(0).height) / CELL_HEIGHT),
        );
        let area = size(bounds.size.width * columns, bounds.size.height * rows);
        let corner = point(
            bounds.origin.x - bounds.size.width * points(pose.column),
            bounds.origin.y - bounds.size.height * points(pose.row),
        );
        Bounds::new(corner, area)
    };
    if let Some(light) = sheet.edge.as_ref().filter(|_| edge) {
        for (x, y) in [
            (1., 0.),
            (-1., 0.),
            (0., 1.),
            (0., -1.),
            (0.7, 0.7),
            (-0.7, 0.7),
            (0.7, -0.7),
            (-0.7, -0.7),
        ] {
            let around = Bounds::new(bounds.origin + point(px(x * EDGE), px(y * EDGE)), bounds.size);
            drop(window.paint_image(around, whole(around), Corners::default(), light.clone(), 0, false));
        }
    }
    drop(window.paint_image(bounds, whole(bounds), Corners::default(), sheet.image.clone(), 0, gray));
}

impl Sheet {
    fn stand(self, edge: bool, pose: Pose, height: f32, at: (f32, f32)) -> AnyElement {
        self.tinted((edge, false), pose, height, at)
    }

    fn tinted(self, ink: (bool, bool), pose: Pose, height: f32, (middle, ground): (f32, f32)) -> AnyElement {
        let pose = self.stance.shown(pose);
        let place = self.stance.place(height);
        let draw = move |bounds, (), window: &mut Window, _: &mut App| paint(&self, ink, pose, bounds, window);
        let portrait = canvas(|_, _, _| (), draw)
            .absolute()
            .left(px(middle - place.width / 2.))
            .bottom(px(ground - place.below + pose.hop * height))
            .w(px(place.width))
            .h(px(place.height));
        portrait.into_any_element()
    }
}

impl Gallery {
    pub(super) fn portrait(
        &self,
        picture: &Picture,
        edge: bool,
        pose: Pose,
        height: f32,
        at: (f32, f32),
    ) -> Option<AnyElement> {
        let sheet = self.sheet(picture, false)?.clone();
        Some(sheet.stand(edge, pose, height, at))
    }
}

impl Ui<'_> {
    pub(super) fn portrait(self, picture: &Picture, pose: Pose, height: f32, at: (f32, f32)) -> Option<AnyElement> {
        self.app.pets.portrait(picture, self.p.dark, pose, height, at)
    }

    pub(super) fn pale_portrait(
        self,
        picture: &Picture,
        pose: Pose,
        height: f32,
        at: (f32, f32),
    ) -> Option<AnyElement> {
        let sheet = self.app.pets.sheet(picture, false)?;
        let layer = |ink: (bool, bool), share: f32| -> Div {
            let art = sheet.clone().tinted(ink, pose, height, at);
            div().absolute().inset_0().opacity(share).child(art)
        };
        let layers = [layer((self.p.dark, true), PALE_GRAY), layer((false, false), PALE_COLOR)];
        Some(div().absolute().inset_0().children(layers).into_any_element())
    }

    pub(super) fn still_portrait(self, picture: &Picture, height: f32, at: (f32, f32)) -> Option<AnyElement> {
        let sheet = self.app.pets.sheet(picture, true)?.clone();
        Some(sheet.stand(self.p.dark, Pose { row: 0, ..STILL }, height, at))
    }
}
