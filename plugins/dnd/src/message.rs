//! The messages the daemon routes between actors and the user.
//!
//! Every [`Envelope`] is made by one of its constructors, each of which applies one rule of the
//! protocol:
//!
//! - [`Envelope::address`] turns an [`Outgoing`] into [`Body::Input`] when it comes from the
//!   recipient's parent or the user, and into [`Body::Request`] when it comes from anyone else.
//! - [`Envelope::reply_to`] answers a request, and only a request, so messages can't make two
//!   actors answer each other forever.
//! - [`Envelope::report`] and [`Envelope::down`] go to a supervised actor's parent; a free actor
//!   has nobody to tell.
//! - [`Envelope::notice`] tells an actor it was freed or adopted.
//!
//! ```text
//!   Outgoing ──address──▶ Input | Request ──reply_to──▶ Reply { re }
//!   settle ───report────▶ Report to the parent
//!   death ────down──────▶ Down to the parent
//! ```
//!
//! [`Tracked`] pairs an envelope with its [`Delivery`] state.

use std::time::SystemTime;

use crate::actor::{Actor, ActorId, Exit, SessionFile};

/// Chosen by the sender. Sending the same id twice returns the first message, so a client may
/// retry after a crash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageId(String);

impl MessageId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// Who can write an [`Outgoing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    User,
    Actor(ActorId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sender {
    User,
    Actor(ActorId),
    Daemon,
}

impl From<Author> for Sender {
    fn from(author: Author) -> Self {
        match author {
            Author::User => Self::User,
            Author::Actor(id) => Self::Actor(id),
        }
    }
}

/// Text for one actor, before the daemon knows what kind of message it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub id: MessageId,
    pub text: String,
    pub when_busy: WhenBusy,
}

/// How a message reaches an actor that is in the middle of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhenBusy {
    /// At the next safe point of the current run, after the tool call in flight.
    #[default]
    Steer,
    /// As a follow-up once the current run settles.
    Queue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    id: MessageId,
    from: Sender,
    to: ActorId,
    body: Body,
    at: SystemTime,
}

impl Envelope {
    pub fn address(outgoing: Outgoing, from: Author, to: &Actor, at: SystemTime) -> Self {
        let Outgoing {
            id,
            text,
            when_busy,
        } = outgoing;

        let body = match &from {
            Author::User => Body::Input { text, when_busy },
            Author::Actor(sender) if to.parent() == Some(sender) => Body::Input { text, when_busy },
            Author::Actor(_) => Body::Request { text, when_busy },
        };

        Self {
            id,
            from: from.into(),
            to: to.id().clone(),
            body,
            at,
        }
    }

    /// `None` unless this is a request: nothing else gets an answer.
    pub fn reply_to(&self, id: MessageId, outcome: Outcome, at: SystemTime) -> Option<Self> {
        let to = match (&self.body, &self.from) {
            (Body::Request { .. }, Sender::Actor(requester)) => requester.clone(),
            (Body::Request { .. }, Sender::User | Sender::Daemon) => return None,
            (
                Body::Input { .. }
                | Body::Reply { .. }
                | Body::Report(_)
                | Body::Down { .. }
                | Body::Notice(_),
                _,
            ) => return None,
        };

        let body = Body::Reply {
            re: self.id.clone(),
            outcome,
        };
        Some(Self {
            id,
            from: Sender::Actor(self.to.clone()),
            to,
            body,
            at,
        })
    }

    /// `None` for a free actor.
    pub fn report(id: MessageId, from: &Actor, outcome: Outcome, at: SystemTime) -> Option<Self> {
        let parent = from.parent()?.clone();
        Some(Self {
            id,
            from: Sender::Actor(from.id().clone()),
            to: parent,
            body: Body::Report(outcome),
            at,
        })
    }

    /// `None` for a free actor.
    pub fn down(id: MessageId, dead: &Actor, exit: Exit, at: SystemTime) -> Option<Self> {
        let parent = dead.parent()?.clone();
        let body = Body::Down {
            actor: dead.id().clone(),
            exit,
        };
        Some(Self {
            id,
            from: Sender::Daemon,
            to: parent,
            body,
            at,
        })
    }

    pub fn notice(id: MessageId, to: &Actor, notice: Notice, at: SystemTime) -> Self {
        Self {
            id,
            from: Sender::Daemon,
            to: to.id().clone(),
            body: Body::Notice(notice),
            at,
        }
    }

    pub fn body(&self) -> &Body {
        &self.body
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// From the recipient's parent or the user. Its next report covers it.
    Input {
        text: String,
        when_busy: WhenBusy,
    },
    /// From anyone else. The recipient owes it one reply, sent at its next settle.
    Request {
        text: String,
        when_busy: WhenBusy,
    },
    Reply {
        re: MessageId,
        outcome: Outcome,
    },
    /// To the parent, at every settle of a supervised actor.
    Report(Outcome),
    /// To the parent, when a goblin's pi or nvim dies.
    Down {
        actor: ActorId,
        exit: Exit,
    },
    /// Shown without starting a turn.
    Notice(Notice),
}

/// How a run settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// `text` is the final answer; the transcript has the rest.
    Answered {
        text: String,
        transcript: SessionFile,
    },
    Cancelled {
        partial: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Freed,
    Adopted { by: ActorId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    pub envelope: Envelope,
    pub delivery: Delivery,
}

/// A request also counts as answered once a reply names it in `re`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Queued,
    /// pi took it into the conversation.
    Delivered,
    /// The model has seen it.
    Consumed,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use crate::actor::{Actor, ActorId, Caps, NvimServer, Place, SessionFile, Supervision};

    use super::{Author, Body, Envelope, MessageId, Outcome, Outgoing, WhenBusy};

    fn actor(id: &str, supervision: Supervision) -> Actor {
        Actor::new(
            ActorId::new(id),
            id.parse().expect("test names have no whitespace"),
            SessionFile::try_from(PathBuf::from(format!("/sessions/{id}.jsonl")))
                .expect("test session files are absolute .jsonl paths"),
            Place::Borrowed(PathBuf::from("/repo")),
            NvimServer {
                socket: PathBuf::from(format!("/run/{id}.pipe")),
            },
            supervision,
        )
    }

    fn goblin_of(parent: &str) -> Actor {
        actor(
            "goblin",
            Supervision::Supervised {
                parent: ActorId::new(parent),
                caps: Caps::default(),
            },
        )
    }

    fn outgoing() -> Outgoing {
        Outgoing {
            id: MessageId::new("m1"),
            text: "skip the tests".to_owned(),
            when_busy: WhenBusy::Steer,
        }
    }

    fn cancelled() -> Outcome {
        Outcome::Cancelled { partial: None }
    }

    #[test]
    fn the_relation_to_the_recipient_picks_the_body() {
        let goblin = goblin_of("orc");
        let input = Body::Input {
            text: "skip the tests".to_owned(),
            when_busy: WhenBusy::Steer,
        };
        let request = Body::Request {
            text: "skip the tests".to_owned(),
            when_busy: WhenBusy::Steer,
        };

        let cases = [
            (Author::User, &input),
            (Author::Actor(ActorId::new("orc")), &input),
            (Author::Actor(ActorId::new("peer")), &request),
        ];

        for (from, expected) in cases {
            let envelope =
                Envelope::address(outgoing(), from.clone(), &goblin, SystemTime::UNIX_EPOCH);
            assert_eq!((&from, envelope.body()), (&from, expected));
        }
    }

    #[test]
    fn only_a_request_gets_a_reply() {
        let goblin = goblin_of("orc");

        let cases = [(ActorId::new("orc"), false), (ActorId::new("peer"), true)];

        for (from, replied) in cases {
            let envelope = Envelope::address(
                outgoing(),
                Author::Actor(from.clone()),
                &goblin,
                SystemTime::UNIX_EPOCH,
            );
            let reply =
                envelope.reply_to(MessageId::new("r1"), cancelled(), SystemTime::UNIX_EPOCH);
            assert_eq!((&from, reply.is_some()), (&from, replied));
        }
    }

    #[test]
    fn only_a_supervised_actor_reports() {
        let cases = [
            (goblin_of("orc"), true),
            (actor("orc", Supervision::Free), false),
        ];

        for (from, reported) in cases {
            let report = Envelope::report(
                MessageId::new("r1"),
                &from,
                cancelled(),
                SystemTime::UNIX_EPOCH,
            );
            assert_eq!((from.id(), report.is_some()), (from.id(), reported));
        }
    }
}
