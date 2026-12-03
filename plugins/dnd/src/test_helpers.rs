//! Builders the test modules share, so each names a test actor, pane or outcome the same way.

use std::path::PathBuf;
use std::time::SystemTime;

use uuid::Uuid;

use crate::actor::{Actor, ActorId, Caps, Name, Pane, Place, SessionFile, Supervision};
use crate::golem::{Golem, Timing};
use crate::message::Outcome;

pub(crate) fn id(n: u128) -> ActorId {
    ActorId::from(Uuid::from_u128(n))
}

pub(crate) fn actor(n: u128, supervision: Supervision) -> Actor {
    Actor::new(
        id(n),
        format!("actor-{n}")
            .parse()
            .expect("test names have no whitespace"),
        SessionFile::try_from(PathBuf::from(format!("/sessions/{n}.jsonl")))
            .expect("test session files are absolute .jsonl paths"),
        Place::Borrowed(PathBuf::from("/repo")),
        format!("rex:block:{n}")
            .parse()
            .expect("test panes are Rex blocks"),
        supervision,
    )
}

pub(crate) fn goblin_of(parent: u128) -> Actor {
    actor(
        2,
        Supervision::Supervised {
            parent: id(parent),
            caps: Caps::default(),
        },
    )
}

/// A golem, actor 6, of actor `maker`.
pub(crate) fn golem_of(maker: u128) -> Actor {
    let golem = Golem::new(
        id(maker),
        "anthropic/claude-haiku-5-5"
            .parse()
            .expect("a model with a provider"),
        "check the build".to_owned(),
        Timing::default(),
        SystemTime::UNIX_EPOCH,
    );
    actor(6, Supervision::Golem(golem))
}

pub(crate) fn name(name: &str) -> Name {
    name.parse().expect("test names have no whitespace")
}

pub(crate) fn pane(text: &str) -> Pane {
    text.parse().expect("test panes are Rex blocks")
}

pub(crate) fn answered(text: &str) -> Outcome {
    let transcript =
        SessionFile::try_from(PathBuf::from("/sessions/t.jsonl")).expect("an absolute .jsonl path");
    Outcome::Answered {
        text: text.to_owned(),
        transcript,
    }
}
