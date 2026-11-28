//! Everything the daemon core does outside itself, behind one trait so the core can be tested
//! against a fake.
//!
//! [`Host`] adds and removes jj workspaces, prepares sessions, launches, stops and moves the
//! terminals that run pi, each named by a [`Pane`], pushes [`DaemonLine`]s to connected pis, and supplies the clock and message ids.
//! [`Launch`] is what a launch needs; [`HostError`] is how any of it fails.
//!
//! ```text
//!   Daemon ──▶ Host ──▶ jj workspace add / forget
//!                  ──▶ a terminal running pi --session …
//!                  ──▶ the pi's socket connection
//! ```

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::actor::{ActorId, Name, Pane, SessionFile, Workspace};
use crate::command::{Context, Model};
use crate::message::MessageId;
use crate::wire::DaemonLine;

pub trait Host {
    /// Adds a jj workspace named after the actor, beside the one at `from`.
    fn add_workspace(&mut self, from: &Path, name: &Name) -> Result<Workspace, HostError>;

    /// Forgets the workspace, keeping its edits in its commit, and deletes its folder.
    fn remove_workspace(&mut self, workspace: &Workspace) -> Result<(), HostError>;

    /// Writes the session a new actor starts from, with `cwd` as its folder, and returns its id.
    fn session(
        &mut self,
        context: &Context,
        cwd: &Path,
    ) -> Result<(ActorId, SessionFile), HostError>;

    /// Starts a terminal that runs pi on the session.
    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError>;

    fn stop(&mut self, pane: &Pane) -> Result<(), HostError>;

    /// Moves the terminal of the actor called `name` beside `near`, its new parent's pane, or on
    /// its own for an actor that became a root.
    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError>;

    /// A compact view of the session's latest turns.
    fn peek(&mut self, session: &SessionFile) -> Result<String, HostError>;

    /// Sends a line to the actor's pi, which is connected.
    fn push(&mut self, to: &ActorId, line: DaemonLine);

    fn now(&self) -> SystemTime;

    /// A fresh id for a message the daemon writes: a report, reply, down or notice.
    fn message_id(&mut self) -> MessageId;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub actor: ActorId,
    pub name: Name,
    pub session: SessionFile,
    pub cwd: PathBuf,
    /// pi's default, or the session's own model on a resume, when absent.
    pub model: Option<Model>,
    /// The parent's pane, so a terminal adapter can open the goblin beside its Orc. `None` for a
    /// root.
    pub near: Option<Pane>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError(pub String);

impl Display for HostError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for HostError {}
