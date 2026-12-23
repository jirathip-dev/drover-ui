use super::*;

const ALL_CONNS: [ConnectionState; 5] = [
    ConnectionState::Disconnected,
    ConnectionState::Connecting,
    ConnectionState::Live,
    ConnectionState::Reconnecting,
    ConnectionState::Offline,
];

#[kani::proof]
fn verify_ffi_issue_stage_and_connection_bijection() {
    let i: usize = kani::any();
    let j: usize = kani::any();
    kani::assume(i < IssueStage::ALL.len() && j < IssueStage::ALL.len());
    let lhs: FfiIssueStage = IssueStage::ALL[i].into();
    let rhs: FfiIssueStage = IssueStage::ALL[j].into();
    assert_eq!(lhs == rhs, i == j);

    let a: usize = kani::any();
    let b: usize = kani::any();
    kani::assume(a < ALL_CONNS.len() && b < ALL_CONNS.len());
    let ca: FfiConnectionState = ALL_CONNS[a].into();
    let cb: FfiConnectionState = ALL_CONNS[b].into();
    assert_eq!(ca == cb, a == b);

    let val: usize = kani::any();
    assert!(to_u64(val) <= u64::MAX);
}
