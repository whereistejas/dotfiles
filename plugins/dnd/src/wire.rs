//! The lines on `dnd.sock`, one JSON value each once a serialiser is chosen.
//!
//! The first line on a connection is an [`Opening`]. The CLI or servery sends one command for the
//! user as [`Opening::Command`] and reads one [`Response`]. A pi says [`Opening::Pi`] and keeps the
//! connection open; its commands come from the actor that said hello, so an actor can't pass itself
//! off as the user or another actor: it sends [`PiLine`]s, and the daemon pushes [`DaemonLine`]s, delivering
//! messages and changes to its supervision.
//!
//! ```text
//!  pi                           daemon
//!   ── Opening::Pi(Hello) ──────▶
//!   ◀──────────── Deliver(env) ──
//!   ── Accepted(id) ────────────▶   pi took it into the conversation
//!   ── Consumed(id) ────────────▶   the model saw it
//!   ── Settled(outcome) ────────▶   daemon sends the report and owed replies
//!   ◀──── Supervision(Free) ─────   after `free`: lift the policy
//! ```

use std::path::PathBuf;

use crate::actor::{Actor, ActorId, NvimServer, SessionFile, Supervision};
use crate::command::Command;
use crate::message::{Envelope, MessageId, Outcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    Pi(Hello),
    Command(Command),
}

/// Who a pi is. A pi that `dnd` didn't start registers as a free actor in a borrowed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub actor: ActorId,
    pub session: SessionFile,
    pub cwd: PathBuf,
    pub nvim: NvimServer,
}

/// Every later line from a pi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PiLine {
    Accepted(MessageId),
    Consumed(MessageId),
    Settled(Outcome),
    Command(Command),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonLine {
    Deliver(Envelope),
    /// The actor was adopted or freed. Its policy hook follows this from its next tool call.
    Supervision(Supervision),
    Response(Response),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Done,
    Spawned(ActorId),
    Actors(Vec<Actor>),
    /// A compact view of an actor's progress, for `peek`.
    Progress(String),
    Refused(String),
}
