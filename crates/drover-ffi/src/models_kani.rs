use super::*;

const CONNECTIONS: [(ConnectionState, FfiConnectionState); 5] = [
    (ConnectionState::Disconnected, FfiConnectionState::Disconnected),
    (ConnectionState::Connecting, FfiConnectionState::Connecting),
    (ConnectionState::Live, FfiConnectionState::Live),
    (ConnectionState::Reconnecting, FfiConnectionState::Reconnecting),
    (ConnectionState::Offline, FfiConnectionState::Offline),
];

#[kani::proof]
fn verify_ffi_issue_stage_and_connection_bijection() {
    let i: usize = kani::any();
    kani::assume(i < IssueStage::ALL.len());
    let stage = IssueStage::ALL[i];
    assert_eq!(IssueStage::from(FfiIssueStage::from(stage)), stage);

    let c: usize = kani::any();
    kani::assume(c < CONNECTIONS.len());
    let (connection, expected) = CONNECTIONS[c];
    assert_eq!(FfiConnectionState::from(connection), expected);

    let val: usize = kani::any();
    assert_eq!(usize::try_from(to_u64(val)), Ok(val));
}
