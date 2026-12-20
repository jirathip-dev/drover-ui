//! Procedural Farm Ranch SVG environment ported from `dist/scene.js`
//! (sky, drifting clouds, night Milky Way/stars/moon, noise hills, barn,
//! wind-swaying tree canopies, paddock fence, swaying grass tufts, storm rain & fog).

use std::f64::consts::TAU;
use std::fmt::Write as _;

use super::SceneLoadLevel;

/// Number of cached animation frames across one full Farm wind cycle (`5.2s`).
pub(crate) const FARM_WIND_FRAMES: usize = 12;

const WIND_PERIOD: f64 = 5.2;
const WIND_CANOPY: f64 = 2.8;
const WIND_GRASS: f64 = 2.1;

struct FarmPalette {
    sky1: &'static str,
    sky2: &'static str,
    hills: [&'static str; 4],
    ground_stops: [&'static str; 3],
    wash: &'static str,
    light_wash: &'static str,
    shadow: &'static str,
    stone: &'static str,
    barn: &'static str,
    roof: &'static str,
    door: &'static str,
    window: &'static str,
    trunk: &'static str,
    leaf1: &'static str,
    leaf2: &'static str,
    leaf_hi: &'static str,
    post: &'static str,
    post_hi: &'static str,
    rail: &'static str,
    rail_hi: &'static str,
    cloud: &'static str,
    cloud_op: &'static str,
    grass: &'static str,
    fog: &'static str,
}

const DAY_PAL: FarmPalette = FarmPalette {
    sky1: "#388fc4",
    sky2: "#8ebbc6",
    hills: ["#a9c9bf", "#9fb9a5", "#8aab88", "#79966d"],
    ground_stops: ["#bcc17b", "#8e9c58", "#485e3b"],
    wash: "#ffeeab",
    light_wash: "#d2c48c",
    shadow: "#334c2e",
    stone: "#e8e3b3",
    barn: "#a86e52",
    roof: "#536456",
    door: "#344635",
    window: "#e5dfb8",
    trunk: "#776745",
    leaf1: "#859b5c",
    leaf2: "#66874f",
    leaf_hi: "#b0b67b",
    post: "#9c916a",
    post_hi: "#e2d7ac",
    rail: "#8b825d",
    rail_hi: "#d6c99f",
    cloud: "#e3f1e9",
    cloud_op: "0.24",
    grass: "#aeb57a",
    fog: "#dfe6e8",
};

const NIGHT_PAL: FarmPalette = FarmPalette {
    sky1: "#121a32",
    sky2: "#3c4961",
    hills: ["#617484", "#586c78", "#4c666a", "#425b5a"],
    ground_stops: ["#63746a", "#415d55", "#273f3e"],
    wash: "#bbcfe4",
    light_wash: "#789085",
    shadow: "#172e32",
    stone: "#b9c3b1",
    barn: "#705b58",
    roof: "#344b50",
    door: "#182d35",
    window: "#ceb581",
    trunk: "#3c4c4a",
    leaf1: "#557068",
    leaf2: "#405e59",
    leaf_hi: "#96aea0",
    post: "#73847f",
    post_hi: "#d0dbd4",
    rail: "#6b7d75",
    rail_hi: "#c4d6e0",
    cloud: "#a6b6c6",
    cloud_op: "0.08",
    grass: "#90a397",
    fog: "#4f5b68",
};

fn noise(i: i64, s: i64) -> f64 {
    let n = i
        .cast_unsigned()
        .wrapping_mul(1_664_525)
        .wrapping_add(s.cast_unsigned().wrapping_mul(1_013_904_223));
    let mixed = (n ^ (n >> 13)).wrapping_mul(1_274_126_177) % 65_536;
    let bucket = u16::try_from(mixed).unwrap_or(0);
    f64::from(bucket) / 65_535.0
}

fn wind_phase(t: f64) -> f64 {
    (t * TAU) / WIND_PERIOD
}

fn canopy_anchor(x: f64) -> f64 {
    ((x.rem_euclid(390.0)) / 390.0) * TAU * 0.7
}

fn sway(t: f64, anchor: f64, amp: f64) -> f64 {
    let p = wind_phase(t);
    amp * (0.74 * (p + anchor).sin() + 0.26 * (1.93 * p + anchor * 1.7).sin())
}

fn bend(t: f64, x: f64, amp: f64) -> f64 {
    let p = wind_phase(t);
    amp * (0.8 * (p - x * 0.028).sin() + 0.2 * (1.9 * p - x * 0.011).sin())
}

/// Renders one frame of the procedural Farm Ranch SVG backdrop (`viewBox="0 100 780 220"`).
#[must_use]
pub(crate) fn build_farm_backdrop_svg(
    load_level: SceneLoadLevel,
    night: bool,
    paused: bool,
    frame_idx: usize,
) -> String {
    let pal = if night { &NIGHT_PAL } else { &DAY_PAL };
    let storm = load_level == SceneLoadLevel::Held;
    let wind = match load_level {
        SceneLoadLevel::Calm => 0.18,
        SceneLoadLevel::Busy => 0.45,
        SceneLoadLevel::Held => 0.85,
    };
    let mult = 1.0 + 2.0 * wind;
    let frame_u16 = u16::try_from(frame_idx % FARM_WIND_FRAMES).unwrap_or(0);
    let total_u16 = u16::try_from(FARM_WIND_FRAMES).unwrap_or(12);
    let t = (f64::from(frame_u16) / f64::from(total_u16)) * WIND_PERIOD;

    let mut out = String::with_capacity(28_000);
    write_farm_header(&mut out, pal, night, storm);
    if night {
        write_night_sky(&mut out, t, storm);
    }
    write_clouds(&mut out, pal, t, mult, storm);
    write_hills(&mut out, pal);
    write_meadow_and_barn(&mut out, pal);
    write_trees(&mut out, pal, t, mult);
    write_fence(&mut out, pal);
    write_grass(&mut out, pal, t, mult);
    out.push_str(r#"<rect x="0" y="100" width="780" height="220" fill="url(#wash)"/>"#);

    if storm {
        write_storm_rain(&mut out, frame_u16);
    }
    if paused {
        write!(
            out,
            r#"<rect x="0" y="100" width="780" height="220" fill="{}" opacity="0.34"/>"#,
            pal.fog
        )
        .unwrap_or(());
    }
    out.push_str("</svg>");
    out
}

fn write_farm_header(out: &mut String, pal: &FarmPalette, night: bool, storm: bool) {
    let (sky1, sky2) = match (night, storm) {
        (false, true) => ("#1d2530", "#4f5a63"),
        (true, true) => ("#0b0f1a", "#262d38"),
        _ => (pal.sky1, pal.sky2),
    };
    let [g0, g1, g2] = pal.ground_stops;
    write!(
        out,
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 100 780 220" width="780" height="220">"#,
            r#"<defs>"#,
            r#"<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">"#,
            r#"<stop offset="0" stop-color="{sky1}"/><stop offset="1" stop-color="{sky2}"/>"#,
            r#"</linearGradient>"#,
            r#"<linearGradient id="hgr" gradientUnits="userSpaceOnUse" x1="0" y1="220" x2="0" y2="330">"#,
            r#"<stop offset="0" stop-color="{g0}"/><stop offset=".55" stop-color="{g1}"/><stop offset="1" stop-color="{g2}"/>"#,
            r#"</linearGradient>"#,
            r#"<linearGradient id="wash" gradientUnits="userSpaceOnUse" x1="0" y1="100" x2="390" y2="330">"#,
            r#"<stop offset="0" stop-color="{w}" stop-opacity=".06"/><stop offset="1" stop-color="{w}" stop-opacity="0"/>"#,
            r#"</linearGradient>"#,
            r#"</defs>"#,
            r#"<rect x="0" y="100" width="780" height="220" fill="url(#sky)"/>"#
        ),
        sky1 = sky1,
        sky2 = sky2,
        g0 = g0,
        g1 = g1,
        g2 = g2,
        w = pal.wash,
    ).unwrap_or(());
}

fn write_night_sky(out: &mut String, t: f64, storm: bool) {
    let sky_op = if storm { "0.35" } else { "1" };
    let drift_x = (t * 2.2) % 390.0;
    write!(out, r#"<g opacity="{sky_op}">"#).unwrap_or(());
    for tile in [0_i32, 390] {
        let base = f64::from(tile);
        for band in 0_u8..5 {
            let sw = 54 - usize::from(band) * 8;
            write!(
                out,
                r##"<path d="M{:.1} 230 Q{:.1} 145 {:.1} 96" fill="none" stroke="#bab8db" stroke-opacity="0.03" stroke-width="{sw}" stroke-linecap="round"/>"##,
                base - 40.0 + drift_x * 0.15,
                base + 110.0 + drift_x * 0.15,
                base + 290.0 + drift_x * 0.15,
            ).unwrap_or(());
        }
        for i in 0_i64..70 {
            let r = 0.45 + noise(i, 7) * 0.75;
            let op = 0.30 + 0.45 * noise(i, 9);
            let x = (base + f64::from(i32::try_from(i).unwrap_or(0)) * 5.6 + noise(i, 8) * 5.0 + drift_x * 0.2)
                .rem_euclid(780.0);
            let y = 104.0 + noise(i, 3) * 116.0;
            write!(
                out,
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="{r:.2}" fill="#e7e5f4" opacity="{op:.2}"/>"##
            )
            .unwrap_or(());
        }
    }
    // Crescent moon
    out.push_str(r##"<circle cx="640" cy="134" r="14" fill="#d3dfeb" opacity="0.88"/>"##);
    out.push_str(r##"<circle cx="635" cy="130" r="13" fill="#18223b"/>"##);
    out.push_str("</g>");
}

fn write_clouds(out: &mut String, pal: &FarmPalette, t: f64, mult: f64, storm: bool) {
    let op = if storm { "0.14" } else { pal.cloud_op };
    let drift = (t * 14.0 * mult) % 780.0;
    write!(out, r#"<g fill="{}" opacity="{op}">"#, pal.cloud).unwrap_or(());
    for copy in [0.0_f64, 780.0] {
        for i in 0_i64..6 {
            let x = f64::from(i32::try_from(i).unwrap_or(0)) * 130.0 + 45.0 + copy - drift;
            let y = 116.0 + noise(i, 30) * 54.0;
            for j in 0_i64..5 {
                let cx = x + f64::from(i32::try_from(j).unwrap_or(0)) * 13.0;
                let cy = y - noise(j, i) * 8.0;
                let ry = 5.0 + noise(j, 2) * 5.0;
                write!(out, r#"<ellipse cx="{cx:.1}" cy="{cy:.1}" rx="19" ry="{ry:.1}"/>"#).unwrap_or(());
            }
        }
    }
    out.push_str("</g>");
}

fn write_hills(out: &mut String, pal: &FarmPalette) {
    for (band_idx, fill) in pal.hills.iter().enumerate() {
        let seed_band = i64::try_from(band_idx).unwrap_or(0);
        let depth = f64::from(u8::try_from(band_idx).unwrap_or(0));
        out.push_str(r#"<path d="M-20 330"#);
        for i in -1_i64..=24 {
            let x = i * 35;
            let y = 152.0 + depth * 25.0 + noise(i, seed_band + 17) * 30.0;
            write!(out, " L{x} {y:.1}").unwrap_or(());
        }
        write!(out, r#" L820 330 Z" fill="{fill}"/>"#).unwrap_or(());
    }
}

fn write_meadow_and_barn(out: &mut String, pal: &FarmPalette) {
    out.push_str(r#"<path d="M-20 256 Q220 226 420 258 Q610 282 800 252 L800 330 L-20 330 Z" fill="url(#hgr)"/>"#);
    for i in 0_i32..5 {
        let x = f64::from(i) * 180.0 - 40.0;
        write!(
            out,
            r#"<path d="M{:.1} 256 Q{:.1} 290 {:.1} 330 L{:.1} 330 Q{:.1} 292 {:.1} 256 Z" fill="{}" opacity="0.16"/>"#,
            x + 110.0,
            x + 55.0,
            x + 140.0,
            x + 185.0,
            x + 82.0,
            x + 128.0,
            pal.light_wash,
        )
        .unwrap_or(());
        write!(
            out,
            r#"<path d="M{:.1} 274 Q{:.1} 302 {:.1} 330 L{:.1} 330 Q{:.1} 300 {:.1} 274 Z" fill="{}" opacity="0.11"/>"#,
            x + 20.0,
            x - 10.0,
            x + 70.0,
            x + 30.0,
            x - 24.0,
            x,
            pal.shadow,
        )
        .unwrap_or(());
    }
    for i in 0_i64..60 {
        let x = f64::from(i32::try_from(i).unwrap_or(0)) * 13.0 + noise(i, 8) * 10.0;
        let y = 266.0 + noise(i, 19) * 52.0;
        let rx = 0.5 + noise(i, 2) * 0.9;
        write!(
            out,
            r#"<ellipse cx="{x:.1}" cy="{y:.1}" rx="{rx:.1}" ry="0.4" fill="{}" opacity="0.14"/>"#,
            pal.stone
        )
        .unwrap_or(());
    }
    // Center barn silhouette
    write!(
        out,
        concat!(
            r#"<path d="M353 243 L380 219 L410 242 L410 279 L353 279 Z" fill="{bn}"/>"#,
            r#"<path d="M348 245 L380 215 L416 243 L409 246 L380 224 L355 248 Z" fill="{rf}"/>"#,
            r#"<rect x="375" y="252" width="14" height="27" fill="{dr}"/>"#,
            r#"<rect x="375" y="235" width="9" height="9" fill="{wn}" opacity="0.82"/>"#
        ),
        bn = pal.barn,
        rf = pal.roof,
        dr = pal.door,
        wn = pal.window,
    )
    .unwrap_or(());
}

fn write_trees(out: &mut String, pal: &FarmPalette, t: f64, mult: f64) {
    const TREES: [(f64, f64, f64); 7] = [
        (38.0, 224.0, 1.05),
        (162.0, 256.0, 0.48),
        (252.0, 258.0, 0.42),
        (446.0, 255.0, 0.52),
        (560.0, 230.0, 1.0),
        (680.0, 258.0, 0.45),
        (748.0, 226.0, 1.08),
    ];
    for &(tx, ty, sc) in &TREES {
        write!(
            out,
            r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}"/>"#,
            tx - 2.0 * sc,
            ty - 8.0 * sc,
            4.0 * sc,
            45.0 * sc,
            pal.trunk,
        )
        .unwrap_or(());
        let base_a = canopy_anchor(tx);
        for k in 0_u8..4 {
            let a = base_a + f64::from(k) * 0.5 + 0.35;
            let horiz = sway(t, a, WIND_CANOPY * sc * mult);
            let vert = sway(t, a + 1.9, 0.5 * sc * mult);
            write!(out, r#"<g transform="translate({horiz:.1} {vert:.1})">"#).unwrap_or(());
            for i in 0_i64..20 {
                if usize::try_from(i % 4).unwrap_or(0) != usize::from(k) {
                    continue;
                }
                let dx = (noise(i, 20) - 0.5) * 46.0 * sc;
                let dy = (noise(i, 7) - 0.5) * 34.0 * sc;
                let fill = if i % 3 == 0 { pal.leaf1 } else { pal.leaf2 };
                write!(
                    out,
                    r#"<ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" fill="{fill}" opacity="0.9"/>"#,
                    tx + dx,
                    ty + dy,
                    9.0 * sc,
                    11.0 * sc,
                )
                .unwrap_or(());
                write!(
                    out,
                    r#"<ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" fill="{}" opacity="0.12"/>"#,
                    tx + dx - 2.0 * sc,
                    ty + dy - 3.0 * sc,
                    5.0 * sc,
                    4.0 * sc,
                    pal.leaf_hi,
                )
                .unwrap_or(());
            }
            out.push_str("</g>");
        }
    }
}

fn write_fence(out: &mut String, pal: &FarmPalette) {
    for i in 0_i32..16 {
        let x = i * 52;
        write!(
            out,
            r#"<rect x="{x}" y="249" width="6" height="44" fill="{}"/><rect x="{}" y="249" width="1.4" height="44" fill="{}" opacity="0.5"/>"#,
            pal.post,
            x + 1,
            pal.post_hi,
        ).unwrap_or(());
    }
    for dy in [4_i32, 22] {
        let y = 256 + dy;
        write!(
            out,
            r#"<rect x="-10" y="{y}" width="800" height="5" fill="{}"/><rect x="-10" y="{y}" width="800" height="1.3" fill="{}" opacity="0.8"/>"#,
            pal.rail, pal.rail_hi,
        ).unwrap_or(());
    }
}

fn write_grass(out: &mut String, pal: &FarmPalette, t: f64, mult: f64) {
    write!(
        out,
        r#"<g fill="none" stroke="{}" stroke-opacity="0.52" stroke-width="0.9">"#,
        pal.grass
    )
    .unwrap_or(());
    for i in 0_i64..86 {
        let x = f64::from(i32::try_from(i).unwrap_or(0)) * 9.2;
        let y = 296.0 + noise(i, 43) * 22.0;
        let lean = bend(t, x, WIND_GRASS * mult);
        out.push_str(r#"<path d=""#);
        for k in 0_u8..3 {
            let bx = x + f64::from(k) * 2.1;
            let h = 8.0 + noise(i, 4) * 4.5;
            write!(
                out,
                "M{bx:.1} {y:.1} Q{:.1} {:.1} {:.1} {:.1} ",
                bx + lean * 0.45 - 0.8,
                y - h * 0.55,
                bx + lean - 2.0,
                y - h,
            )
            .unwrap_or(());
        }
        out.push_str(r#""/>"#);
    }
    out.push_str("</g>");
}

fn write_storm_rain(out: &mut String, frame: u16) {
    let shift_x = f64::from((frame * 9) % 40);
    let shift_y = f64::from((frame * 13) % 36);
    out.push_str(r##"<g stroke="#d8e6f5" stroke-opacity="0.42" stroke-width="1.0">"##);
    for col in 0_i32..24 {
        for row in 0_i32..6 {
            let x = f64::from(col) * 34.0 + f64::from(row % 2) * 17.0 - shift_x;
            let y = 100.0 + f64::from(row) * 38.0 + shift_y;
            write!(
                out,
                r#"<line x1="{x:.1}" y1="{y:.1}" x2="{:.1}" y2="{:.1}"/>"#,
                x - 4.0,
                y + 15.0
            )
            .unwrap_or(());
        }
    }
    out.push_str("</g>");
}
