//! Scene mode view model: animated theme-pack backdrops and sprites, repo ordering,
//! day/night & load states, walking/gait motion, and trackpad/swipe gesture navigation.

mod assets;
mod farm;
#[cfg(test)]
mod tests;

use std::f64::consts::PI;

use drover_client::{AskRecord, LaneInfo, QueueEntry, RepoStatus};

use crate::model::theme::{PackId, Palette, RgbaColor};

use self::assets::{
    SvgMaterializeCtx, materialize_backdrop_svg, materialize_sprite_svg, pack_assets, populate_pack_vars,
};
pub(crate) use self::farm::FARM_WIND_FRAMES;

/// Number of quantized horse gait frames for Farm sprites.
pub(crate) const FARM_GAIT_FRAMES: usize = 6;

const SCROLL_BURST_TIMEOUT_MS: u128 = 300;
const SWIPE_CLICK_SUPPRESS_MS: u128 = 400;
const NAV_THRESHOLD_PX: f32 = 40.0;

/// Scene repo paging filter matching `drover.scene-repos` in `dist/scene.js`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SceneRepoMode {
    /// Page only active repos (unpaused, lanes in flight, or open asks), falling back to all if none.
    #[default]
    Active,
    /// Page every configured repo.
    All,
}

impl SceneRepoMode {
    /// Toggles between [`Self::Active`] and [`Self::All`].
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Active => Self::All,
            Self::All => Self::Active,
        }
    }
}

/// Visual load level for a repo's scene environment (weather / fire sign / greenhouse light / kitchen heat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SceneLoadLevel {
    Calm,
    Busy,
    Held,
}

impl SceneLoadLevel {
    /// Short cache key token.
    #[must_use]
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Busy => "busy",
            Self::Held => "held",
        }
    }
}

/// Scene chrome repo-mode toggle pill (`[active N]` / `[all M]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SceneRepoModePill {
    pub(crate) mode: SceneRepoMode,
    pub(crate) label: String,
    pub(crate) next: &'static str,
}

/// Deterministic string hash matching `hashStr` in `dist/scene.js`.
#[must_use]
pub(crate) fn hash_str(s: &str) -> u32 {
    s.chars()
        .fold(7_u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)))
}

/// Returns `true` when `repo` counts as active in Scene mode (unpaused, in flight, or has an open ask).
#[must_use]
pub(crate) fn is_active_scene_repo(repo: &RepoStatus, asks: &[&AskRecord]) -> bool {
    !repo.paused || repo.in_flight > 0 || asks.iter().any(|a| a.repo == repo.name)
}

/// Orders Scene repos identically to `orderedRepos` in `dist/scene.js`:
/// active filter (falling back to all when none active), then unpaused first,
/// most `in_flight`, most `queued`, then ascending name.
#[must_use]
pub(crate) fn ordered_scene_repos<'a>(
    repos: &'a [RepoStatus],
    asks: &[&AskRecord],
    mode: SceneRepoMode,
) -> Vec<&'a RepoStatus> {
    let live: Vec<&RepoStatus> = repos.iter().filter(|r| is_active_scene_repo(r, asks)).collect();
    let mut pick = if mode == SceneRepoMode::All || live.is_empty() {
        repos.iter().collect()
    } else {
        live
    };
    pick.sort_by(|a, b| {
        a.paused
            .cmp(&b.paused)
            .then_with(|| b.in_flight.cmp(&a.in_flight))
            .then_with(|| b.queued.cmp(&a.queued))
            .then_with(|| a.name.cmp(&b.name))
    });
    pick
}

/// Computes the `[active N]` / `[all M]` pill, or `None` when all or zero repos are active.
#[must_use]
pub(crate) fn scene_repo_mode_pill(
    repos: &[RepoStatus],
    asks: &[&AskRecord],
    mode: SceneRepoMode,
) -> Option<SceneRepoModePill> {
    let total = repos.len();
    let live = repos.iter().filter(|r| is_active_scene_repo(r, asks)).count();
    if live == 0 || live == total {
        return None;
    }
    Some(match mode {
        SceneRepoMode::All => SceneRepoModePill {
            mode,
            label: format!("all {total}"),
            next: "active",
        },
        SceneRepoMode::Active => SceneRepoModePill {
            mode,
            label: format!("active {live}"),
            next: "all",
        },
    })
}

/// Computes the repo's visual [`SceneLoadLevel`] matching `dist/scene.js`.
#[must_use]
pub(crate) const fn scene_load_level(repo_asks_count: usize, repo_lanes_count: usize) -> SceneLoadLevel {
    if repo_asks_count > 0 {
        SceneLoadLevel::Held
    } else if repo_lanes_count > 0 {
        SceneLoadLevel::Busy
    } else {
        SceneLoadLevel::Calm
    }
}

/// Returns `true` for lane states actively walking/working in Scene mode.
#[must_use]
pub(crate) fn is_working_lane_state(state: &str) -> bool {
    matches!(state, "starting" | "running" | "working")
}

/// Returns `true` for lane states displayed in the Scene stage.
#[must_use]
pub(crate) fn is_scene_stage_lane(state: &str) -> bool {
    matches!(
        state,
        "starting" | "running" | "working" | "blocked" | "waiting-approval" | "rate-limited"
    )
}

/// Maps a [`LaneInfo`] to its theme-pack action key (`impl`, `fix`, `rev`, `update`, `blocked`, `done`, `idle`).
#[must_use]
pub(crate) fn lane_action_key(lane: &LaneInfo, has_ask: bool) -> &'static str {
    if has_ask || matches!(lane.state.as_str(), "blocked" | "waiting-approval" | "rate-limited") {
        return "blocked";
    }
    if matches!(lane.state.as_str(), "done" | "merged" | "completed") {
        return "done";
    }
    if !is_working_lane_state(&lane.state) {
        return "idle";
    }
    match lane.role.as_deref() {
        Some("review" | "rev") => "rev",
        Some("fix") => "fix",
        Some("update" | "verify" | "docs") => "update",
        _ => "impl",
    }
}

/// Returns a pack-localized word from `theme.json`, falling back to `default`.
#[must_use]
pub(crate) fn pack_word(pack: PackId, key: &str, default: &'static str) -> &'static str {
    pack_assets(pack)
        .and_then(|a| a.words.get(key))
        .map_or(default, String::as_str)
}

/// Computes the hex accent `--fk` color for a repository using the active [`Palette`].
#[must_use]
pub(crate) fn repo_fk_hex(repo_name: &str, palette: &Palette) -> String {
    let tones: [RgbaColor; 5] = [palette.ok, palette.cyan, palette.purple, palette.warn, palette.accent];
    let idx = usize::try_from(hash_str(repo_name)).unwrap_or(0) % tones.len();
    let color = tones.get(idx).copied().unwrap_or(palette.accent);
    let [_, r, g, b] = color.rgb.to_be_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Alternates between `false` (`kf1`) and `true` (`kf2`) every 600ms (matching 1.2s pack keyframe animations).
#[must_use]
pub(crate) fn pack_keyframe_second(elapsed_ms: u128) -> bool {
    ((elapsed_ms / 600) % 2) == 1
}

/// Quantized Farm wind animation frame (`0..FARM_WIND_FRAMES`) over a `5.2s` wind period.
#[must_use]
pub(crate) fn farm_wind_frame(elapsed_ms: u128) -> usize {
    let step = (elapsed_ms / 433) % u128::try_from(FARM_WIND_FRAMES).unwrap_or(12);
    usize::try_from(step).unwrap_or(0)
}

/// Quantized horse leg gait frame (`0..FARM_GAIT_FRAMES`) for a working Farm lane sprite.
#[must_use]
pub(crate) fn farm_gait_frame(elapsed_ms: u128, lane_idx: usize, working: bool) -> usize {
    if !working {
        return 0;
    }
    let idx_ms = u128::try_from(lane_idx).unwrap_or(0).saturating_mul(165);
    let step = ((elapsed_ms.saturating_add(idx_ms)) / 133) % u128::try_from(FARM_GAIT_FRAMES).unwrap_or(6);
    usize::try_from(step).unwrap_or(0)
}

/// Computes the horse leg rotation amplitude (`degrees`) for a quantized gait frame.
#[must_use]
pub(crate) fn farm_gait_degrees(gait_frame: usize, working: bool) -> f64 {
    if !working {
        return 0.0;
    }
    let f = u16::try_from(gait_frame % FARM_GAIT_FRAMES).unwrap_or(0);
    let total = u16::try_from(FARM_GAIT_FRAMES).unwrap_or(6);
    let phase = (f64::from(f) / f64::from(total)) * 2.0 * PI;
    phase.sin() * 16.0
}

/// Computes smooth walking horizontal/vertical bob offset (`(dx_px, dy_px)`) for working sprites,
/// matching `dist/scene.js` (`sin(t*0.5 + i*2.1)*10`, `-|sin(t*pi/0.4 + i*1.3)|*1.5`).
#[must_use]
pub(crate) fn sprite_walk_offset(elapsed_ms: u128, lane_idx: usize, working: bool) -> (f32, f32) {
    if !working {
        return (0.0, 0.0);
    }
    let ms_clamped = u32::try_from(elapsed_ms % 3_600_000).unwrap_or(0);
    let t = f64::from(ms_clamped) / 1000.0;
    let idx = f64::from(u16::try_from(lane_idx % 256).unwrap_or(0));
    let dx = (t * 0.5 + idx * 2.1).sin() * 10.0;
    let gait = (t * PI / 0.4 + idx * 1.3).sin();
    let dy = -gait.abs() * 1.5;
    (f64_to_f32_clamped(dx), f64_to_f32_clamped(dy))
}

fn f64_to_f32_clamped(v: f64) -> f32 {
    let scaled = (v * 10.0).round();
    let tenths = if scaled <= f64::from(i16::MIN) {
        i16::MIN
    } else if scaled >= f64::from(i16::MAX) {
        i16::MAX
    } else {
        // Exact integer in i16 range formatted without `as` casts.
        format!("{scaled:.0}").parse::<i16>().unwrap_or(0)
    };
    f32::from(tenths) / 10.0
}

/// Renders the themed environment SVG backdrop for `pack` (procedural code for `farm`,
/// pack `scene.svg` with animated/load/day-night layers for `bush`/`garden`/`kitchen`).
#[must_use]
pub(crate) fn render_backdrop_svg(
    pack: PackId,
    load: SceneLoadLevel,
    night: bool,
    paused: bool,
    fk_hex: &str,
    frame_idx: usize,
    kf_second: bool,
) -> Option<String> {
    if pack == PackId::Terminal {
        return None;
    }
    if pack == PackId::Farm {
        return Some(farm::build_farm_backdrop_svg(load, night, paused, frame_idx));
    }
    let assets = pack_assets(pack)?;
    let raw_svg = assets.scene_svg?;
    let vars = populate_pack_vars(pack, assets, 0, fk_hex, load);
    let ctx = SvgMaterializeCtx {
        kf_second,
        night,
        load,
        gait_deg: 0.0,
        vars: &vars,
    };
    Some(materialize_backdrop_svg(raw_svg, paused, &ctx))
}

/// Parameters for materializing an animated pack sprite SVG.
pub(crate) struct LaneSpriteSpec<'a> {
    pub(crate) pack: PackId,
    pub(crate) action_key: &'a str,
    pub(crate) lane_name: &'a str,
    pub(crate) fk_hex: &'a str,
    pub(crate) load: SceneLoadLevel,
    pub(crate) kf_second: bool,
    pub(crate) gait_frame: usize,
    pub(crate) working: bool,
}

/// Renders an animated pack sprite SVG for a lane (`width=132, height=100`).
#[must_use]
pub(crate) fn render_lane_sprite_svg(spec: &LaneSpriteSpec<'_>) -> Option<String> {
    let assets = pack_assets(spec.pack)?;
    let sprite_id = assets
        .actions
        .get(spec.action_key)
        .or_else(|| assets.actions.get("impl"))
        .or(assets.loading.as_ref())?;
    let fragment = assets.sprites.get(sprite_id)?;
    let vars = populate_pack_vars(spec.pack, assets, hash_str(spec.lane_name), spec.fk_hex, spec.load);
    let gait_deg = if spec.pack == PackId::Farm {
        farm_gait_degrees(spec.gait_frame, spec.working)
    } else {
        0.0
    };
    let ctx = SvgMaterializeCtx {
        kf_second: spec.kf_second,
        night: false,
        load: spec.load,
        gait_deg,
        vars: &vars,
    };
    Some(materialize_sprite_svg(fragment, 132, 100, &ctx))
}

/// Renders a pack sprite SVG for an idle/empty stage card.
#[must_use]
pub(crate) fn render_idle_sprite_svg(
    pack: PackId,
    repo_name: &str,
    fk_hex: &str,
    load: SceneLoadLevel,
    kf_second: bool,
) -> Option<String> {
    render_lane_sprite_svg(&LaneSpriteSpec {
        pack,
        action_key: "idle",
        lane_name: repo_name,
        fk_hex,
        load,
        kf_second,
        gait_frame: 0,
        working: false,
    })
}

/// Renders a queued-rail sprite SVG for a [`QueueEntry`] (choosing `rail.needs` when blocked).
#[must_use]
pub(crate) fn render_rail_sprite_svg(
    pack: PackId,
    entry: &QueueEntry,
    fk_hex: &str,
    load: SceneLoadLevel,
    kf_second: bool,
) -> Option<String> {
    let assets = pack_assets(pack)?;
    let needs = !entry.blocked_by.is_empty() || entry.waiting.as_deref().is_some_and(|w| w.starts_with("blocked"));
    let sprite_id = if needs {
        assets.rail_needs.as_ref().or(assets.rail_item.as_ref())
    } else {
        assets.rail_item.as_ref()
    }
    .or_else(|| assets.actions.get("idle"))?;
    let fragment = assets.sprites.get(sprite_id)?;
    let key = format!("{}#{}", entry.repo, entry.issue);
    let vars = populate_pack_vars(pack, assets, hash_str(&key), fk_hex, load);
    let ctx = SvgMaterializeCtx {
        kf_second,
        night: false,
        load,
        gait_deg: 0.0,
        vars: &vars,
    };
    Some(materialize_sprite_svg(fragment, 132, 100, &ctx))
}

/// Stateful gesture recognizer for sideways trackpad scroll and horizontal pointer swipe in Scene mode,
/// matching `dist/scene.js` (`wheel` 40px threshold / 300ms burst reset, `pointerdown`/`pointerup` 40px
/// swipe + 400ms trailing-click suppression).
#[derive(Debug, Default)]
pub(crate) struct SceneNavGesture {
    wheel_at_ms: Option<u128>,
    wheel_x: f32,
    wheel_done: bool,
    pointer_down_x: Option<f32>,
    swiped_at_ms: Option<u128>,
}

impl SceneNavGesture {
    /// Processes a scroll event delta in logical pixels (`dx`, `dy`, `shift_held`) at monotonic
    /// timestamp `now_ms`.
    ///
    /// Expects `dx` in web-scroll sign convention (`dx > 0` advances to the next repo `+1`,
    /// `dx < 0` moves to the previous repo `-1`). On macOS GPUI where `scrollingDeltaX < 0`
    /// means swiping content left to reveal the next repo on the right, pass `-pixel_delta.x`.
    /// Returns `Some(-1)` or `Some(1)` when the sideways burst crosses the navigation threshold.
    pub(crate) fn on_scroll(&mut self, dx: f32, dy: f32, shift_held: bool, now_ms: u128) -> Option<isize> {
        let (x, y) = if dx.abs() > f32::EPSILON {
            (dx, dy)
        } else if shift_held {
            (dy, 0.0)
        } else {
            (0.0, dy)
        };
        if x.abs() <= y.abs() {
            return None;
        }
        if self
            .wheel_at_ms
            .is_none_or(|prev| now_ms.saturating_sub(prev) > SCROLL_BURST_TIMEOUT_MS)
        {
            self.wheel_x = 0.0;
            self.wheel_done = false;
        }
        self.wheel_at_ms = Some(now_ms);
        self.wheel_x += x;
        if !self.wheel_done && self.wheel_x.abs() > NAV_THRESHOLD_PX {
            self.wheel_done = true;
            return Some(if self.wheel_x > 0.0 { 1 } else { -1 });
        }
        None
    }

    /// Resets the current trackpad scroll burst (e.g. on `TouchPhase::Ended` / `Cancelled`).
    pub(crate) fn end_scroll_gesture(&mut self) {
        self.wheel_x = 0.0;
        self.wheel_done = false;
    }

    /// Records the start of a horizontal pointer drag gesture.
    pub(crate) fn on_pointer_down(&mut self, x: f32) {
        self.pointer_down_x = Some(x);
        self.swiped_at_ms = None;
    }

    /// Completes a pointer drag gesture at monotonic timestamp `now_ms`; returns `Some(-1)`
    /// (drag right -> prev repo) or `Some(1)` (drag left -> next repo) if horizontal displacement
    /// exceeds `40px`.
    pub(crate) fn on_pointer_up(&mut self, x: f32, now_ms: u128) -> Option<isize> {
        let start_x = self.pointer_down_x.take()?;
        let dx = x - start_x;
        if dx.abs() > NAV_THRESHOLD_PX {
            self.swiped_at_ms = Some(now_ms);
            return Some(if dx > 0.0 { -1 } else { 1 });
        }
        None
    }

    /// Returns `true` if a trailing click shortly after a swipe should be swallowed (matching
    /// `SWIPE_CLICK_MS = 400` in `dist/scene.js`).
    pub(crate) fn should_swallow_click(&mut self, now_ms: u128) -> bool {
        if let Some(at) = self.swiped_at_ms {
            self.swiped_at_ms = None;
            return now_ms.saturating_sub(at) < SWIPE_CLICK_SUPPRESS_MS;
        }
        false
    }
}
