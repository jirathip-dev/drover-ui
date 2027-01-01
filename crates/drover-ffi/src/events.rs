use std::sync::{Arc, Mutex, PoisonError};

use drover_client::{EventRecord, EventsQuery};
use drover_presentation::events::{self, EventLoad, EventScope, EventsEnd};
use drover_presentation::older;

use crate::models::{FfiEventRecord, to_u64};
use crate::repos::FfiRepoView;

ffi_record! {
    /// One page to fetch with `DroverFfiClient.events`.
    pub FfiEventsRequest from |v: EventsQuery| {
        pub repo: Option<String>,
        pub limit: u32 = v.limit.and_then(|n| u32::try_from(n).ok()).unwrap_or(u32::MAX),
        pub before_seq: Option<i64>,
        pub kinds: Vec<String>,
    }
}

ffi_remote! {
    /// What lies past the oldest event a list has loaded.
    pub enum FfiEventsEnd = EventsEnd {
        More,
        PageLimit { reached: i64 },
        Failed,
        History,
        Full,
    }
}

/// One load of older events: fetch `request()`, pass the page to `accept()`, repeat until `request()` is `nil`.
#[derive(uniffi::Object)]
pub struct EventLoader {
    load: Mutex<EventLoad>,
}

#[uniffi::export]
impl EventLoader {
    /// Starts below `before_seq`; `page` is the page size used when the server can filter every event.
    #[uniffi::constructor]
    #[must_use]
    pub fn new(
        view: &FfiRepoView,
        group: Option<String>,
        search: &str,
        before_seq: Option<i64>,
        page: u32,
    ) -> Arc<Self> {
        let scope = EventScope::new(view.0.clone(), &group.unwrap_or_else(|| "all".to_owned()), search);
        let page = usize::try_from(page).unwrap_or(usize::MAX);
        Arc::new(Self {
            load: Mutex::new(EventLoad::new(scope, before_seq, page)),
        })
    }

    /// The next page to fetch, or `nil` once the load is finished.
    #[must_use]
    pub fn request(&self) -> Option<FfiEventsRequest> {
        self.lock().request().map(Into::into)
    }

    /// Takes the requested page and returns its older events that belong in the list.
    #[must_use]
    pub fn accept(&self, page: Vec<FfiEventRecord>) -> Vec<FfiEventRecord> {
        let page = page.into_iter().map(EventRecord::from).collect();
        self.lock().accept(page).into_iter().map(Into::into).collect()
    }

    /// Oldest event looked at so far, whether or not it matched.
    #[must_use]
    pub fn cursor(&self) -> Option<i64> {
        self.lock().cursor()
    }

    /// Why the load stopped, or `nil` while it has pages left.
    #[must_use]
    pub fn end(&self) -> Option<FfiEventsEnd> {
        self.lock().end()
    }
}

impl EventLoader {
    fn lock(&self) -> std::sync::MutexGuard<'_, EventLoad> {
        self.load.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl From<FfiEventRecord> for EventRecord {
    fn from(ev: FfiEventRecord) -> Self {
        Self {
            seq: ev.seq,
            ts: ev.ts,
            repo: ev.repo,
            issue: ev.issue,
            kind: ev.kind,
            actor: ev.actor,
            data: serde_json::from_str(&ev.data_json).unwrap_or_default(),
        }
    }
}

/// Whether an event's repo, issue, kind, actor or payload contains `search`.
#[uniffi::export]
#[must_use]
pub fn event_has_text(event: &FfiEventRecord, search: &str) -> bool {
    events::event_has_text(
        &event.repo,
        event.issue,
        &event.kind,
        &event.actor,
        &event.data_json,
        search,
    )
}

/// Whether a list showing `shown` events loads older ones without a tap.
#[uniffi::export]
#[must_use]
pub fn events_load_by_themselves(end: FfiEventsEnd, shown: u64, near_end: bool) -> bool {
    end.loads_by_itself(usize::try_from(shown).unwrap_or(usize::MAX), near_end)
}

/// Whether the load button can still find older events.
#[uniffi::export]
#[must_use]
pub fn events_can_load(end: FfiEventsEnd) -> bool {
    end.can_load()
}

/// Label of the load button.
#[uniffi::export]
#[must_use]
pub fn events_button(end: FfiEventsEnd) -> String {
    end.button().to_owned()
}

/// Line above the load button, such as how far back a load looked.
#[uniffi::export]
#[must_use]
pub fn events_note(end: FfiEventsEnd, now: i64) -> Option<String> {
    end.note(now)
}

/// Whether a list keeps events that live updates trimmed, because a load is out or its older rows go on below them.
#[uniffi::export]
#[must_use]
pub fn events_keep_trimmed(loading: bool, loaded: bool) -> bool {
    older::keeps_trimmed(loading, loaded)
}

/// Matches one load aims for.
#[uniffi::export]
#[must_use]
pub fn events_screenful() -> u64 {
    to_u64(events::SCREENFUL)
}

/// Milliseconds to wait before a search loads older events.
#[uniffi::export]
#[must_use]
pub fn events_search_pause_ms() -> u64 {
    events::SEARCH_PAUSE_MS
}

#[cfg(test)]
mod tests {
    use drover_presentation::repos::RepoFilter;

    use super::*;

    fn view(filter: &RepoFilter) -> Arc<FfiRepoView> {
        FfiRepoView::new(filter, vec![], vec![])
    }

    fn row(seq: i64, kind: &str, data_json: &str) -> FfiEventRecord {
        FfiEventRecord {
            seq,
            ts: seq,
            repo: "atlas".to_owned(),
            issue: Some(4),
            kind: kind.to_owned(),
            actor: "drover".to_owned(),
            data_json: data_json.to_owned(),
        }
    }

    #[test]
    fn merges_ask_the_server_for_their_kind() {
        let loader = EventLoader::new(
            &view(&RepoFilter::One("atlas".to_owned())),
            Some("merges".to_owned()),
            "",
            Some(90),
            50,
        );
        let request = loader.request().unwrap();
        assert_eq!(request.kinds, ["merged"]);
        assert_eq!(request.repo.as_deref(), Some("atlas"));
        assert_eq!((request.limit, request.before_seq), (50, Some(90)));
        let kept = loader.accept(vec![row(80, "merged", r#"{"pr":4}"#)]);
        assert_eq!(kept, [row(80, "merged", r#"{"pr":4}"#)]);
        assert_eq!(loader.cursor(), Some(80));
        assert_eq!(loader.end(), Some(EventsEnd::More));
        assert_eq!(loader.request(), None);
    }

    #[test]
    fn a_group_reads_the_verdict_text_and_goes_on() {
        let loader = EventLoader::new(&view(&RepoFilter::All), Some("important".to_owned()), "", Some(90), 50);
        let page = vec![
            row(80, "verdict", r#"{"body":"PASS"}"#),
            row(79, "verdict", r#"{"body":"FAIL tests"}"#),
        ];
        let kept: Vec<_> = loader.accept(page).into_iter().map(|ev| ev.seq).collect();
        assert_eq!(kept, [79]);
        assert_eq!(loader.end(), None);
        assert_eq!(loader.request().unwrap().before_seq, Some(79));
        assert_eq!(loader.accept(Vec::new()), Vec::<FfiEventRecord>::new());
        assert_eq!(loader.end(), Some(EventsEnd::History));
    }

    #[test]
    fn the_page_limit_is_not_the_end_of_history() {
        let limit = EventsEnd::PageLimit { reached: 1_000 };
        assert!(events_can_load(limit) && !events_load_by_themselves(limit, 0, true));
        assert!(!events_can_load(EventsEnd::History));
        assert_eq!(events_screenful(), to_u64(events::SCREENFUL));
        assert!(events_load_by_themselves(
            EventsEnd::More,
            events_screenful() - 1,
            false
        ));
        assert_eq!(events_button(limit), "Search further back");
        assert_eq!(
            events_note(limit, 8_200).as_deref(),
            Some("Searched back 2h. Older events may match.")
        );
        assert!(event_has_text(&row(1, "merged", "{}"), "Atlas#4"));
        assert!(!event_has_text(&row(1, "merged", "{}"), "absent"));
        assert_eq!(events_search_pause_ms(), 300);
        let keeps = |(loading, loaded)| events_keep_trimmed(loading, loaded);
        let cases = [(false, false), (true, false), (false, true)];
        assert_eq!(cases.map(keeps), [false, true, true]);
    }
}
