//! An actor is one pi session together with the nvim server its terminal runs in and the folder it
//! works in.
//!
//! [`Actor`] is keyed by [`ActorId`], the pi session id, which stays the same across resume, adopt
//! and free. [`Supervision`] is the actor's one edge in the tree: free, or supervised by a parent
//! under [`Caps`]. Only the child stores the edge, so an Orc's goblins are the actors whose parent
//! it is. [`Place`] says whether the actor owns its folder as a [`Workspace`] or borrows one, and
//! [`Status`] tracks its process.
//!
//! ```text
//!            Orc (Free)
//!           /          \
//!   goblin (Supervised)  goblin (Supervised)
//!   Place::Owned         Place::Borrowed
//! ```

use std::path::{Path, PathBuf};

/// A pi session id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActorId(String);

impl ActorId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// What the user and other actors call an actor, e.g. `goblin-75-loan-variants`. pi shows it as
/// the session name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name(String);

impl Name {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// A pi session's JSONL file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile(PathBuf);

impl SessionFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub id: ActorId,
    pub name: Name,
    pub session: SessionFile,
    pub place: Place,
    pub nvim: NvimServer,
    pub supervision: Supervision,
    pub status: Status,
}

impl Actor {
    pub fn is_supervised_by(&self, id: &ActorId) -> bool {
        self.supervision.parent() == Some(id)
    }
}

/// The folder an actor works in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A folder the actor doesn't own: its Orc's for a read-only goblin, or wherever the user
    /// started pi.
    Borrowed(PathBuf),
    /// A jj workspace made for the actor. Closing the actor removes it.
    Owned(Workspace),
}

impl Place {
    pub fn cwd(&self) -> &Path {
        match self {
            Self::Borrowed(dir) => dir,
            Self::Owned(workspace) => &workspace.dir,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub dir: PathBuf,
    /// The workspace it was added from, where its commits get integrated.
    pub source: PathBuf,
}

/// The headless nvim whose terminal runs the actor's pi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvimServer {
    pub socket: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Supervision {
    /// Answers to nobody and runs under no policy, like a pi the user started.
    Free,
    /// Reports to `parent` at every settle and works under `caps`.
    Supervised { parent: ActorId, caps: Caps },
}

impl Supervision {
    pub fn parent(&self) -> Option<&ActorId> {
        match self {
            Self::Free => None,
            Self::Supervised { parent, .. } => Some(parent),
        }
    }

    /// The restrictions on the actor's tool calls; `None` means it may do anything.
    pub fn caps(&self) -> Option<&Caps> {
        match self {
            Self::Free => None,
            Self::Supervised { caps, .. } => Some(caps),
        }
    }
}

/// What a supervised actor may do beyond the base policy, which allows committing, pushing and
/// MR writes, and writing only inside jj working copies and temporary folders.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Caps {
    pub force_push: bool,
    /// May spawn goblins of its own.
    pub subagents: bool,
    pub tools: Tools,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Tools {
    #[default]
    All,
    Only(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// nvim and pi are starting, and pi hasn't connected yet.
    Starting,
    Running,
    Idle,
    Dead(Exit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: Option<i32>,
    /// The terminal's last lines.
    pub tail: Vec<String>,
}
