//! What a client asks the daemon to do.
//!
//! [`Spawn`] makes a new actor from a [`Context`] (a fork pi wrote, or nothing) in a [`Folder`]
//! (borrowed, or a new jj workspace), under a [`Supervision`]. [`Command::Background`] is `/bg`:
//! the fork becomes a free actor and the caller its goblin. The rest act on existing actors:
//! [`Command::Resume`] restarts a dead one without touching its edge, while [`Command::Adopt`] and
//! [`Command::Free`] change only the edge.

use std::path::PathBuf;

use crate::actor::{ActorId, Caps, Name, SessionFile, Supervision};
use crate::message::Outgoing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Spawn(Spawn),
    Background {
        name: Name,
        fork: SessionFile,
        caps: Caps,
    },
    /// Restarts a dead actor's nvim and pi in its folder. Its parent stays as it was.
    Resume {
        actor: ActorId,
    },
    /// Makes a live actor the caller's goblin, under `caps` from its next tool call.
    Adopt {
        actor: ActorId,
        caps: Caps,
    },
    /// Cuts the actor's edge to its parent and lifts its policy from its next tool call.
    Free {
        actor: ActorId,
    },
    Send(Outgoing),
    Peek {
        actor: ActorId,
    },
    List,
    /// Stops the actor and removes its workspace if it owns one.
    Close {
        actor: ActorId,
        recursive: bool,
    },
    /// Moves the user's nvim UI to the actor's nvim server.
    Switch {
        actor: ActorId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawn {
    pub name: Name,
    pub context: Context,
    pub folder: Folder,
    pub supervision: Supervision,
    /// `provider/id[:thinking]`; the caller's model when absent.
    pub model: Option<String>,
    /// The first input, from the parent.
    pub task: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Context {
    /// A fork of the caller's session that pi already wrote. The daemon rewrites its cwd.
    Fork(SessionFile),
    /// A new session that starts with only the task.
    Fresh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// Work in this folder without owning it: a read-only goblin.
    Borrow(PathBuf),
    /// Add a jj workspace from this one with `agent-workspace` and own it.
    NewWorkspace { from: PathBuf },
}
