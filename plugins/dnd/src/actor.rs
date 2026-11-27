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

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::PathBuf;
use std::str::FromStr;

/// A pi session id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActorId(String);

impl ActorId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// What the user and other actors call an actor, e.g. `goblin-75-loan-variants`. pi shows it as
/// the session name. It has no whitespace, so it reads as one word on a command line and in a
/// message tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name(String);

impl FromStr for Name {
    type Err = NameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        if name.chars().any(char::is_whitespace) {
            return Err(NameError::Whitespace);
        }

        Ok(Self(name.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Whitespace,
}

impl Display for NameError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a name can't be empty"),
            Self::Whitespace => f.write_str("a name can't contain whitespace"),
        }
    }
}

impl Error for NameError {}

/// A pi session's JSONL file, by its absolute path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile(PathBuf);

impl TryFrom<PathBuf> for SessionFile {
    type Error = SessionFileError;

    fn try_from(path: PathBuf) -> Result<Self, Self::Error> {
        if !path.is_absolute() {
            return Err(SessionFileError::Relative(path));
        }
        if path
            .extension()
            .is_none_or(|extension| extension != "jsonl")
        {
            return Err(SessionFileError::NotJsonl(path));
        }

        Ok(Self(path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionFileError {
    Relative(PathBuf),
    NotJsonl(PathBuf),
}

impl Display for SessionFileError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Relative(path) => {
                write!(f, "session file {} isn't an absolute path", path.display())
            }
            Self::NotJsonl(path) => {
                write!(f, "session file {} isn't a .jsonl file", path.display())
            }
        }
    }
}

impl Error for SessionFileError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    id: ActorId,
    name: Name,
    session: SessionFile,
    place: Place,
    nvim: NvimServer,
    supervision: Supervision,
    status: Status,
}

impl Actor {
    /// A new actor is starting until its pi connects.
    pub fn new(
        id: ActorId,
        name: Name,
        session: SessionFile,
        place: Place,
        nvim: NvimServer,
        supervision: Supervision,
    ) -> Self {
        Self {
            id,
            name,
            session,
            place,
            nvim,
            supervision,
            status: Status::Starting,
        }
    }

    pub fn id(&self) -> &ActorId {
        &self.id
    }

    /// `None` for a free actor.
    pub fn parent(&self) -> Option<&ActorId> {
        match &self.supervision {
            Supervision::Free => None,
            Supervision::Supervised { parent, .. } => Some(parent),
        }
    }
}

impl Actor {
    pub fn free(&mut self) {
        self.supervision = Supervision::Free;
    }

    pub fn adopt(&mut self, parent: ActorId, caps: Caps) {
        self.supervision = Supervision::Supervised { parent, caps };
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
