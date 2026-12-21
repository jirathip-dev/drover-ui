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

/// Default horse coat variables matching `dist/scene.js` (`lookStyle` fallback) plus ranch coats.
const FARM_COATS: [[(&str, &str); 4]; 6] = [
    [
        ("--c", "#c89a56"),
        ("--d", "#a37a3c"),
        ("--m", "#e8dcc0"),
        ("--b", "#efe7dc"),
    ],
    [
        ("--c", "#8f5934"),
        ("--d", "#6d4123"),
        ("--m", "#2d231c"),
        ("--b", "#e8dec8"),
    ],
    [
        ("--c", "#b58b66"),
        ("--d", "#8d6748"),
        ("--m", "#f2ead8"),
        ("--b", "#f4ede0"),
    ],
    [
        ("--c", "#5c4d43"),
        ("--d", "#3e332c"),
        ("--m", "#231d19"),
        ("--b", "#d6cfc2"),
    ],
    [
        ("--c", "#b86b42"),
        ("--d", "#914f2d"),
        ("--m", "#46291a"),
        ("--b", "#efe2ce"),
    ],
    [
        ("--c", "#9da0a4"),
        ("--d", "#74787d"),
        ("--m", "#ebeef0"),
        ("--b", "#f3f5f6"),
    ],
];

#[derive(Debug, Default, Deserialize)]
struct RawPackTheme {
    #[serde(default)]
    actions: HashMap<String, String>,
    #[serde(default)]
    rail: RawRail,
    #[serde(default)]
    loading: Option<String>,
    #[serde(default)]
    looks: Vec<HashMap<String, String>>,
    #[serde(default)]
    plants: Vec<HashMap<String, String>>,
    #[serde(default)]
    words: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawRail {
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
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

/// Populates pack-specific CSS custom properties for a sprite or backdrop.
pub(crate) fn populate_pack_vars(
    pack: PackId,
    assets: &PackAssets,
    key_hash: u32,
    fk_hex: &str,
    load: SceneLoadLevel,
) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    vars.insert("--fk".to_owned(), fk_hex.to_owned());

    if pack == PackId::Farm {
        let coat_idx = usize::try_from(key_hash).unwrap_or(0) % FARM_COATS.len();
        if let Some(coat) = FARM_COATS.get(coat_idx) {
            for (k, v) in coat {
                vars.insert((*k).to_owned(), (*v).to_owned());
            }
        }
    } else if !assets.looks.is_empty() {
        let idx = usize::try_from(key_hash).unwrap_or(0) % assets.looks.len();
        if let Some(look) = assets.looks.get(idx) {
            for (k, v) in look {
                if k.starts_with("--") {
                    vars.insert(k.clone(), v.clone());
                }
            }
        }
    }

    if !assets.plants.is_empty() {
        let idx = usize::try_from(key_hash).unwrap_or(0) % assets.plants.len();
        if let Some(plant) = assets.plants.get(idx) {
            for (k, v) in plant {
                if k.starts_with("--") {
                    vars.insert(k.clone(), v.clone());
                }
            }
        }
    }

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

/// Extracts every top-level `<g id="...">...</g>` fragment from a pack's `sprites.svg`.
fn index_sprites(svg: &str) -> HashMap<String, SpriteFragment> {
    let mut out = HashMap::new();
    let mut pos = 0;
    let mut depth: usize = 0;

    while let Some(rel) = svg.get(pos..).and_then(|s| s.find('<')) {
        let tag_start = pos + rel;
        let Some(end_rel) = svg.get(tag_start..).and_then(|s| s.find('>')) else {
            break;
        };
        let tag_end = tag_start + end_rel + 1;
        let tag = svg.get(tag_start..tag_end).unwrap_or("");
        pos = tag_end;

        if tag.starts_with("<g ") || tag.starts_with("<g>") {
            let self_closing = tag.ends_with("/>");
            if depth == 0
                && !self_closing
                && let Some(id) = extract_attr(tag, "id")
            {
                let view_box = extract_attr(tag, "data-box").unwrap_or("0 0 132 100").to_owned();
                if let Some((body_end, next_pos)) = find_matching_g_close(svg, tag_end) {
                    let inner = svg.get(tag_end..body_end).unwrap_or("");
                    out.insert(
                        id.to_owned(),
                        SpriteFragment {
                            view_box,
                            body: inner.to_owned(),
                        },
                    );
                    pos = next_pos;
                    continue;
                }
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
    while let Some(rel) = svg.get(pos..).and_then(|s| s.find('<')) {
        let tag_start = pos + rel;
        let end_rel = svg.get(tag_start..)?.find('>')?;
        let tag_end = tag_start + end_rel + 1;
        let tag = svg.get(tag_start..tag_end)?;
        pos = tag_end;

        if (tag.starts_with("<g ") || tag.starts_with("<g>")) && !tag.ends_with("/>") {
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

    while let Some(rel) = input.get(pos..).and_then(|s| s.find('<')) {
        let tag_start = pos + rel;
        if let Some(text) = input.get(pos..tag_start) {
            out.push_str(text);
        }
        let Some(end_rel) = input.get(tag_start..).and_then(|s| s.find('>')) else {
            if let Some(rest) = input.get(tag_start..) {
                out.push_str(rest);
            }
            return out;
        };
        let tag_end = tag_start + end_rel + 1;
        let tag = input.get(tag_start..tag_end).unwrap_or("");
        pos = tag_end;

        if tag.starts_with("</g") {
            scope_stack.pop();
            out.push_str(tag);
            continue;
        }
        if tag.starts_with("</") || tag.starts_with("<?") || tag.starts_with("<!") {
            out.push_str(tag);
            continue;
        }

        let is_g = tag.starts_with("<g ") || tag.starts_with("<g>");
        let self_closing = tag.ends_with("/>");
        if is_g && !self_closing {
            let scoped = parse_inline_css_vars(tag);
            scope_stack.push(scoped);
        }

        let processed = process_open_tag(tag, ctx, &scope_stack, inject_backdrop_size);
        out.push_str(&processed);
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
        current = resolve_css_vars(&current, ctx.vars, scope_stack);
    }
    if current.contains("color-mix(") {
        current = resolve_color_mix(&current);
    }

    current
}

fn should_hide_classes(classes: &str, ctx: &SvgMaterializeCtx<'_>) -> bool {
    let mut has_kf = false;
    let mut kf_match = false;
    let mut has_sky = false;
    let mut sky_match = false;
    let mut has_load = false;
    let mut load_match = false;

    for token in classes.split_whitespace() {
        match token {
            "kf1" => {
                has_kf = true;
                if !ctx.kf_second {
                    kf_match = true;
                }
            }
            "kf2" => {
                has_kf = true;
                if ctx.kf_second {
                    kf_match = true;
                }
            }
            "sky-day" => {
                has_sky = true;
                if !ctx.night {
                    sky_match = true;
                }
            }
            "sky-night" => {
                has_sky = true;
                if ctx.night {
                    sky_match = true;
                }
            }
            "h-calm" | "l-sun" | "s-moderate" => {
                has_load = true;
                if ctx.load == SceneLoadLevel::Calm {
                    load_match = true;
                }
            }
            "h-busy" | "l-overcast" | "s-high" => {
                has_load = true;
                if ctx.load == SceneLoadLevel::Busy {
                    load_match = true;
                }
            }
            "h-held" | "l-rain" | "s-catastrophic" => {
                has_load = true;
                if ctx.load == SceneLoadLevel::Held {
                    load_match = true;
                }
            }
            "s-up" => {
                has_load = true;
                if ctx.load != SceneLoadLevel::Calm {
                    load_match = true;
                }
            }
            _ => {}
        }
    }

    (has_kf && !kf_match) || (has_sky && !sky_match) || (has_load && !load_match)
}

fn apply_farm_leg_rotation(tag: &str, classes: &str, gait_deg: f64) -> String {
    let Some(style_val) = extract_attr(tag, "style") else {
        return tag.to_owned();
    };
    let Some(base_deg) = parse_angle_var(style_val) else {
        return tag.to_owned();
    };
    let sign = if classes.split_whitespace().any(|c| c == "leg-nf" || c == "leg-fh") {
        1.0
    } else {
        -1.0
    };
    let rot = base_deg + sign * gait_deg;
    let attr = format!("transform=\"rotate({rot:.1})\"");
    inject_attr(tag, &attr)
}

fn parse_angle_var(style: &str) -> Option<f64> {
    let pos = style.find("--a:")?;
    let after = style.get(pos + 4..)?.trim_start();
    let token = after.split(';').next()?.trim();
    let num_str = token.strip_suffix("deg").unwrap_or(token).trim();
    num_str.parse::<f64>().ok()
}

fn parse_inline_css_vars(tag: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(style) = extract_attr(tag, "style") else {
        return map;
    };
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let key = k.trim();
            let val = v.trim();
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
            if let Some(after_eq) = rest.strip_prefix("=\"") {
                if let Some(end) = after_eq.find('"') {
                    return after_eq.get(..end);
                }
            } else if let Some(after_eq) = rest.strip_prefix("='")
                && let Some(end) = after_eq.find('\'')
            {
                return after_eq.get(..end);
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

fn resolve_css_vars(
    input: &str,
    base_vars: &HashMap<String, String>,
    scope_stack: &[HashMap<String, String>],
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;

    while let Some(rel) = input.get(pos..).and_then(|s| s.find("var(")) {
        let start = pos + rel;
        if let Some(before) = input.get(pos..start) {
            out.push_str(before);
        }
        let body_start = start + 4;
        let Some(end_rel) = input.get(body_start..).and_then(|s| s.find(')')) else {
            if let Some(rest) = input.get(start..) {
                out.push_str(rest);
            }
            return out;
        };
        let inner = input.get(body_start..body_start + end_rel).unwrap_or("");
        pos = body_start + end_rel + 1;

        let (name, fallback) = match inner.split_once(',') {
            Some((n, fb)) => (n.trim(), Some(fb.trim())),
            None => (inner.trim(), None),
        };
        let resolved = lookup_var(name, base_vars, scope_stack)
            .or(fallback)
            .unwrap_or("#888888");
        out.push_str(resolved);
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
    for scope in scope_stack.iter().rev() {
        if let Some(v) = scope.get(name) {
            return Some(v.as_str());
        }
    }
    base_vars.get(name).map(String::as_str)
}

fn resolve_color_mix(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;

    while let Some(rel) = input.get(pos..).and_then(|s| s.find("color-mix(")) {
        let start = pos + rel;
        if let Some(before) = input.get(pos..start) {
            out.push_str(before);
        }
        let body_start = start + 10;
        let Some(end_rel) = input.get(body_start..).and_then(|s| s.find(')')) else {
            if let Some(rest) = input.get(start..) {
                out.push_str(rest);
            }
            return out;
        };
        let inner = input.get(body_start..body_start + end_rel).unwrap_or("");
        pos = body_start + end_rel + 1;

        if let Some(hex) = eval_color_mix(inner) {
            out.push_str(&hex);
        } else {
            out.push_str("#2a6a34");
        }
    }

    if let Some(rest) = input.get(pos..) {
        out.push_str(rest);
    }
    out
}

fn eval_color_mix(expr: &str) -> Option<String> {
    let mut parts = expr.split(',');
    let _space = parts.next()?;
    let c1_part = parts.next()?.trim();
    let c2_part = parts.next()?.trim();

    let mut c1_tokens = c1_part.split_whitespace();
    let c1_hex = c1_tokens.next()?;
    let pct_str = c1_tokens.next().and_then(|t| t.strip_suffix('%')).unwrap_or("50");
    let pct = pct_str.parse::<u16>().ok()?.min(100);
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
        3 => {
            let r = u8::from_str_radix(s.get(0..1)?, 16).ok()?;
            let g = u8::from_str_radix(s.get(1..2)?, 16).ok()?;
            let b = u8::from_str_radix(s.get(2..3)?, 16).ok()?;
            Some((r * 17, g * 17, b * 17))
        }
        6 => {
            let r = u8::from_str_radix(s.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(s.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(s.get(4..6)?, 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}
