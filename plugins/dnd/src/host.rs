//! Everything the daemon core does outside itself, behind one trait so the core can be tested
//! against a fake.
//!
//! [`Host`] adds, removes and adds back jj workspaces, prepares sessions, launches, stops and moves the
//! terminals that run pi, each named by a [`Pane`], finds and ends the processes actors' pis
//! started, pushes [`DaemonLine`]s to connected pis, and supplies the clock and message ids.
//! [`Launch`] is what a launch needs; [`HostError`] is how any of it fails.
//!
//! [`local::LocalHost`] is the host the binary runs with. It launches through a
//! [`Terminals`](crate::terminal::Terminals) adapter, keeps jj workspaces with
//! [`workspace::Workspaces`], session files with [`session::Sessions`] and actors' processes with
//! [`process::Processes`], and leaves pushed lines
//! in an outbox for the socket loop to write.

pub mod local;
pub mod process;
pub mod session;
pub mod workspace;

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::actor::{ActorId, ChangeId, Name, Pane, SessionFile, Workspace};
use crate::command::{Context, Model};
use crate::message::MessageId;
use crate::wire::DaemonLine;

use self::process::{Pid, Snapshot};

pub trait Host {
    /// Adds a jj workspace named after the actor, beside the one at `from`, on `from`'s working-copy
    /// commit, so the actor starts from its parent's uncommitted edits too.
    fn add_workspace(&mut self, from: &Path, name: &Name) -> Result<Workspace, HostError>;

    /// Forgets the workspace, keeping its edits in its commit, and deletes its folder. Returns the
    /// changes its working copy sat on, which [`restore_workspace`](Host::restore_workspace) adds it
    /// back on.
    fn remove_workspace(&mut self, workspace: &Workspace) -> Result<Vec<ChangeId>, HostError>;

    /// Adds back, in its folder and under the actor's name, a workspace that was removed while its
    /// working copy sat on `on`.
    fn restore_workspace(
        &mut self,
        workspace: &Workspace,
        name: &Name,
        on: &[ChangeId],
    ) -> Result<(), HostError>;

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

    /// The processes running now, to find each actor's in with [`Snapshot::of`]. A failure only
    /// goes to the log, and leaves the snapshot empty.
    fn processes(&mut self) -> Snapshot;

    /// Ends the processes the actor's pi started, `pi` being its pi's process if it said. It's
    /// best effort, so a failure only goes to the log.
    fn kill(&mut self, actor: &ActorId, pi: Option<Pid>);

    /// A compact view of the session's latest turns.
    fn peek(&mut self, session: &SessionFile) -> Result<String, HostError>;

    /// Sends a line to the actor's pi, which is connected. It goes out when the socket loop
    /// [takes](Host::take_outbox) it.
    fn push(&mut self, to: &ActorId, line: DaemonLine);

    /// The lines pushed since the last call, in the order they were pushed.
    fn take_outbox(&mut self) -> Vec<(ActorId, DaemonLine)>;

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

impl HostError {
    fn io(path: &Path, error: io::Error) -> Self {
        Self(format!("{}: {error}", path.display()))
    }
}

/// Runs the command and returns what it printed, or how it failed.
pub(crate) fn output(command: &mut Command) -> Result<Vec<u8>, Failure> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .map_err(|error| Failure::Spawn(program.clone(), error))?;

    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(Failure::Said(program, said.trim().to_owned()));
    }
    Ok(output.stdout)
}

/// Sends the signal to the targets `kill` takes: pids, or negated pids for process groups.
pub(crate) fn send(signal: &str, targets: impl IntoIterator<Item = String>) -> Result<(), Failure> {
    output(
        Command::new("kill")
            .arg(format!("-{signal}"))
            .arg("--")
            .args(targets),
    )
    .map(|_| ())
}

/// Calls `left` every `poll` until it finds nothing and returns `None`, or, once `grace` has
/// passed, returns what it found last.
pub(crate) fn wait_out<T>(
    grace: Duration,
    poll: Duration,
    mut left: impl FnMut() -> Result<Option<T>, HostError>,
) -> Result<Option<T>, HostError> {
    let deadline = Instant::now() + grace;
    loop {
        let Some(found) = left()? else {
            return Ok(None);
        };
        if Instant::now() >= deadline {
            return Ok(Some(found));
        }
        thread::sleep(poll);
    }
}

/// How running a program fails, with the program's name.
pub(crate) enum Failure {
    /// It didn't start.
    Spawn(String, io::Error),
    /// It refused, saying why.
    Said(String, String),
}

impl From<Failure> for HostError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Spawn(program, error) => Self(format!("{program} didn't run: {error}")),
            Failure::Said(program, said) => Self(format!("{program} failed: {said}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};

    use uuid::Uuid;

    /// A fresh folder under the system's temporary folder, removed when dropped.
    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        pub(super) fn new() -> Self {
            let dir = env::temp_dir().join(format!("dnd-{}", Uuid::now_v7()));
            fs::create_dir_all(&dir).expect("the temporary folder is writable");
            Self(fs::canonicalize(dir).expect("the folder was just made"))
        }

        pub(super) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // A panic here, while a failed test unwinds, would abort the whole run.
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
