use futures_util::FutureExt;
use proptest::collection::vec;
use proptest::prelude::*;

use super::*;
use crate::client::ClientConfig;
use crate::models::{RepoSetupSnapshot, SetupSnapshot};

#[derive(Default)]
struct Ends(Mutex<Vec<Option<ClientError>>>);

impl StreamCallbacks for Ends {
    fn on_state(&self, _: BoardState) {}
    fn on_connection(&self, _: ConnectionState) {}
    fn on_event(&self, _: SseEvent) {}
    fn on_end(&self, error: Option<ClientError>) {
        lock_unpoisoned(&self.0).push(error);
    }
}

fn store() -> Arc<BoardStore> {
    BoardStore::open(
        DroverClient::new(ClientConfig::new("http://127.0.0.1:9")).unwrap(),
        None,
    )
}

fn error() -> impl Strategy<Value = ClientError> {
    let status = prop_oneof![prop::sample::select(vec![401, 403, 404, 429, 500, 503]), 100..600_u16];
    prop_oneof![
        (status, "[ab]?").prop_map(|(status, message)| ClientError::Http { status, message }),
        ("[ab]", any::<bool>()).prop_map(|(message, offline)| ClientError::Network { message, offline }),
        "[ab]".prop_map(|message| ClientError::Decode { message }),
        "[ab]".prop_map(|url| ClientError::BadUrl { url }),
        "[ab]".prop_map(|message| ClientError::Local { message }),
        "[ab]".prop_map(|message| ClientError::Cache { message }),
    ]
}

#[derive(Debug, Clone)]
enum Step {
    Begin,
    Supersede,
    Rotate(Option<String>),
    Apply {
        run: prop::sample::Index,
        live: bool,
        setup_fails: bool,
    },
    Commit(prop::sample::Index),
    Fail {
        run: prop::sample::Index,
        live: bool,
        error: ClientError,
    },
}

fn step() -> impl Strategy<Value = Step> {
    let run = any::<prop::sample::Index>;
    prop_oneof![
        3 => Just(Step::Begin),
        1 => Just(Step::Supersede),
        1 => prop::option::of("[AB]").prop_map(Step::Rotate),
        4 => (run(), prop::bool::weighted(0.8), any::<bool>())
            .prop_map(|(run, live, setup_fails)| Step::Apply { run, live, setup_fails }),
        1 => run().prop_map(Step::Commit),
        2 => (run(), any::<bool>(), error()).prop_map(|(run, live, error)| Step::Fail { run, live, error }),
    ]
}

struct Run {
    ticket: RefreshTicket,
    setup_seq: u64,
    token: Option<String>,
    at: i64,
}

fn board(run: &Run, setup_fails: bool) -> BoardSnapshot {
    let setup = || SetupSnapshot {
        repos: vec![RepoSetupSnapshot {
            repo: run.setup_seq.to_string(),
            scanned_at: None,
            gaps: Vec::new(),
        }],
    };
    BoardSnapshot {
        fetched_at: run.at,
        setup: (!setup_fails).then(setup),
        setup_error: setup_fails.then(|| "boom".to_owned()),
        ..BoardSnapshot::default()
    }
}

fn shown_setup(state: &BoardState) -> u64 {
    let repo = state.snapshot.setup.as_ref().and_then(|setup| setup.repos.first());
    repo.map_or(0, |repo| repo.repo.parse().unwrap())
}

#[derive(Default)]
struct Model {
    runs: Vec<Run>,
    newest: Option<usize>,
    token: Option<String>,
    shown: i64,
    setup: u64,
}

impl Model {
    fn pick(&self, run: prop::sample::Index) -> Option<(&Run, bool)> {
        let at = (!self.runs.is_empty()).then(|| run.index(self.runs.len()))?;
        Some((&self.runs[at], self.newest == Some(at)))
    }
}

fn fail(
    store: &BoardStore,
    model: &Model,
    run: prop::sample::Index,
    live: bool,
    error: &ClientError,
) -> Result<(), TestCaseError> {
    let Some((run, newest)) = model.pick(run) else {
        return Ok(());
    };
    let before = store.lock().last_error.clone();
    let sink = Ends::default();
    let failed = store.fail_refresh(&run.ticket, || live, &sink, error.clone());
    let told = failed.now_or_never().unwrap().is_err();
    prop_assert_eq!(
        told,
        (live && newest) || (error.stops_stream() && run.token == model.token)
    );
    let wanted = if live && newest {
        Some(error.to_string())
    } else {
        before
    };
    prop_assert_eq!(&store.lock().last_error, &wanted);
    Ok(())
}

fn apply(store: &BoardStore, model: &mut Model, step: Step) -> Result<(), TestCaseError> {
    match step {
        Step::Begin => {
            let setup_seq = store.setup_clock.begin();
            model.newest = Some(model.runs.len());
            model.runs.push(Run {
                ticket: store.begin_refresh(),
                setup_seq,
                token: model.token.clone(),
                at: i64::try_from(setup_seq).unwrap(),
            });
        }
        Step::Supersede => {
            store.supersede_refreshes();
            model.newest = None;
        }
        Step::Rotate(token) => {
            store.client.set_bearer_token(token.clone());
            if model.token != token {
                (model.token, model.newest) = (token, None);
            }
        }
        Step::Apply { run, live, setup_fails } => {
            let Some((run, newest)) = model.pick(run) else {
                return Ok(());
            };
            let (at, seq) = (run.at, run.setup_seq);
            let applied = store.reduce_snapshot(&run.ticket, || live, board(run, setup_fails), seq);
            prop_assert_eq!(applied.is_some(), live && newest);
            if live && newest {
                model.shown = at;
                if !setup_fails {
                    model.setup = model.setup.max(seq);
                }
            }
        }
        Step::Commit(run) => {
            let Some((run, newest)) = model.pick(run) else {
                return Ok(());
            };
            let (at, mut saves) = (run.at, 0);
            let (applied, _) = store.commit(&run.ticket, &board(run, true), |_| saves += 1);
            prop_assert_eq!((applied, saves), (newest, i32::from(newest)));
            if newest {
                model.shown = at;
            }
        }
        Step::Fail { run, live, error } => fail(store, model, run, live, &error)?,
    }
    Ok(())
}

proptest! {
    #[test]
    fn prop_only_the_newest_refresh_of_this_login_changes_the_board(trace in vec(step(), 1..32)) {
        let store = store();
        let mut model = Model::default();
        for step in trace {
            apply(&store, &mut model, step)?;
            let state = store.lock();
            prop_assert_eq!(state.snapshot.fetched_at, model.shown);
            prop_assert_eq!(shown_setup(&state), model.setup);
        }
    }

    #[test]
    fn prop_a_stream_ends_once_when_refused_and_goes_on_after_any_other_error(
        outcomes in vec(prop_oneof![1 => Just(None), 3 => error().prop_map(Some)], 1..16),
        rotates_at in 0..32_usize,
    ) {
        let store = store();
        let sink = Ends::default();
        let watch = Watch {
            store: &store,
            epoch: store.client.auth_epoch(),
            options: WatchOptions::default,
            callbacks: &sink,
        };
        for (turn, outcome) in outcomes.into_iter().enumerate() {
            watch.connection_changed(ConnectionState::Live).now_or_never().unwrap();
            if turn == rotates_at {
                store.client.set_bearer_token(Some("rotated".to_owned()));
            }
            let before = store.lock().clone();
            let goes_on = watch.settle(outcome.clone().map_or(Ok(()), Err)).now_or_never().unwrap();
            let after = store.lock().clone();
            if turn >= rotates_at {
                prop_assert!(!goes_on && after == before);
                prop_assert!(lock_unpoisoned(&sink.0).is_empty());
                return Ok(());
            }
            let refused = outcome.as_ref().is_some_and(ClientError::stops_stream);
            let offline = matches!(outcome, Some(ClientError::Network { offline: true, .. }));
            prop_assert_eq!(goes_on, !refused);
            prop_assert_eq!(after.connection == ConnectionState::Disconnected, refused);
            prop_assert_eq!(after.connection == ConnectionState::Offline, offline);
            prop_assert_eq!(after.connection == ConnectionState::Reconnecting, !refused && !offline);
            prop_assert!(after.stale);
            if let Some(error) = &outcome {
                prop_assert_eq!(after.last_error, Some(error.to_string()));
            }
            let ends = lock_unpoisoned(&sink.0).clone();
            prop_assert_eq!(ends, if refused { vec![outcome] } else { Vec::new() });
            if refused {
                return Ok(());
            }
        }
    }

    #[test]
    fn prop_a_delivery_waits_for_every_earlier_one_and_for_no_other(
        gone in vec(any::<prop::sample::Index>(), 1..12),
        joins in vec(any::<bool>(), 12),
    ) {
        let queue = DeliveryQueue::default();
        let mut waiting: Vec<_> = gone.iter().map(|_| queue.ticket()).collect();
        for (gone, joins) in gone.iter().zip(joins) {
            for (at, ticket) in waiting.iter().enumerate() {
                prop_assert_eq!(ticket.wait_turn().now_or_never().is_some(), at == 0);
            }
            waiting.remove(gone.index(waiting.len()));
            if joins {
                waiting.push(queue.ticket());
            }
            if waiting.is_empty() {
                break;
            }
        }
    }
}
