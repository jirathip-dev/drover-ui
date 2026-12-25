use super::*;

fn any_semver_pre() -> Option<String> {
    let idx: u8 = kani::any();
    kani::assume(idx < 3);
    match idx {
        0 => None,
        1 => Some("alpha".to_owned()),
        _ => Some("beta".to_owned()),
    }
}

fn any_update_state() -> UpdateState {
    let kind: u8 = kani::any();
    kani::assume(kind < 7);
    match kind {
        0 => UpdateState::Idle,
        1 => UpdateState::Checking,
        2 => UpdateState::UpToDate { latest_tag: None },
        3 => UpdateState::Available(AvailableUpdate {
            tag: String::new(),
            target_commitish: None,
            asset_name: String::new(),
            asset_url: String::new(),
            sums_url: String::new(),
            html_url: String::new(),
        }),
        4 => UpdateState::Installing {
            tag: String::new(),
            stage: InstallStage::Downloading,
        },
        5 => UpdateState::Restarting { tag: String::new() },
        _ => UpdateState::Error(String::new()),
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn verify_semver_total_order_and_prerelease_precedence() {
    let a = SemVer {
        major: kani::any(),
        minor: kani::any(),
        patch: kani::any(),
        pre: any_semver_pre(),
    };
    let b = SemVer {
        major: kani::any(),
        minor: kani::any(),
        patch: kani::any(),
        pre: any_semver_pre(),
    };

    assert_eq!(a.cmp(&a), Ordering::Equal);
    assert_eq!(a.cmp(&b), b.cmp(&a).reverse());
    assert_eq!(a.cmp(&b) == Ordering::Equal, a == b);

    let stable = SemVer {
        major: a.major,
        minor: a.minor,
        patch: a.patch,
        pre: None,
    };
    let pre = SemVer {
        major: a.major,
        minor: a.minor,
        patch: a.patch,
        pre: Some("rc1".to_owned()),
    };
    assert_eq!(stable.cmp(&pre), Ordering::Greater);
    assert_eq!(pre.cmp(&stable), Ordering::Less);
}

#[kani::proof]
#[kani::unwind(12)]
fn verify_parse_commit_relation_strict_partition() {
    let status_idx: u8 = kani::any();
    kani::assume(status_idx < 5);
    let status = match status_idx {
        0 => "ahead",
        1 => "identical",
        2 => "behind",
        3 => "diverged",
        _ => "other",
    };
    let ahead_by: u64 = kani::any();
    let behind_by: u64 = kani::any();

    let rel = parse_commit_relation(status, ahead_by, behind_by);
    match rel {
        Some(CommitRelation::Ahead) => {
            assert!(status_idx == 0 && ahead_by > 0 && behind_by == 0);
        }
        Some(CommitRelation::Identical) => {
            assert!(status_idx == 1 && ahead_by == 0 && behind_by == 0);
        }
        Some(CommitRelation::Behind) => {
            assert!(status_idx == 2 && behind_by > 0 && ahead_by == 0);
        }
        Some(CommitRelation::Diverged) => {
            assert_eq!(status_idx, 3);
        }
        None => {
            let valid = (status_idx == 0 && ahead_by > 0 && behind_by == 0)
                || (status_idx == 1 && ahead_by == 0 && behind_by == 0)
                || (status_idx == 2 && behind_by > 0 && ahead_by == 0)
                || status_idx == 3;
            assert!(!valid);
        }
    }
}

#[kani::proof]
fn verify_compare_release_never_downgrades() {
    let rel_choice: u8 = kani::any();
    kani::assume(rel_choice < 5);
    let relation = match rel_choice {
        0 => None,
        1 => Some(CommitRelation::Ahead),
        2 => Some(CommitRelation::Identical),
        3 => Some(CommitRelation::Behind),
        _ => Some(CommitRelation::Diverged),
    };
    let semver_choice: u8 = kani::any();
    kani::assume(semver_choice < 4);
    let semver_cmp = match semver_choice {
        0 => None,
        1 => Some(Ordering::Less),
        2 => Some(Ordering::Equal),
        _ => Some(Ordering::Greater),
    };
    let cur_ts: Option<i64> = if kani::any() { Some(kani::any()) } else { None };
    let cand_ts: Option<i64> = if kani::any() { Some(kani::any()) } else { None };

    let cmp = decide_release_comparison(relation, semver_cmp, cur_ts, cand_ts);

    if matches!(relation, Some(CommitRelation::Identical | CommitRelation::Behind)) {
        assert_eq!(cmp, UpdateComparison::UpToDate);
    }
    if matches!(semver_cmp, Some(Ordering::Less)) {
        assert_eq!(cmp, UpdateComparison::UpToDate);
    }
    if matches!(relation, Some(CommitRelation::Diverged)) && !matches!(semver_cmp, Some(Ordering::Greater)) {
        assert_eq!(cmp, UpdateComparison::UpToDate);
    }
    if relation.is_none() && semver_cmp.is_none() {
        let strictly_newer = matches!((cur_ts, cand_ts), (Some(cur), Some(cand)) if cand > cur);
        assert_eq!(cmp == UpdateComparison::UpdateAvailable, strictly_newer);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn verify_update_state_machine_never_clobbers_active_install() {
    let mut state = any_update_state();
    let orig_discriminant = std::mem::discriminant(&state);
    let was_active = matches!(state, UpdateState::Installing { .. } | UpdateState::Restarting { .. });
    let was_checking = matches!(state, UpdateState::Checking);
    let was_idle = matches!(state, UpdateState::Idle);

    let action: u8 = kani::any();
    kani::assume(action < 3);
    match action {
        0 => {
            let started_check = state.begin_check();
            assert_eq!(started_check, !was_active && !was_checking);
            if was_active || was_checking {
                assert_eq!(std::mem::discriminant(&state), orig_discriminant);
            } else {
                assert!(matches!(state, UpdateState::Checking));
            }
        }
        1 => {
            let started_install = state.begin_install("");
            assert_eq!(started_install, !was_active);
            if was_active {
                assert_eq!(std::mem::discriminant(&state), orig_discriminant);
            } else {
                assert!(matches!(
                    state,
                    UpdateState::Installing {
                        stage: InstallStage::Downloading,
                        ..
                    }
                ));
            }
        }
        _ => {
            let next = any_update_state();
            let next_discriminant = std::mem::discriminant(&next);
            let from_check = matches!(
                next,
                UpdateState::Idle | UpdateState::Checking | UpdateState::UpToDate { .. } | UpdateState::Available(_)
            );
            let next_is_idle = matches!(next, UpdateState::Idle);
            let applied = state.apply_backend_state(next);
            let blocked = (was_active && from_check) || (next_is_idle && !was_idle);
            assert_eq!(applied, !blocked);
            if blocked {
                assert_eq!(std::mem::discriminant(&state), orig_discriminant);
            } else {
                assert_eq!(std::mem::discriminant(&state), next_discriminant);
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(32)]
fn verify_validate_developer_id_info_fails_closed() {
    let adhoc: bool = kani::any();
    let id_mode: u8 = kani::any();
    let auth_mode: u8 = kani::any();
    let team_mode: u8 = kani::any();
    kani::assume(id_mode < 3 && auth_mode < 3 && team_mode < 3);

    let identifier = match id_mode {
        0 => None,
        1 => Some("com.evil.app"),
        _ => Some(EXPECTED_BUNDLE_IDENTIFIER),
    };
    let leaf_authority = match auth_mode {
        0 => None,
        1 => Some("Apple Development: dev"),
        _ => Some("Developer ID Application: Acme (ABCDE12345)"),
    };
    let team_id = match team_mode {
        0 => None,
        1 => Some("BAD\"TEAM"),
        _ => Some("ABCDE12345"),
    };

    let res = classify_developer_id_fields(adhoc, identifier, leaf_authority, team_id, EXPECTED_BUNDLE_IDENTIFIER);
    let all_valid = !adhoc && id_mode == 2 && auth_mode == 2 && team_mode == 2;
    assert_eq!(res.is_ok(), all_valid);
    if all_valid {
        assert_eq!(res, Ok("ABCDE12345"));
    }
}

#[kani::proof]
#[kani::unwind(14)]
fn verify_team_and_bundle_id_block_requirement_injection() {
    let team: [u8; 12] = kani::any();
    let team_len: usize = kani::any();
    kani::assume(team_len <= team.len());
    let tslice = &team[..team_len];
    if is_valid_team_id_bytes(tslice) {
        assert_eq!(tslice.len(), TEAM_ID_LEN);
        for &b in tslice {
            assert!(b.is_ascii_alphanumeric());
            assert!(!matches!(b, b'"' | b' ' | b'\\' | b'/' | b';'));
        }
    }

    let bundle: [u8; 6] = kani::any();
    let bundle_len: usize = kani::any();
    kani::assume(bundle_len <= bundle.len());
    let bslice = &bundle[..bundle_len];
    if is_valid_bundle_id_bytes(bslice) {
        assert!(!bslice.is_empty());
        for &b in bslice {
            assert!(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
            assert!(!matches!(b, b'"' | b' ' | b'\\' | b'/' | b';'));
        }
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn verify_is_safe_git_ref_blocks_traversal_and_flags() {
    let bytes: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let slice = &bytes[..len];

    if is_safe_git_ref_bytes(slice) {
        assert!(!slice.is_empty());
        assert_ne!(slice[0], b'-');
        for &b in slice {
            assert!(!b.is_ascii_whitespace() && !b.is_ascii_control());
            assert!(!matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'));
        }
        for w in slice.windows(2) {
            assert_ne!(w, b"..");
        }
    }
}

#[kani::proof]
#[kani::unwind(12)]
fn verify_validate_tar_entries_blocks_escape() {
    let bytes: [u8; 16] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let slice = &bytes[..len];

    let res = validate_tar_entry_bytes(slice);
    let cleaned = slice.strip_prefix(b"./").unwrap_or(slice);

    if cleaned.starts_with(b"/") {
        assert_eq!(res, Err(TarEntryRejection::Absolute));
    }
    if res == Ok(true) {
        assert!(cleaned.starts_with(APP_BUNDLE_NAME.as_bytes()));
        let rest = &cleaned[APP_BUNDLE_NAME.len()..];
        assert!(rest.is_empty() || rest[0] == b'/');
        let pos: usize = kani::any();
        if rest.len() >= 2 && pos <= rest.len() - 2 {
            let left_bound = pos == 0 || rest[pos - 1] == b'/';
            let right_bound = pos + 2 == rest.len() || rest[pos + 2] == b'/';
            if left_bound && right_bound {
                assert!(!(rest[pos] == b'.' && rest[pos + 1] == b'.'));
            }
        }
    }
}
