//! The messages the daemon routes between actors and the user.
//!
//! A sender writes an [`Outgoing`]: text for one actor, and what to do with it if that actor is
//! busy ([`WhenBusy`]). The daemon [addresses](Outgoing::address) it into an [`Envelope`], picking
//! the [`Body`] from the sender's relation to the recipient: from its parent or the user it's
//! [`Body::Input`], from anyone else a [`Body::Request`] that is owed one [`Body::Reply`]. The
//! daemon writes the rest itself: a [`Body::Report`] to the parent at every settle of a supervised
//! actor, [`Body::Down`] when one dies, and [`Body::Notice`]s.
//!
//! ```text
//!   Outgoing ──address──▶ Envelope { Input | Request }
//!                                        │
//!   settle ──▶ Report to the parent      └──▶ Reply { re } at the next settle
//! ```
//!
//! [`Tracked`] pairs an envelope with its [`Delivery`] state. Only a request gets an answer, so
//! messages can't make two actors answer each other forever.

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub id: MessageId,
    pub to: ActorId,
    pub text: String,
    pub when_busy: WhenBusy,
}

impl Outgoing {
    /// `recipient` is the actor `to` names.
    pub fn address(self, from: Author, recipient: &Actor, at: SystemTime) -> Envelope {
        let Self {
            id,
            to,
            text,
            when_busy,
        } = self;

        let body = match &from {
            Author::User => Body::Input { text, when_busy },
            Author::Actor(sender) if recipient.is_supervised_by(sender) => {
                Body::Input { text, when_busy }
            }
            Author::Actor(_) => Body::Request { text, when_busy },
        };

        Envelope {
            id,
            from: from.into(),
            to,
            body,
            at,
        }
    }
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
    pub id: MessageId,
    pub from: Sender,
    pub to: ActorId,
    pub body: Body,
    pub at: SystemTime,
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

impl Body {
    pub fn owes_reply(&self) -> bool {
        match self {
            Self::Request { .. } => true,
            Self::Input { .. }
            | Self::Reply { .. }
            | Self::Report(_)
            | Self::Down { .. }
            | Self::Notice(_) => false,
        }
    }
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

    use crate::actor::{
        Actor, ActorId, Caps, Name, NvimServer, Place, SessionFile, Status, Supervision,
    };

    use super::{Author, Body, MessageId, Outgoing, WhenBusy};

    fn goblin_of(parent: &str) -> Actor {
        Actor {
            id: ActorId::new("goblin"),
            name: Name::new("goblin-75-loan-variants"),
            session: SessionFile::new("/sessions/goblin.jsonl"),
            place: Place::Borrowed(PathBuf::from("/repo")),
            nvim: NvimServer {
                socket: PathBuf::from("/run/goblin.pipe"),
            },
            supervision: Supervision::Supervised {
                parent: ActorId::new(parent),
                caps: Caps::default(),
            },
            status: Status::Idle,
        }
    }

    #[test]
    fn the_relation_to_the_recipient_picks_the_body() {
        let recipient = goblin_of("orc");
        let outgoing = Outgoing {
            id: MessageId::new("m1"),
            to: recipient.id.clone(),
            text: "skip the tests".to_owned(),
            when_busy: WhenBusy::Steer,
        };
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
                outgoing
                    .clone()
                    .address(from.clone(), &recipient, SystemTime::UNIX_EPOCH);
            assert_eq!((&from, &envelope.body), (&from, expected));
        }
    }
}
