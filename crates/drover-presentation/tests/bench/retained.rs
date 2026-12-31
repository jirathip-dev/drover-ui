use std::error::Error;

use drover_protocol::BoardState;

pub fn holds(state: &BoardState, newest: u64, count: u64) -> Result<(), Box<dyn Error>> {
    let newest = i64::try_from(newest)?;
    let oldest = newest - i64::try_from(count)? + 1;
    let events = &state.snapshot.events;
    if events.iter().map(|e| e.seq).eq((oldest..=newest).rev()) {
        return Ok(());
    }
    Err(format!(
        "the board holds {} events, not each of the {count} from {newest} down to {oldest} once",
        events.len()
    )
    .into())
}
