const MAX_RELOADS: u8 = 3;
const MAX_MARKER: usize = 128;

/// Build markers from each source that names one. The first marker of a source is the build on screen.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Builds([Option<String>; 3]);

impl Builds {
    /// The marker of a newer build, or `None` while `source` still names the one on screen.
    pub fn newer<'a>(&mut self, source: usize, marker: Option<&'a str>) -> Option<&'a str> {
        let id = marker
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.len() <= MAX_MARKER)?;
        let on_screen = self.0.get_mut(source)?.get_or_insert_with(|| id.to_owned());
        (on_screen != id).then_some(id)
    }
}

pub(crate) fn fingerprint(text: &str) -> Option<&str> {
    let id = text.trim();
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

pub(crate) fn may_reload(attempts: u8, unfinished: &[bool]) -> bool {
    attempts < MAX_RELOADS && !unfinished.contains(&true)
}
