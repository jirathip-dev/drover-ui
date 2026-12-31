use proptest::collection::vec;
use proptest::prelude::*;

use super::*;

struct TempCache {
    dir: PathBuf,
    cache: SnapshotCache,
}

impl TempCache {
    fn new() -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("drover-client-cache-props-{}-{seq}", std::process::id()));
        let cache = SnapshotCache::new(dir.join("board.json"));
        Self { dir, cache }
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

fn scope() -> impl Strategy<Value = (String, String, Option<String>)> {
    let host = prop::sample::select(vec!["http://a:1", "http://a:12", "https://a:1", "http://b:1"]);
    let token = prop::option::of(prop_oneof![Just("SECRET!A".to_owned()), "SECRET![A-Z]{0,8}"]);
    (host, "/{0,3}", token).prop_map(|(host, slashes, token)| (host.to_owned(), slashes, token))
}

fn snapshot(fetched_at: i64) -> BoardSnapshot {
    BoardSnapshot {
        fetched_at,
        ..BoardSnapshot::default()
    }
}

#[derive(Debug, Clone)]
enum Step {
    Save(i64),
    Clear,
    Capture,
    SaveCaptured { at: i64, current: bool },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0..1000_i64).prop_map(Step::Save),
        Just(Step::Clear),
        Just(Step::Capture),
        (0..1000_i64, any::<bool>()).prop_map(|(at, current)| Step::SaveCaptured { at, current }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_a_snapshot_loads_only_in_the_scope_that_saved_it(saved in scope(), asked in scope(), at in any::<i64>()) {
        let temp = TempCache::new();
        let scope_of = |(host, slashes, token): &(String, String, Option<String>)| {
            CacheScope::new(&format!("{host}{slashes}"), token.as_deref())
        };
        temp.cache.save(&scope_of(&saved), &snapshot(at)).unwrap();

        let same = saved.0 == asked.0 && saved.2 == asked.2;
        prop_assert_eq!(temp.cache.load(&scope_of(&asked)).unwrap(), same.then(|| snapshot(at)));
        prop_assert_eq!(temp.cache.load(&scope_of(&saved)).unwrap(), Some(snapshot(at)));
        prop_assert!(!fs::read_to_string(temp.cache.path()).unwrap().contains("SECRET!"));
        prop_assert_eq!(fs::read_dir(&temp.dir).unwrap().count(), 1);
    }

    #[test]
    fn prop_a_save_started_before_a_clear_never_lands(steps in vec(step(), 1..12)) {
        let temp = TempCache::new();
        let scope = CacheScope::new("http://a:1", None);
        let (mut stored, mut clears, mut captured) = (None, 0, 0);
        let mut generation = temp.cache.generation();
        for step in steps {
            match step {
                Step::Save(at) => {
                    temp.cache.save(&scope, &snapshot(at)).unwrap();
                    stored = Some(snapshot(at));
                }
                Step::Clear => {
                    temp.cache.clear().unwrap();
                    (stored, clears) = (None, clears + 1);
                }
                Step::Capture => (generation, captured) = (temp.cache.generation(), clears),
                Step::SaveCaptured { at, current } => {
                    let wrote = temp.cache.save_if_current(generation, &scope, &snapshot(at), || current).unwrap();
                    prop_assert_eq!(wrote, current && captured == clears);
                    if wrote {
                        stored = Some(snapshot(at));
                    }
                }
            }
            prop_assert_eq!(&temp.cache.load(&scope).unwrap(), &stored);
        }
    }
}
