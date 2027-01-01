use drover_presentation::bundles::{Bundle, Heading};
use drover_presentation::rails::{self, Placed, Slot};

use crate::models::{FfiPhase, to_u64};

ffi_remote! {
    /// Pull requests that share one check. `size` counts every member, including ones a filter hides.
    pub struct FfiBundle = Bundle {
        pub key: String,
        pub state: String,
        pub since: Option<i64>,
        pub machine: Option<String>,
        pub size: u64,
        pub running: bool,
    }
}

ffi_record! {
    FfiBundleHeading from Heading { label: String, spoken: String, phase: FfiPhase => into }
}

/// The status line of a bundle, with the count of `shown` members when a filter hides the others.
#[must_use]
pub fn bundle_heading(bundle: &FfiBundle, shown: u64, now: i64) -> FfiBundleHeading {
    bundle.heading(shown, now).into()
}

ffi_remote! {
    /// One visible queue row for [`queue_lines`]. Leave `epic` empty unless epics are grouped.
    pub struct FfiQueueSlot = Slot {
        pub in_progress: bool,
        pub epic: Option<String>,
        pub bundle: Option<String>,
    }
}

/// One line of the grouped queue. `Row` points back at the slot it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfiQueueLine {
    Section { title: String, count: u64 },
    Epic { slug: String, visible: u64, folded: bool },
    Bundle { key: String, shown: u64, indented: bool },
    Row { index: u64, epic: bool, bundle: bool },
}

wire_enum!(FfiQueueLine {
    Section { title: String, count: u64 },
    Epic { slug: String, visible: u64, folded: bool },
    Bundle { key: String, shown: u64, indented: bool },
    Row { index: u64, epic: bool, bundle: bool },
});

impl From<Placed> for FfiQueueLine {
    fn from(line: Placed) -> Self {
        match line {
            Placed::Section { title, count } => Self::Section {
                title: title.to_owned(),
                count: to_u64(count),
            },
            Placed::Epic { slug, visible, folded } => Self::Epic {
                slug,
                visible: to_u64(visible),
                folded,
            },
            Placed::Bundle { key, shown, indented } => Self::Bundle {
                key,
                shown: to_u64(shown),
                indented,
            },
            Placed::Row { index, nest } => Self::Row {
                index: to_u64(index),
                epic: nest.epic,
                bundle: nest.bundle,
            },
        }
    }
}

/// Group visible rows, work in progress first, with the same sections, epics and bundles as Web and desktop.
#[must_use]
pub fn queue_lines(slots: &[FfiQueueSlot], folded: &[String]) -> Vec<FfiQueueLine> {
    let lines = rails::arrange(slots, |slug| folded.iter().any(|name| name == slug));
    lines.into_iter().map(Into::into).collect()
}

#[cfg(test)]
mod tests {
    use drover_client::BoardSnapshot;

    use super::*;
    use crate::presentation::FfiPresentation;

    #[test]
    fn native_queue_groups_bundles_like_web_and_desktop() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/bundles.json"))?;
        let ui = FfiPresentation::from(&s);
        let [bundle] = ui.bundles.as_slice() else {
            return Err("one bundle".into());
        };
        let heading = bundle_heading(bundle, 1, s.fetched_at);
        assert_eq!(heading.label, "Bundle of 3 · 1 shown · checking on Nimbus North · 12m");
        assert!(
            heading
                .spoken
                .starts_with("Bundle of 3 pull requests, 1 shown, checking")
        );

        let slot = |row: &crate::presentation::FfiQueueRow| FfiQueueSlot {
            in_progress: row.in_progress,
            epic: Some("board".into()),
            bundle: row.bundle.clone(),
        };
        let slots: Vec<_> = ui.entries.iter().map(slot).collect();
        let lines = queue_lines(&slots, &[]);
        assert_eq!(
            lines.get(..4),
            Some(
                &[
                    FfiQueueLine::Section {
                        title: "In progress".into(),
                        count: 5
                    },
                    FfiQueueLine::Epic {
                        slug: "board".into(),
                        visible: 5,
                        folded: false
                    },
                    FfiQueueLine::Row {
                        index: 0,
                        epic: true,
                        bundle: false
                    },
                    FfiQueueLine::Bundle {
                        key: bundle.key.clone(),
                        shown: 3,
                        indented: true
                    },
                ][..]
            )
        );
        assert_eq!(queue_lines(&slots, &["board".into()]).len(), 4);
        Ok(())
    }

    #[test]
    fn native_rows_carry_the_bundle_and_the_reason_to_check_alone() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/bundles.json"))?;
        let ui = FfiPresentation::from(&s);
        let row = |issue| ui.entries.iter().find(|e| e.issue == issue);
        let member = row(5).ok_or("no member")?;
        assert_eq!(
            (
                member.row_status.signal.word.as_deref(),
                member.row_status.signal.label.as_str(),
                member.status.label.as_str()
            ),
            (None, "Checking", "Checking")
        );
        assert_eq!(
            (member.companions.len(), &member.wait_reason, &member.alone_note),
            (2, &None, &None)
        );
        let alone = row(9).ok_or("no pull request left out")?;
        assert_eq!(
            alone.alone_note.as_deref(),
            Some("Checks alone: conflicts with staging")
        );
        assert_eq!(
            alone.alone_reason.as_deref(),
            Some("Checks alone: it does not merge into the integration branch")
        );
        assert_eq!(alone.bundle, None);
        Ok(())
    }
}
