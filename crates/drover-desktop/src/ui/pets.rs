use std::collections::BTreeMap;
use std::sync::Arc;

use drover_presentation::overview::Overview;
use drover_presentation::pets::{self, CELL_HEIGHT, CELL_WIDTH, COLUMNS, Picture, Pose, Stance};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Corners, Image, ImageFormat, Pixels, RenderImage, Window, canvas, point, px, size,
};

use super::DroverApp;
use super::sheets::image_format;
use super::style::Ui;

const EDGE: f32 = 1.2;
const EDGE_ALPHA: u8 = 5;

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

#[derive(Default)]
pub(super) struct Gallery(BTreeMap<String, Art>);

fn key(picture: &Picture) -> String {
    let own = || pets::stand_in(&picture.id).to_owned();
    picture.sheet.clone().unwrap_or_else(own)
}

pub(super) fn points(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

fn cell(sheet: &RenderImage) -> Option<Vec<u8>> {
    let line = usize::try_from(CELL_WIDTH * COLUMNS * 4).ok()?;
    let from = usize::try_from(Stance::COLUMN * CELL_WIDTH * 4).ok()?;
    let to = from + usize::try_from(CELL_WIDTH * 4).ok()?;
    let top = usize::try_from(Stance::ROW * CELL_HEIGHT).ok()?;
    let lines = sheet.as_bytes(0)?.chunks(line).skip(top);
    let cut = lines.take(usize::try_from(CELL_HEIGHT).ok()?);
    Some(cut.filter_map(|line| line.get(from..to)).flatten().copied().collect())
}

fn light_edge(sheet: &RenderImage) -> Option<Image> {
    let area = sheet.size(0);
    let pixels = sheet.as_bytes(0)?;
    let mut bitmap = b"BM".to_vec();
    let mut put = |values: &[u32]| bitmap.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    put(&[u32::try_from(pixels.len()).ok()?.checked_add(70)?, 0, 70]);
    put(&[
        56,
        area.width.into(),
        u32::from(area.height).wrapping_neg(),
        0x0020_0001,
    ]);
    put(&[3, 0, 0, 0, 0, 0]);
    put(&[0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]);
    for &[_, _, _, alpha] in pixels.as_chunks::<4>().0 {
        bitmap.extend([0xff, 0xff, 0xff, alpha / EDGE_ALPHA]);
    }
    Some(Image::from_bytes(ImageFormat::Bmp, bitmap))
}

fn decode(bytes: Vec<u8>, renderer: &gpui::SvgRenderer) -> Option<Sheet> {
    let format = image_format(&bytes, "");
    let image = Image::from_bytes(format, bytes).to_image_data(renderer.clone()).ok()?;
    let area = image.size(0);
    pets::sheet_rows(area.width.into(), area.height.into())?;
    let stance = Stance::read(&cell(&image)?, true);
    let edge = stance.dark.then(|| light_edge(&image)).flatten();
    Some(Sheet {
        edge: edge.and_then(|edge| edge.to_image_data(renderer.clone()).ok()),
        image,
        stance,
    })
}

impl Gallery {
    pub(super) fn retry_missing(&mut self) {
        self.0.retain(|_, art| !matches!(art, Art::Missing));
    }

    fn wanted(&self, picture: &Picture) -> Picture {
        let missing = matches!(self.0.get(&key(picture)), Some(Art::Missing));
        Picture {
            id: picture.id.clone(),
            sheet: picture.sheet.clone().filter(|_| !missing),
        }
    }

    fn sheet(&self, picture: &Picture) -> Option<&Sheet> {
        match self.0.get(&key(&self.wanted(picture))) {
            Some(Art::Ready(sheet)) => Some(sheet),
            _ => None,
        }
    }
}

impl DroverApp {
    pub(super) fn gather_pets(&mut self, screen: &Overview, cx: &Context<Self>) {
        let lanes = screen.lanes.iter().map(|pet| &pet.picture);
        for picture in lanes.chain(screen.items.iter().map(|item| &item.picture)) {
            let picture = self.pets.wanted(picture);
            let key = key(&picture);
            if self.pets.0.contains_key(&key) {
                continue;
            }
            self.pets.0.insert(key.clone(), Art::Loading);
            match picture.sheet {
                Some(sheet) => self.backend.load_pet_sheet(sheet),
                None => self.receive_pet(key, Some(pets::built_in(&picture.id).to_vec()), cx),
            }
        }
    }

    pub(super) fn receive_pet(&mut self, key: String, bytes: Option<Vec<u8>>, cx: &Context<Self>) {
        let Some(bytes) = bytes else {
            self.pets.0.insert(key, Art::Missing);
            return;
        };
        let (renderer, session) = (cx.svg_renderer(), self.ui.session_id);
        let sheet = cx.background_executor().spawn(async move { decode(bytes, &renderer) });
        cx.spawn(async move |weak, cx| {
            let art = sheet.await.map_or(Art::Missing, Art::Ready);
            drop(weak.update(cx, |app, cx| {
                if app.ui.accepts_session(session) {
                    app.pets.0.insert(key, art);
                    cx.notify();
                }
            }));
        })
        .detach();
    }

    pub(super) fn forget_pets(&mut self, cx: &mut Context<Self>) {
        for art in std::mem::take(&mut self.pets).0.into_values() {
            if let Art::Ready(sheet) = art {
                for image in sheet.edge.into_iter().chain([sheet.image]) {
                    cx.drop_image(image, None);
                }
            }
        }
    }
}

fn paint(sheet: &Sheet, edge: bool, pose: Pose, bounds: Bounds<Pixels>, window: &mut Window) {
    let whole = |bounds: Bounds<Pixels>| {
        let (columns, rows) = (
            points(COLUMNS),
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
    drop(window.paint_image(bounds, whole(bounds), Corners::default(), sheet.image.clone(), 0, false));
}

impl Ui<'_> {
    pub(super) fn portrait(
        self,
        picture: &Picture,
        pose: Pose,
        height: f32,
        (middle, ground): (f32, f32),
    ) -> Option<AnyElement> {
        let sheet = self.app.pets.sheet(picture)?.clone();
        let place = sheet.stance.place(height);
        let edge = self.p.dark;
        let draw = move |bounds, (), window: &mut Window, _: &mut App| paint(&sheet, edge, pose, bounds, window);
        let portrait = canvas(|_, _, _| (), draw)
            .absolute()
            .left(px(middle - place.width / 2.))
            .bottom(px(ground - place.below + pose.hop * height))
            .w(px(place.width))
            .h(px(place.height));
        Some(portrait.into_any_element())
    }
}
