//! Where the daemon keeps its [`State`] across restarts.
//!
//! [`Store`] is the port; [`sqlite::SqliteStore`] is its first adapter. Every adapter passes the
//! same contract, the tests below: it loads back exactly the state it last saved. What a restart
//! means for that state is the daemon's business ([`Daemon::restart`](crate::daemon::Daemon)), not
//! the store's. The binary loads the state once at startup, and the socket loop saves it after
//! every event it handles.

pub mod sqlite;

use std::error::Error;
use std::fmt::{self, Display, Formatter};

use crate::daemon::State;

pub trait Store {
    /// The state last saved, or an empty one if nothing was.
    fn load(&self) -> Result<State, StoreError>;

    /// Replaces whatever was saved before.
    fn save(&mut self, state: &State) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(pub String);

impl Display for StoreError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for StoreError {}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use crate::actor::tests::{actor, goblin_of, golem_of, id};
    use crate::actor::{
        Actor, Author, Caps, Exit, Place, SessionFile, Supervision, Tools, Workspace,
    };
    use crate::daemon::State;
    use crate::message::{
        Delivery, Envelope, MessageId, Notice, Outcome, Outgoing, Tracked, WhenBusy,
    };

    use super::Store;
    use super::sqlite::SqliteStore;

    fn adapters() -> Vec<(&'static str, Box<dyn Store>)> {
        vec![(
            "sqlite",
            Box::new(SqliteStore::in_memory().expect("an in-memory database opens")),
        )]
    }

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::new(secs, 123_456_789)
    }

    fn exit() -> Exit {
        Exit {
            code: Some(1),
            tail: vec!["panicked".to_owned()],
        }
    }

    fn answered() -> Outcome {
        let transcript = SessionFile::try_from(PathBuf::from("/sessions/t.jsonl"))
            .expect("an absolute .jsonl path");
        Outcome::Answered {
            text: "done".to_owned(),
            transcript,
        }
    }

    fn outgoing(id: &str, when_busy: WhenBusy) -> Outgoing {
        Outgoing {
            id: MessageId::new(id),
            text: "hi".to_owned(),
            when_busy,
        }
    }

    /// An actor in every status, place and supervision, a golem among them, and a message of every
    /// kind in every delivery state.
    pub(crate) fn every_kind() -> State {
        let orc = actor(1, Supervision::Free);

        let mut goblin = goblin_of(1);
        goblin.connect();
        goblin.run();

        let mut idle = Actor::new(
            id(3),
            "idle".parse().expect("no whitespace"),
            SessionFile::try_from(PathBuf::from("/sessions/3.jsonl"))
                .expect("an absolute .jsonl path"),
            Place::Owned(Workspace {
                dir: PathBuf::from("/code/repo-idle"),
                source: PathBuf::from("/code/repo"),
                removed: None,
            }),
            "rex:block:3".parse().expect("a pane is a Rex block"),
            Supervision::Supervised {
                parent: id(1),
                caps: Caps {
                    force_push: true,
                    subagents: true,
                    tools: Tools::Only(["read".to_owned(), "bash".to_owned()].into()),
                },
            },
        );
        idle.connect();

        let mut dead = actor(4, Supervision::Free);
        dead.die(exit());

        let mut closed = Actor::new(
            id(5),
            "closed".parse().expect("no whitespace"),
            SessionFile::try_from(PathBuf::from("/sessions/5.jsonl"))
                .expect("an absolute .jsonl path"),
            Place::Owned(Workspace {
                dir: PathBuf::from("/code/repo-closed"),
                source: PathBuf::from("/code/repo"),
                removed: None,
            }),
            "rex:block:5".parse().expect("a pane is a Rex block"),
            Supervision::Free,
        );
        closed.workspace_removed(vec!["kpqvunts".parse().expect("a change id")]);
        closed.close();

        let mut golem = golem_of(1);
        golem.connect();

        let input = Envelope::address(
            outgoing("input", WhenBusy::Steer),
            Author::User,
            &goblin,
            at(1),
        );
        let request = Envelope::address(
            outgoing("request", WhenBusy::Queue),
            Author::Actor(id(4)),
            &goblin,
            at(2),
        )
        .named(|_| Some("dead".parse().expect("no whitespace")));
        let reply = request
            .reply_to(MessageId::new("reply"), answered(), at(3))
            .expect("a request gets a reply");
        let report = Envelope::report(
            MessageId::new("report"),
            &goblin,
            Outcome::Cancelled { partial: None },
            at(4),
        )
        .expect("a goblin reports");
        let down = Envelope::down(MessageId::new("down"), &goblin, exit(), at(5))
            .expect("a goblin sends down");
        let tick = Envelope::report(MessageId::new("tick"), &golem, answered(), at(7))
            .expect("a golem ticks its maker");
        let notice = Envelope::notice(
            MessageId::new("notice"),
            &idle,
            Notice::Adopted { by: id(1) },
            at(6),
        );

        let messages = [
            (input, Delivery::Queued),
            (request, Delivery::Delivered),
            (reply, Delivery::Consumed),
            (report, Delivery::Queued),
            (down, Delivery::Queued),
            (notice, Delivery::Delivered),
            (tick, Delivery::Queued),
        ];
        let messages = messages
            .into_iter()
            .map(|(envelope, delivery)| Tracked { envelope, delivery })
            .collect();

        State::new([orc, goblin, idle, dead, closed, golem], messages)
    }

    #[test]
    fn an_empty_store_loads_an_empty_state() {
        for (adapter, store) in adapters() {
            let loaded = store.load().expect("an empty store loads");
            assert_eq!((adapter, loaded), (adapter, State::default()));
        }
    }

    #[test]
    fn a_saved_state_loads_back_as_it_was() {
        for (adapter, mut store) in adapters() {
            store.save(&every_kind()).expect("the save succeeds");
            let loaded = store.load().expect("the load succeeds");
            assert_eq!((adapter, loaded), (adapter, every_kind()));
        }
    }

    #[test]
    fn a_save_replaces_the_state_saved_before() {
        let later = State::new([actor(1, Supervision::Free)], Vec::new());

        for (adapter, mut store) in adapters() {
            store.save(&every_kind()).expect("the first save succeeds");
            store.save(&later).expect("the second save succeeds");
            let loaded = store.load().expect("the load succeeds");
            assert_eq!((adapter, loaded), (adapter, later.clone()));
        }
    }
}
