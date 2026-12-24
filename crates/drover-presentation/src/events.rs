use drover_protocol::{EventRecord, EventsQuery, event_group_kinds, event_in_group};

use super::{fmt_age, text};

/// Matches one load aims for, and the fewest a filtered list shows before it loads more by itself.
pub const SCREENFUL: usize = 50;
/// Most events the server returns in one page.
pub const PAGE_MAX: usize = 500;
/// Pages one load may read before it stops and says how far back it looked.
pub const PAGES_PER_LOAD: usize = 8;
/// Wait before a search loads older events, so typing does not start a load per key.
pub const SEARCH_PAUSE_MS: u64 = 300;
const FIRST_SCAN: usize = 100;

/// What one event list shows: a repo, a group or raw kind, and search text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventScope {
    repo: String,
    group: String,
    search: String,
}

impl Default for EventScope {
    fn default() -> Self {
        Self::new("", "all", "")
    }
}

impl EventScope {
    /// An empty `repo` means every repo.
    #[must_use]
    pub fn new(repo: &str, group: &str, search: &str) -> Self {
        Self {
            repo: repo.to_owned(),
            group: group.to_owned(),
            search: search.trim().to_lowercase(),
        }
    }

    /// Whether the list is the whole log, the only case that may move its cursor.
    #[must_use]
    pub fn is_everything(&self) -> bool {
        self.repo.is_empty() && self.group == "all" && self.search.is_empty()
    }

    #[must_use]
    pub const fn is_search(&self) -> bool {
        !self.search.is_empty()
    }

    #[must_use]
    pub fn matches(&self, ev: &EventRecord) -> bool {
        (self.repo.is_empty() || ev.repo == self.repo)
            && event_in_group(&ev.kind, text(&ev.data, &["body"]).unwrap_or_default(), &self.group)
            && (self.search.is_empty()
                || event_has_text(
                    &ev.repo,
                    ev.issue,
                    &ev.kind,
                    &ev.actor,
                    &ev.data.to_string(),
                    &self.search,
                ))
    }
}

/// Whether an event's repo, issue, kind, actor or payload contains `search`.
#[must_use]
pub fn event_has_text(repo: &str, issue: Option<u64>, kind: &str, actor: &str, data: &str, search: &str) -> bool {
    let target = issue.map_or_else(|| repo.to_owned(), |n| format!("{repo}#{n} {repo} #{n}"));
    format!("{target} {kind} {actor} {data}")
        .to_lowercase()
        .contains(&search.trim().to_lowercase())
}

/// What lies past the oldest event a list has loaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EventsEnd {
    #[default]
    More,
    PageLimit {
        reached: i64,
    },
    Failed,
    History,
    Full,
}

impl EventsEnd {
    /// Whether the list loads older events without a tap.
    #[must_use]
    pub const fn loads_by_itself(self, shown: usize, near_end: bool) -> bool {
        matches!(self, Self::More) && (shown < SCREENFUL || near_end)
    }

    #[must_use]
    pub const fn can_load(self) -> bool {
        !matches!(self, Self::History | Self::Full)
    }

    #[must_use]
    pub const fn button(self) -> &'static str {
        match self {
            Self::PageLimit { .. } => "Search further back",
            Self::Failed => "Retry loading older events",
            _ => "Load older events",
        }
    }

    #[must_use]
    pub fn note(self, now: i64) -> Option<String> {
        match self {
            Self::More => None,
            Self::PageLimit { reached } => {
                let age = fmt_age(reached, now);
                Some(if age.is_empty() || age == "just now" {
                    "Older events may match.".to_owned()
                } else {
                    format!("Searched back {age}. Older events may match.")
                })
            }
            Self::Failed => Some("Could not load older events.".to_owned()),
            Self::History => Some("No older events.".to_owned()),
            Self::Full => Some("Event limit reached.".to_owned()),
        }
    }
}

/// One load of older events: ask [`Self::request`] for a page, hand it to [`Self::accept`], repeat until `None`.
#[derive(Debug, Clone)]
pub struct EventLoad {
    scope: EventScope,
    kinds: Option<Vec<String>>,
    cursor: Option<i64>,
    page: usize,
    pages: usize,
    found: usize,
    cursor_ignored: bool,
    end: Option<EventsEnd>,
}

impl EventLoad {
    /// Starts below `before_seq`; `page` is the client's page size when every event in a page matches.
    #[must_use]
    pub fn new(scope: EventScope, before_seq: Option<i64>, page: usize) -> Self {
        Self {
            kinds: event_group_kinds(&scope.group),
            scope,
            cursor: before_seq,
            page: page.clamp(1, PAGE_MAX),
            pages: 0,
            found: 0,
            cursor_ignored: false,
            end: None,
        }
    }

    /// The next page to fetch, or `None` once the load is finished.
    #[must_use]
    pub fn request(&self) -> Option<EventsQuery> {
        let limit = if self.cursor_ignored {
            PAGE_MAX
        } else if self.pages == 0 && self.server_filters_all() {
            self.page
        } else {
            (FIRST_SCAN << self.pages.min(3)).min(PAGE_MAX)
        };
        self.end.is_none().then(|| EventsQuery {
            repo: Some(self.scope.repo.clone()).filter(|repo| !repo.is_empty()),
            limit: Some(limit),
            before_seq: self.cursor.filter(|_| !self.cursor_ignored),
            kinds: self.kinds.clone().unwrap_or_default(),
        })
    }

    /// Takes the requested page and returns its older events that belong in the list.
    pub fn accept(&mut self, page: Vec<EventRecord>) -> Vec<EventRecord> {
        let received = page.len();
        let cursor = self.cursor;
        let mut older = page;
        older.retain(|ev| cursor.is_none_or(|before| ev.seq < before));
        let Some((seq, reached)) = older.iter().map(|ev| (ev.seq, ev.ts)).min() else {
            if received > 0 && !self.cursor_ignored {
                self.cursor_ignored = true;
            } else {
                self.end = Some(EventsEnd::History);
            }
            return Vec::new();
        };
        let fetched = older.len();
        older.retain(|ev| self.scope.matches(ev));
        self.cursor = Some(seq);
        self.pages += 1;
        self.found += older.len();
        let filled = self.found >= self.page.min(SCREENFUL) || (self.server_filters_all() && older.len() == fetched);
        self.end = if self.cursor_ignored {
            Some(EventsEnd::History)
        } else if filled {
            Some(EventsEnd::More)
        } else if self.pages >= PAGES_PER_LOAD {
            Some(EventsEnd::PageLimit { reached })
        } else {
            None
        };
        older
    }

    /// Oldest event looked at so far, whether or not it matched.
    #[must_use]
    pub const fn cursor(&self) -> Option<i64> {
        self.cursor
    }

    /// Why the load stopped, or `None` while it has pages left.
    #[must_use]
    pub const fn end(&self) -> Option<EventsEnd> {
        self.end
    }

    const fn server_filters_all(&self) -> bool {
        self.kinds.is_some() && self.scope.search.is_empty()
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
