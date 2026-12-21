//! Property and linked bug-class tests for `drover-desktop` (`#45`, `#47` desktop parity).

use std::collections::HashSet;

use drover_client::{AccountInfo, AccountSummary, UsageWindow};

use crate::model::config::{LaunchOverrides, Prefs};
use crate::model::controller::{ActiveSheet, InputTarget, UiState};
use crate::model::fmt::{
    Tone, account_is_signed_out, account_left_pct, pace_left_pct, parse_blockers, provider_lead_account, quota_tone,
};
use crate::model::theme::SchemeId;

/// Deterministic generator for zero-dependency desktop bug-class property tests.
fn next_rand(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_idx(state: &mut u64, len: usize) -> usize {
    let bound = u64::try_from(len).unwrap_or(1).max(1);
    usize::try_from(next_rand(state) % bound).unwrap_or(0)
}

/// Property test for the desktop blockers editor input parser (`parse_blockers`):
/// extracts every positive integer run across arbitrary non-digit delimiters, deduplicates in
/// first-seen order, and excludes `0` and `self_issue`.
#[test]
fn prop_parse_blockers_dedup_and_self_exclusion() {
    let seps = [", ", " ", " #", "\t", "/", ";"];
    let mut rng = 0x0020_B10C_E001_u64;

    for _ in 0..256 {
        let self_issue = (next_rand(&mut rng) % 12) + 1;
        let token_count = rand_idx(&mut rng, 14);
        let mut raw = String::new();
        let mut expected = Vec::new();
        for _ in 0..token_count {
            let sep = seps[rand_idx(&mut rng, seps.len())];
            let num = next_rand(&mut rng) % 15; // includes 0 and self_issue
            raw.push_str(sep);
            raw.push_str(&num.to_string());
            if num > 0 && num != self_issue && !expected.contains(&num) {
                expected.push(num);
            }
        }
        // Repeat the input to guarantee duplicate issue numbers always exercise deduplication.
        let doubled = format!("{raw} {raw}");
        let parsed = parse_blockers(&doubled, self_issue);
        assert_eq!(parsed, expected, "raw={doubled:?} self={self_issue}");
        assert!(!parsed.contains(&0));
        assert!(!parsed.contains(&self_issue));
        assert_eq!(parsed.iter().copied().collect::<HashSet<_>>().len(), parsed.len());
    }
}

fn make_account(name: &str, state: &str, left_pct: Option<u32>, max_used_pct: Option<u32>, runs: u32) -> AccountInfo {
    AccountInfo {
        name: name.to_owned(),
        state: state.to_owned(),
        limited_until: None,
        max_used_pct,
        left_pct,
        windows: vec![UsageWindow {
            label: "5h".to_owned(),
            used_pct: max_used_pct.unwrap_or(20),
            resets_at: Some(1_700_009_000),
        }],
        ending: false,
        runs,
    }
}

fn gen_account_summary(rng: &mut u64) -> AccountSummary {
    const STATES: &[&str] = &[
        "signed_in",
        "ok",
        "signed_out",
        "signed-out",
        "logged_out",
        "logged-out",
        "unauthenticated",
    ];
    let count = rand_idx(rng, 6);
    let mut accounts = Vec::with_capacity(count);
    for i in 0..count {
        let st = STATES[rand_idx(rng, STATES.len())];
        let left = next_rand(rng)
            .is_multiple_of(3)
            .then(|| u32::try_from(next_rand(rng) % 130).unwrap_or(0));
        let used = next_rand(rng)
            .is_multiple_of(2)
            .then(|| u32::try_from(next_rand(rng) % 120).unwrap_or(0));
        let runs = u32::try_from(next_rand(rng) % 20).unwrap_or(0);
        accounts.push(make_account(&format!("acct-{i}"), st, left, used, runs));
    }
    let active = (count > 0 && next_rand(rng).is_multiple_of(2)).then(|| format!("acct-{}", rand_idx(rng, count)));
    AccountSummary {
        provider: "claude".to_owned(),
        active,
        rotation: Vec::new(),
        accounts,
    }
}

#[test]
fn bug_45_nested_shed_accounts_quota_and_lead_selection() {
    let mut rng = 0x0045_58ED_0001_u64;

    for pct in 0_u32..=120 {
        let tone = quota_tone(pct);
        let expected = if pct >= 50 {
            Tone::Ok
        } else if pct >= 15 {
            Tone::Warn
        } else {
            Tone::Bad
        };
        assert_eq!(tone, expected, "quota_tone({pct})");
    }

    for _ in 0..200 {
        let summary = gen_account_summary(&mut rng);
        let active = summary.active.clone();

        let lead = provider_lead_account(&summary);
        let any_signed_in = summary.accounts.iter().any(|a| !account_is_signed_out(a));
        assert_eq!(lead.is_some(), any_signed_in);
        if let Some(chosen) = lead {
            assert!(!account_is_signed_out(chosen), "signed-out account must never be lead");
            let pct = account_left_pct(chosen).expect("account_left_pct always present with window");
            assert!(pct <= 100, "left_pct must stay clamped <= 100");
            if let Some(act_name) = active.as_deref()
                && summary
                    .accounts
                    .iter()
                    .any(|a| a.name == act_name && !account_is_signed_out(a))
            {
                assert_eq!(chosen.name, act_name, "active signed-in account must win");
            }
            if let Some(win) = chosen.windows.first() {
                assert!(pace_left_pct(win, 1_700_000_000).is_some_and(|p| p <= 100));
            }
        }
    }
}

/// Desktop Settings state parity for `#47`: verifies the colour scheme picker opens collapsed,
/// toggles and resets collapsed on reopen, exposes all built-in schemes with distinct `bg`/`fg`
/// values, and transitions to `ActiveSheet::Limits` while clearing `active_input`.
///
/// Note: web Settings DOM section order and `/api/v1/push/vapid-key` timeout/retry live in
/// `web/src/app.js` / `web/src/push.js` and are covered by the `#47` tests in `scripts/ui.test.mjs`.
#[test]
fn bug_47_settings_collapsible_schemes_and_limits_entry() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.open_settings_sheet();
    let Some(ActiveSheet::Settings(settings)) = &mut ui.sheet else {
        panic!("open_settings_sheet must open ActiveSheet::Settings");
    };
    assert!(!settings.schemes_expanded, "colour scheme picker must open collapsed");
    assert!(settings.token.is_empty(), "settings token input must open blank");
    assert!(!settings.clear_token);

    // Expanding the scheme picker flips state; reopening Settings resets it to collapsed.
    settings.schemes_expanded = !settings.schemes_expanded;
    assert!(settings.schemes_expanded);
    ui.open_settings_sheet();
    let Some(ActiveSheet::Settings(reopened)) = &ui.sheet else {
        panic!("reopening Settings must keep ActiveSheet::Settings");
    };
    assert!(
        !reopened.schemes_expanded,
        "reopening Settings must reset scheme picker collapsed"
    );

    // All built-in schemes remain registered with distinct background and foreground colours.
    assert!(SchemeId::ALL.len() >= 12);
    for scheme in SchemeId::ALL {
        let pal = scheme.palette();
        assert_ne!(pal.bg.packed_rgba(), pal.fg.packed_rgba(), "scheme {}", scheme.id());
    }

    // Transitioning from Settings to Limits clears any active Settings text input.
    ui.active_input = Some(InputTarget::SettingsUrl);
    ui.open_sheet(ActiveSheet::Limits {
        signed_out_expanded: HashSet::new(),
    });
    assert!(matches!(ui.sheet, Some(ActiveSheet::Limits { .. })));
    assert_eq!(ui.active_input, None);
}
