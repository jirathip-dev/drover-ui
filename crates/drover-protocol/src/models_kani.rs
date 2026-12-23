use super::*;

#[kani::proof]
#[kani::unwind(2)]
fn verify_issue_stage_in_flight_and_terminal_disjoint() {
    let i: usize = kani::any();
    let j: usize = kani::any();
    kani::assume(i < IssueStage::ALL.len() && j < IssueStage::ALL.len());

    let a = IssueStage::ALL[i];
    let b = IssueStage::ALL[j];
    assert!(!(a.is_in_flight() && a.is_terminal()));
    assert!(!a.as_str().is_empty());
    if i != j {
        assert_ne!(a.as_str(), b.as_str());
    }
}
