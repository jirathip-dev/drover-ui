use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What kind of thing waits for the owner. A newer server may add kinds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NeedKind {
    Ask,
    StuckLane,
    Mirror,
    #[default]
    #[serde(other)]
    Other,
}

wire_struct! {
    /// One thing that waits for the owner. `id` stays the same while the problem lasts.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NeedItem {
        @req pub id: String, pub kind: NeedKind, pub repo: String, pub issue: Option<u64>, pub pr: Option<u64>,
        pub title: String, pub since: i64, pub agent: Option<String>,
    }
}

wire_struct! {
    /// A source the server could not read, so a problem there would be missing from the items.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Unreadable { pub source: String, pub repo: Option<String>, pub detail: String }
}

wire_struct! {
    /// Response from `GET /api/v1/needs-you`. `ok` is true only when nothing waits and every source was read.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NeedsYou { @req pub ok: bool, pub items: Vec<NeedItem>, pub unreadable: Vec<Unreadable> }
}

wire_struct! {
    /// One pet the server keeps. `sheet` is the path of its picture and changes when the picture does.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Pet { @req pub id: String, pub name: String, pub rows: u32, pub sheet: String }
}

wire_struct! {
    /// Response from `GET /api/v1/pets`. An agent missing from `agents` uses `default`.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PetList { @req pub pets: Vec<Pet>, pub agents: BTreeMap<String, String>, pub default: String }
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
