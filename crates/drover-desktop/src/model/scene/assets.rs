//! Embedded theme-pack assets (`dist/packs/{farm,bush,garden,kitchen}`) and SVG materializer.
//!
//! Resolves pack `theme.json` metadata, extracts sprite `<g id="...">` fragments from
//! `sprites.svg`, applies keyframe/load/day-night visibility toggles, farm leg gait
//! transforms, CSS custom properties (`var(--name,fallback)`), and `color-mix(in srgb, ...)`
//! so `resvg` (via GPUI's `Image::from_bytes(ImageFormat::Svg, ...)`) renders full-color
//! animated sprites and themed environments with zero external asset loading at runtime.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::model::theme::PackId;

use super::SceneLoadLevel;

const FARM_THEME_JSON: &str = include_str!("../../../../../dist/packs/farm/theme.json");
const FARM_SPRITES_SVG: &str = include_str!("../../../../../dist/packs/farm/sprites.svg");

const BUSH_THEME_JSON: &str = include_str!("../../../../../dist/packs/bush/theme.json");
const BUSH_SPRITES_SVG: &str = include_str!("../../../../../dist/packs/bush/sprites.svg");
const BUSH_SCENE_SVG: &str = include_str!("../../../../../dist/packs/bush/scene.svg");

const GARDEN_THEME_JSON: &str = include_str!("../../../../../dist/packs/garden/theme.json");
const GARDEN_SPRITES_SVG: &str = include_str!("../../../../../dist/packs/garden/sprites.svg");
const GARDEN_SCENE_SVG: &str = include_str!("../../../../../dist/packs/garden/scene.svg");

const KITCHEN_THEME_JSON: &str = include_str!("../../../../../dist/packs/kitchen/theme.json");
const KITCHEN_SPRITES_SVG: &str = include_str!("../../../../../dist/packs/kitchen/sprites.svg");
const KITCHEN_SCENE_SVG: &str = include_str!("../../../../../dist/packs/kitchen/scene.svg");

const COAT_KEYS: [&str; 4] = ["--c", "--d", "--m", "--b"];

/// Default horse coat variables matching `dist/scene.js` (`lookStyle` fallback) plus ranch coats.
const FARM_COATS: [[&str; 4]; 6] = [
    ["#c89a56", "#a37a3c", "#e8dcc0", "#efe7dc"],
    ["#8f5934", "#6d4123", "#2d231c", "#e8dec8"],
    ["#b58b66", "#8d6748", "#f2ead8", "#f4ede0"],
    ["#5c4d43", "#3e332c", "#231d19", "#d6cfc2"],
    ["#b86b42", "#914f2d", "#46291a", "#efe2ce"],
    ["#9da0a4", "#74787d", "#ebeef0", "#f3f5f6"],
];

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawPackTheme {
    actions: HashMap<String, String>,
    rail: RawRail,
    loading: Option<String>,
    looks: Vec<HashMap<String, String>>,
    plants: Vec<HashMap<String, String>>,
    words: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawRail {
    item: Option<String>,
    needs: Option<String>,
}

/// Extracted sprite fragment (`<g id="...">...</g>`) from a pack's `sprites.svg`.
#[derive(Debug, Clone)]
pub(crate) struct SpriteFragment {
    pub(crate) view_box: String,
    pub(crate) body: String,
}

/// Parsed pack assets ready for zero-IO SVG materialization.
pub(crate) struct PackAssets {
    pub(crate) actions: HashMap<String, String>,
    pub(crate) rail_item: Option<String>,
    pub(crate) rail_needs: Option<String>,
    pub(crate) loading: Option<String>,
    pub(crate) looks: Vec<HashMap<String, String>>,
    pub(crate) plants: Vec<HashMap<String, String>>,
    pub(crate) words: HashMap<String, String>,
    pub(crate) sprites: HashMap<String, SpriteFragment>,
    pub(crate) scene_svg: Option<&'static str>,
}

/// Rendering context controlling visibility classes, CSS variables, and farm leg gait.
pub(crate) struct SvgMaterializeCtx<'a> {
    pub(crate) kf_second: bool,
    pub(crate) night: bool,
    pub(crate) load: SceneLoadLevel,
    pub(crate) gait_deg: f64,
    pub(crate) vars: &'a HashMap<String, String>,
}

/// Returns parsed assets for a scene-capable [`PackId`], or `None` for [`PackId::Terminal`].
#[must_use]
pub(crate) fn pack_assets(pack: PackId) -> Option<&'static PackAssets> {
    static FARM: OnceLock<PackAssets> = OnceLock::new();
    static BUSH: OnceLock<PackAssets> = OnceLock::new();
    static GARDEN: OnceLock<PackAssets> = OnceLock::new();
    static KITCHEN: OnceLock<PackAssets> = OnceLock::new();

    match pack {
        PackId::Farm => Some(FARM.get_or_init(|| load_pack(FARM_THEME_JSON, FARM_SPRITES_SVG, None))),
        PackId::Bush => Some(BUSH.get_or_init(|| load_pack(BUSH_THEME_JSON, BUSH_SPRITES_SVG, Some(BUSH_SCENE_SVG)))),
        PackId::Garden => {
            Some(GARDEN.get_or_init(|| load_pack(GARDEN_THEME_JSON, GARDEN_SPRITES_SVG, Some(GARDEN_SCENE_SVG))))
        }
        PackId::Kitchen => {
            Some(KITCHEN.get_or_init(|| load_pack(KITCHEN_THEME_JSON, KITCHEN_SPRITES_SVG, Some(KITCHEN_SCENE_SVG))))
        }
        PackId::Terminal => None,
    }
}

fn insert_hashed_css_vars(vars: &mut HashMap<String, String>, entries: &[HashMap<String, String>], key_hash: u32) {
    if entries.is_empty() {
        return;
    }
    let idx = usize::try_from(key_hash).unwrap_or(0) % entries.len();
    if let Some(entry) = entries.get(idx) {
        for (k, v) in entry {
            if k.starts_with("--") {
                vars.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Populates pack-specific CSS custom properties for a sprite or backdrop.
pub(crate) fn populate_pack_vars(
    pack: PackId,
    assets: &PackAssets,
    key_hash: u32,
    fk_hex: &str,
    load: SceneLoadLevel,
) -> HashMap<String, String> {
    let mut vars = HashMap::from([("--fk".to_owned(), fk_hex.to_owned())]);

    if pack == PackId::Farm {
        let coat_idx = usize::try_from(key_hash).unwrap_or(0) % FARM_COATS.len();
        if let Some(coat) = FARM_COATS.get(coat_idx) {
            for (k, v) in COAT_KEYS.into_iter().zip(*coat) {
                vars.insert(k.to_owned(), v.to_owned());
            }
        }
    } else {
        insert_hashed_css_vars(&mut vars, &assets.looks, key_hash);
    }
    insert_hashed_css_vars(&mut vars, &assets.plants, key_hash);

    if pack == PackId::Kitchen {
        let (f1, f2) = match load {
            SceneLoadLevel::Calm => ("#3d7fd9", "#9cc8ff"),
            SceneLoadLevel::Busy => ("#ee7a22", "#ffd15a"),
            SceneLoadLevel::Held => ("#e04a1e", "#ffb03a"),
        };
        vars.insert("--f1".to_owned(), f1.to_owned());
        vars.insert("--f2".to_owned(), f2.to_owned());
    }

    vars
}

/// Materializes a sprite fragment into a standalone full-color SVG document.
#[must_use]
pub(crate) fn materialize_sprite_svg(
    fragment: &SpriteFragment,
    width: u32,
    height: u32,
    ctx: &SvgMaterializeCtx<'_>,
) -> String {
    let body = materialize_svg_stream(&fragment.body, ctx, false);
    let mut out = String::with_capacity(body.len() + 128);
    write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{}\" width=\"{width}\" height=\"{height}\" shape-rendering=\"crispEdges\">{body}</svg>",
        fragment.view_box,
    )
    .unwrap_or(());
    out
}

/// Materializes a pack's `scene.svg` backdrop into a standalone full-color SVG document.
#[must_use]
pub(crate) fn materialize_backdrop_svg(raw_svg: &str, paused: bool, ctx: &SvgMaterializeCtx<'_>) -> String {
    let mut materialized = materialize_svg_stream(raw_svg.trim(), ctx, true);
    if paused && let Some(pos) = materialized.rfind("</svg>") {
        materialized.insert_str(
            pos,
            "<rect width=\"392\" height=\"188\" fill=\"#182024\" opacity=\"0.28\"/>",
        );
    }
    materialized
}

fn load_pack(theme_json: &str, sprites_svg: &str, scene_svg: Option<&'static str>) -> PackAssets {
    let raw: RawPackTheme = serde_json::from_str(theme_json).unwrap_or_default();
    PackAssets {
        actions: raw.actions,
        rail_item: raw.rail.item,
        rail_needs: raw.rail.needs,
        loading: raw.loading,
        looks: raw.looks,
        plants: raw.plants,
        words: raw.words,
        sprites: index_sprites(sprites_svg),
        scene_svg,
    }
}

fn next_xml_tag(input: &str, pos: usize) -> Option<(usize, usize, &str)> {
    let tag_start = pos + input.get(pos..)?.find('<')?;
    let tag_end = tag_start + input.get(tag_start..)?.find('>')? + 1;
    Some((tag_start, tag_end, input.get(tag_start..tag_end)?))
}

fn is_open_g(tag: &str) -> bool {
    tag.starts_with("<g ") || tag.starts_with("<g>")
}

/// Extracts every top-level `<g id="...">...</g>` fragment from a pack's `sprites.svg`.
fn index_sprites(svg: &str) -> HashMap<String, SpriteFragment> {
    let mut out = HashMap::new();
    let mut pos = 0;
    let mut depth: usize = 0;

    while let Some((_, tag_end, tag)) = next_xml_tag(svg, pos) {
        pos = tag_end;
        if is_open_g(tag) {
            let self_closing = tag.ends_with("/>");
            if depth == 0
                && !self_closing
                && let Some(id) = extract_attr(tag, "id")
                && let Some((body_end, next_pos)) = find_matching_g_close(svg, tag_end)
            {
                let view_box = extract_attr(tag, "data-box").unwrap_or("0 0 132 100").to_owned();
                let body = svg.get(tag_end..body_end).unwrap_or("").to_owned();
                out.insert(id.to_owned(), SpriteFragment { view_box, body });
                pos = next_pos;
                continue;
            }
            if !self_closing {
                depth = depth.saturating_add(1);
            }
        } else if tag.starts_with("</g") {
            depth = depth.saturating_sub(1);
        }
    }

    out
}

fn find_matching_g_close(svg: &str, start: usize) -> Option<(usize, usize)> {
    let mut pos = start;
    let mut depth: usize = 1;
    while let Some((tag_start, tag_end, tag)) = next_xml_tag(svg, pos) {
        pos = tag_end;
        if is_open_g(tag) && !tag.ends_with("/>") {
            depth = depth.saturating_add(1);
        } else if tag.starts_with("</g") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some((tag_start, tag_end));
            }
        }
    }
    None
}

fn materialize_svg_stream(input: &str, ctx: &SvgMaterializeCtx<'_>, inject_backdrop_size: bool) -> String {
    let mut out = String::with_capacity(input.len() + 256);
    let mut scope_stack: Vec<HashMap<String, String>> = Vec::new();
    let mut pos = 0;

    while let Some((tag_start, tag_end, tag)) = next_xml_tag(input, pos) {
        if let Some(text) = input.get(pos..tag_start) {
            out.push_str(text);
        }
        pos = tag_end;

        if tag.starts_with("</g") {
            scope_stack.pop();
            out.push_str(tag);
        } else if tag.starts_with("</") || tag.starts_with("<?") || tag.starts_with("<!") {
            out.push_str(tag);
        } else {
            if is_open_g(tag) && !tag.ends_with("/>") {
                scope_stack.push(parse_inline_css_vars(tag));
            }
            out.push_str(&process_open_tag(tag, ctx, &scope_stack, inject_backdrop_size));
        }
    }

    if let Some(rest) = input.get(pos..) {
        out.push_str(rest);
    }
    out
}

fn process_open_tag(
    tag: &str,
    ctx: &SvgMaterializeCtx<'_>,
    scope_stack: &[HashMap<String, String>],
    inject_backdrop_size: bool,
) -> String {
    let mut current = tag.to_owned();

    if inject_backdrop_size && current.starts_with("<svg ") && !current.contains(" width=") {
        current = inject_attr(&current, "width=\"784\" height=\"376\"");
    }

    if let Some(classes) = extract_attr(&current, "class").map(str::to_owned) {
        if should_hide_classes(&classes, ctx) {
            current = inject_attr(&current, "display=\"none\"");
        }
        if classes.split_whitespace().any(|c| c == "leg") {
            current = apply_farm_leg_rotation(&current, &classes, ctx.gait_deg);
        }
    }

    if current.contains("var(") {
        current = rewrite_css_calls(&current, "var(", |inner, out| {
            let (name, fallback) = inner
                .split_once(',')
                .map_or((inner.trim(), None), |(n, fb)| (n.trim(), Some(fb.trim())));
            out.push_str(
                lookup_var(name, ctx.vars, scope_stack)
                    .or(fallback)
                    .unwrap_or("#888888"),
            );
        });
    }
    if current.contains("color-mix(") {
        current = rewrite_css_calls(&current, "color-mix(", |inner, out| {
            out.push_str(eval_color_mix(inner).as_deref().unwrap_or("#2a6a34"));
        });
    }

    current
}

fn should_hide_classes(classes: &str, ctx: &SvgMaterializeCtx<'_>) -> bool {
    let mut kf = (false, false);
    let mut sky = (false, false);
    let mut load = (false, false);
    let mark = |gate: &mut (bool, bool), active: bool| {
        gate.0 = true;
        gate.1 |= active;
    };

    for token in classes.split_whitespace() {
        match token {
            "kf1" => mark(&mut kf, !ctx.kf_second),
            "kf2" => mark(&mut kf, ctx.kf_second),
            "sky-day" => mark(&mut sky, !ctx.night),
            "sky-night" => mark(&mut sky, ctx.night),
            "h-calm" | "l-sun" | "s-moderate" => mark(&mut load, ctx.load == SceneLoadLevel::Calm),
            "h-busy" | "l-overcast" | "s-high" => mark(&mut load, ctx.load == SceneLoadLevel::Busy),
            "h-held" | "l-rain" | "s-catastrophic" => mark(&mut load, ctx.load == SceneLoadLevel::Held),
            "s-up" => mark(&mut load, ctx.load != SceneLoadLevel::Calm),
            _ => {}
        }
    }

    (kf.0 && !kf.1) || (sky.0 && !sky.1) || (load.0 && !load.1)
}

fn apply_farm_leg_rotation(tag: &str, classes: &str, gait_deg: f64) -> String {
    let Some(base_deg) = extract_attr(tag, "style").and_then(parse_angle_var) else {
        return tag.to_owned();
    };
    let sign = if classes.split_whitespace().any(|c| c == "leg-nf" || c == "leg-fh") {
        1.0
    } else {
        -1.0
    };
    inject_attr(tag, &format!("transform=\"rotate({:.1})\"", base_deg + sign * gait_deg))
}

fn parse_angle_var(style: &str) -> Option<f64> {
    let after = style.get(style.find("--a:")? + 4..)?.trim_start();
    let token = after.split(';').next()?.trim();
    token.strip_suffix("deg").unwrap_or(token).trim().parse::<f64>().ok()
}

fn parse_inline_css_vars(tag: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(style) = extract_attr(tag, "style") else {
        return map;
    };
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let (key, val) = (k.trim(), v.trim());
            if key.starts_with("--") && !val.is_empty() {
                map.insert(key.to_owned(), val.to_owned());
            }
        }
    }
    map
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let mut pos = 0;
    while let Some(rel) = tag.get(pos..).and_then(|s| s.find(name)) {
        let start = pos + rel;
        let prev_ok = start == 0 || bytes.get(start.saturating_sub(1)).is_some_and(u8::is_ascii_whitespace);
        let after_name = start + name.len();
        if prev_ok && let Some(rest) = tag.get(after_name..) {
            for (open, close) in [("=\"", '"'), ("='", '\'')] {
                if let Some(after_eq) = rest.strip_prefix(open)
                    && let Some(end) = after_eq.find(close)
                {
                    return after_eq.get(..end);
                }
            }
        }
        pos = after_name;
    }
    None
}

fn inject_attr(tag: &str, attr: &str) -> String {
    if let Some(prefix) = tag.strip_suffix("/>") {
        format!("{prefix} {attr}/>")
    } else if let Some(prefix) = tag.strip_suffix('>') {
        format!("{prefix} {attr}>")
    } else {
        tag.to_owned()
    }
}

fn rewrite_css_calls(input: &str, prefix: &str, mut eval: impl FnMut(&str, &mut String)) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;

    while let Some(rel) = input.get(pos..).and_then(|s| s.find(prefix)) {
        let start = pos + rel;
        if let Some(before) = input.get(pos..start) {
            out.push_str(before);
        }
        let body_start = start + prefix.len();
        let Some(end_rel) = input.get(body_start..).and_then(|s| s.find(')')) else {
            if let Some(rest) = input.get(start..) {
                out.push_str(rest);
            }
            return out;
        };
        eval(input.get(body_start..body_start + end_rel).unwrap_or(""), &mut out);
        pos = body_start + end_rel + 1;
    }

    if let Some(rest) = input.get(pos..) {
        out.push_str(rest);
    }
    out
}

fn lookup_var<'a>(
    name: &str,
    base_vars: &'a HashMap<String, String>,
    scope_stack: &'a [HashMap<String, String>],
) -> Option<&'a str> {
    scope_stack
        .iter()
        .rev()
        .find_map(|scope| scope.get(name))
        .or_else(|| base_vars.get(name))
        .map(String::as_str)
}

fn eval_color_mix(expr: &str) -> Option<String> {
    let mut parts = expr.split(',');
    let _space = parts.next()?;
    let c1_part = parts.next()?.trim();
    let c2_part = parts.next()?.trim();

    let mut c1_tokens = c1_part.split_whitespace();
    let c1_hex = c1_tokens.next()?;
    let pct = c1_tokens
        .next()
        .and_then(|t| t.strip_suffix('%'))
        .unwrap_or("50")
        .parse::<u16>()
        .ok()?
        .min(100);
    let c2_hex = c2_part.split_whitespace().next()?;

    let (r1, g1, b1) = parse_hex_rgb(c1_hex)?;
    let (r2, g2, b2) = parse_hex_rgb(c2_hex)?;

    let mix = |a: u8, b: u8| -> u8 {
        let weighted = u16::from(a) * pct + u16::from(b) * (100 - pct) + 50;
        u8::try_from((weighted / 100).min(255)).unwrap_or(0)
    };
    Some(format!("#{:02x}{:02x}{:02x}", mix(r1, r2), mix(g1, g2), mix(b1, b2)))
}

fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#')?;
    match s.len() {
        3 => Some((
            u8::from_str_radix(s.get(0..1)?, 16).ok()? * 17,
            u8::from_str_radix(s.get(1..2)?, 16).ok()? * 17,
            u8::from_str_radix(s.get(2..3)?, 16).ok()? * 17,
        )),
        6 => Some((
            u8::from_str_radix(s.get(0..2)?, 16).ok()?,
            u8::from_str_radix(s.get(2..4)?, 16).ok()?,
            u8::from_str_radix(s.get(4..6)?, 16).ok()?,
        )),
        _ => None,
    }
}
