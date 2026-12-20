use drover_client::{AskRecord, LaneInfo, QueueEntry, RepoStatus};

use crate::model::theme::{PackId, SchemeId};

use super::{
    LaneSpriteSpec, SceneLoadLevel, SceneNavGesture, SceneRepoMode, farm_gait_frame, farm_wind_frame, lane_action_key,
    ordered_scene_repos, pack_keyframe_second, render_backdrop_svg, render_idle_sprite_svg, render_lane_sprite_svg,
    render_rail_sprite_svg, repo_fk_hex, scene_repo_mode_pill, sprite_walk_offset,
};

fn assert_resolved_svg(svg: &str, label: &str) {
    assert!(svg.starts_with("<svg "), "{label}: missing <svg root");
    assert!(svg.ends_with("</svg>"), "{label}: missing </svg> close");
    assert!(!svg.contains("var(--"), "{label}: unresolved CSS var() remained");
    assert!(!svg.contains("color-mix("), "{label}: unresolved color-mix() remained");
}

#[test]
fn all_scene_packs_render_resolved_animated_backdrops() {
    let fk = repo_fk_hex("drover-ui", &SchemeId::Farm.palette());
    assert_eq!(
        render_backdrop_svg(PackId::Terminal, SceneLoadLevel::Calm, false, false, &fk, 0, false),
        None
    );

    // Farm: procedural wind animation, night sky, storm rain, paused fog.
    let farm_f0 =
        render_backdrop_svg(PackId::Farm, SceneLoadLevel::Busy, false, false, &fk, 0, false).expect("farm backdrop");
    let farm_f3 = render_backdrop_svg(PackId::Farm, SceneLoadLevel::Busy, false, false, &fk, 3, false)
        .expect("farm backdrop frame 3");
    let farm_night =
        render_backdrop_svg(PackId::Farm, SceneLoadLevel::Calm, true, false, &fk, 0, false).expect("farm night");
    let farm_storm =
        render_backdrop_svg(PackId::Farm, SceneLoadLevel::Held, false, true, &fk, 1, false).expect("farm storm");
    assert_resolved_svg(&farm_f0, "farm day");
    assert_resolved_svg(&farm_night, "farm night");
    assert_resolved_svg(&farm_storm, "farm storm");
    assert_ne!(farm_f0, farm_f3, "farm wind frames must animate clouds/trees/grass");
    assert_ne!(farm_f0, farm_night, "farm night sky must differ from day sky");
    assert!(farm_storm.contains("<line "), "farm storm must draw rain streaks");

    // Bush, Garden, Kitchen: scene.svg environments with load/day-night/keyframe layers.
    for pack in [PackId::Bush, PackId::Garden, PackId::Kitchen] {
        let calm_k1 =
            render_backdrop_svg(pack, SceneLoadLevel::Calm, false, false, &fk, 0, false).expect("pack calm backdrop");
        let held_k2 =
            render_backdrop_svg(pack, SceneLoadLevel::Held, true, true, &fk, 0, true).expect("pack held backdrop");
        assert_resolved_svg(&calm_k1, pack.id());
        assert_resolved_svg(&held_k2, pack.id());
        assert_ne!(
            calm_k1,
            held_k2,
            "{} backdrop must respond to load/keyframe/pause",
            pack.id()
        );
    }

    // Kitchen flame colors switch cleanly between calm (blue) and held (orange-red).
    let kitchen_calm =
        render_backdrop_svg(PackId::Kitchen, SceneLoadLevel::Calm, false, false, &fk, 0, false).expect("kitchen calm");
    let kitchen_held =
        render_backdrop_svg(PackId::Kitchen, SceneLoadLevel::Held, false, false, &fk, 0, true).expect("kitchen held");
    assert!(kitchen_calm.contains("#3d7fd9"));
    assert!(kitchen_held.contains("#e04a1e"));
}

#[test]
fn all_scene_packs_render_animated_lane_and_rail_sprites() {
    let fk = repo_fk_hex("drover-ui", &SchemeId::CleanDark.palette());
    let actions = ["impl", "fix", "rev", "update", "idle", "done", "blocked"];

    for pack in [PackId::Farm, PackId::Bush, PackId::Garden, PackId::Kitchen] {
        for act in actions {
            let f1 = render_lane_sprite_svg(&LaneSpriteSpec {
                pack,
                action_key: act,
                lane_name: "drover-ui-50",
                fk_hex: &fk,
                load: SceneLoadLevel::Busy,
                kf_second: false,
                gait_frame: 0,
                working: true,
            })
            .expect("lane sprite");
            assert_resolved_svg(&f1, &format!("{}:{act}", pack.id()));
        }

        let idle = render_idle_sprite_svg(pack, "drover-ui", &fk, SceneLoadLevel::Calm, false).expect("idle sprite");
        assert_resolved_svg(&idle, &format!("{}:idle", pack.id()));

        let normal_q: QueueEntry = serde_json::from_value(serde_json::json!({
            "repo": "drover-ui",
            "issue": 50,
            "stage": "queued"
        }))
        .expect("normal queue entry");
        let blocked_q: QueueEntry = serde_json::from_value(serde_json::json!({
            "repo": "drover-ui",
            "issue": 51,
            "stage": "queued",
            "waiting": "blocked by #50",
            "blocked_by": [50]
        }))
        .expect("blocked queue entry");
        let r1 = render_rail_sprite_svg(pack, &normal_q, &fk, SceneLoadLevel::Busy, false).expect("rail item");
        let r2 = render_rail_sprite_svg(pack, &blocked_q, &fk, SceneLoadLevel::Held, true).expect("rail needs");
        assert_resolved_svg(&r1, &format!("{}:rail", pack.id()));
        assert_resolved_svg(&r2, &format!("{}:rail-needs", pack.id()));
        assert_ne!(r1, r2, "{} blocked rail item must use needs sprite", pack.id());
    }
}

#[test]
fn farm_gait_and_motion_helpers_animate_working_sprites() {
    let fk = repo_fk_hex("drover-ui", &SchemeId::CleanDark.palette());
    let horse_g0 = render_lane_sprite_svg(&LaneSpriteSpec {
        pack: PackId::Farm,
        action_key: "impl",
        lane_name: "lane-a",
        fk_hex: &fk,
        load: SceneLoadLevel::Busy,
        kf_second: false,
        gait_frame: 0,
        working: true,
    })
    .expect("horse g0");
    let horse_g2 = render_lane_sprite_svg(&LaneSpriteSpec {
        pack: PackId::Farm,
        action_key: "impl",
        lane_name: "lane-a",
        fk_hex: &fk,
        load: SceneLoadLevel::Busy,
        kf_second: true,
        gait_frame: 2,
        working: true,
    })
    .expect("horse g2");
    assert_ne!(horse_g0, horse_g2, "farm horse legs must animate with gait");

    // Motion helpers advance over time and freeze when not working.
    assert_ne!(farm_wind_frame(0), farm_wind_frame(1_500));
    assert_ne!(farm_gait_frame(0, 0, true), farm_gait_frame(200, 0, true));
    assert_eq!(farm_gait_frame(200, 0, false), 0);
    assert_ne!(pack_keyframe_second(0), pack_keyframe_second(700));
    assert_eq!(sprite_walk_offset(500, 0, false), (0.0, 0.0));
    assert_ne!(sprite_walk_offset(500, 0, true), (0.0, 0.0));
}

#[test]
fn scene_nav_gesture_recognizes_sideways_trackpad_scroll_and_swipe() {
    let mut nav = SceneNavGesture::default();

    // Vertical-dominant scroll is ignored.
    assert_eq!(nav.on_scroll(10.0, 80.0, false, 0), None);

    // Sideways trackpad burst accumulates past 40px once, then ignores remainder of the same burst.
    assert_eq!(nav.on_scroll(25.0, 2.0, false, 0), None);
    assert_eq!(nav.on_scroll(20.0, 2.0, false, 50), Some(1));
    assert_eq!(nav.on_scroll(60.0, 0.0, false, 100), None);

    // After >300ms pause (or gesture end), a new sideways burst triggers again.
    assert_eq!(nav.on_scroll(-55.0, 0.0, false, 450), Some(-1));
    nav.end_scroll_gesture();

    // Shift+vertical wheel acts as horizontal navigation.
    assert_eq!(nav.on_scroll(0.0, 50.0, true, 500), Some(1));

    // Horizontal pointer drag swipe left -> next repo (+1) and swallows trailing click within 400ms.
    nav.on_pointer_down(220.0);
    assert_eq!(nav.on_pointer_up(150.0, 1_000), Some(1));
    assert!(nav.should_swallow_click(1_150));
    assert!(!nav.should_swallow_click(1_200));

    // Stale swipe >400ms ago never swallows a later click.
    nav.on_pointer_down(100.0);
    assert_eq!(nav.on_pointer_up(180.0, 2_000), Some(-1));
    assert!(!nav.should_swallow_click(2_500));
}

#[test]
fn ordered_scene_repos_and_mode_pill_match_web_parity() {
    let repos: Vec<RepoStatus> = serde_json::from_value(serde_json::json!([
        { "name": "zeta", "paused": true, "in_flight": 0, "queued": 5, "configured_cap": 2 },
        { "name": "beta", "paused": false, "in_flight": 1, "queued": 2, "configured_cap": 4 },
        { "name": "alpha", "paused": false, "in_flight": 2, "queued": 0, "configured_cap": 4 },
        { "name": "gamma", "paused": true, "in_flight": 0, "queued": 0, "configured_cap": 2 }
    ]))
    .expect("repos");
    let gamma_ask: AskRecord = serde_json::from_value(serde_json::json!({
        "id": "ask-g",
        "repo": "gamma",
        "status": "open",
        "question": "approve?"
    }))
    .expect("ask");
    let asks = vec![&gamma_ask];

    // Active mode keeps unpaused repos plus paused repos with open asks, ordered unpaused -> in_flight -> name.
    let active_names: Vec<&str> = ordered_scene_repos(&repos, &asks, SceneRepoMode::Active)
        .into_iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(active_names, vec!["alpha", "beta", "gamma"]);

    let pill_active = scene_repo_mode_pill(&repos, &asks, SceneRepoMode::Active).expect("pill");
    assert_eq!(pill_active.label, "active 3");
    assert_eq!(pill_active.next, "all");

    let all_names: Vec<&str> = ordered_scene_repos(&repos, &asks, SceneRepoMode::All)
        .into_iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(all_names, vec!["alpha", "beta", "zeta", "gamma"]);

    let pill_all = scene_repo_mode_pill(&repos, &asks, SceneRepoMode::All).expect("pill all");
    assert_eq!(pill_all.label, "all 4");
    assert_eq!(pill_all.next, "active");

    // Lane action mapping covers role + blocked/ask/done/idle.
    let rev_lane: LaneInfo = serde_json::from_value(serde_json::json!({
        "name": "l1",
        "state": "running",
        "role": "review"
    }))
    .expect("lane");
    assert_eq!(lane_action_key(&rev_lane, false), "rev");
    assert_eq!(lane_action_key(&rev_lane, true), "blocked");
}
