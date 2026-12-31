use drover_presentation::look::{self, Shadow};

use crate::models::{FfiIssueStage, FfiTone};

ffi_remote! {
    /// One layer of a soft shadow in points, with its opacity in thousandths. An inset layer sits inside the shape.
    pub struct FfiShadow = Shadow {
        pub inset: bool,
        pub y: i16,
        pub blur: i16,
        pub spread: i16,
        pub rgb: u32,
        pub opacity: u16,
    }
}

/// The soft surfaces of one color mode, shared with Web and desktop.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSoftLook {
    pub raised: Vec<FfiShadow>,
    pub sunk: Vec<FfiShadow>,
    pub card_radius: i16,
    pub control_radius: i16,
    pub field_radius: i16,
}

/// Shadows and corner radii of cards, buttons and the search field.
#[uniffi::export]
#[must_use]
pub fn soft_look(dark: bool) -> FfiSoftLook {
    FfiSoftLook {
        raised: look::raised(dark).to_vec(),
        sunk: look::sunk(dark).to_vec(),
        card_radius: look::CARD_RADIUS,
        control_radius: look::CONTROL_RADIUS,
        field_radius: look::FIELD_RADIUS,
    }
}

/// Icon and label of a queue stage, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn stage_signal(stage: FfiIssueStage) -> crate::models::FfiSignal {
    drover_presentation::signal::stage(drover_client::IssueStage::from(stage).as_str()).into()
}

/// The color of a remaining quota percentage, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn quota_tone(left_pct: u32) -> FfiTone {
    drover_presentation::quota_tone(left_pct).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_gets_the_shared_shadows_and_tones() {
        for dark in [false, true] {
            let soft = soft_look(dark);
            assert_eq!(soft.raised, look::raised(dark));
            assert_eq!(soft.sunk, look::sunk(dark));
        }
        assert_eq!(stage_signal(FfiIssueStage::Impl).tone, FfiTone::Blue);
        assert_eq!(stage_signal(FfiIssueStage::Fix).tone, FfiTone::Pink);
        assert_eq!(stage_signal(FfiIssueStage::WaitingAsk).tone, FfiTone::Need);
        assert_eq!((quota_tone(15), quota_tone(14)), (FfiTone::Muted, FfiTone::Bad));
    }
}
