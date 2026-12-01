//! An actor is one pi session together with the [`Pane`] its terminal runs in and the folder it
//! works in.
//!
//! [`Actor`] is keyed by [`ActorId`], the pi session id, which stays the same across resume, adopt
//! and free. [`Supervision`] is the actor's one edge in the tree: free, supervised by a parent
//! under [`Caps`], or a [`Golem`] of its maker. Only the child stores the edge, so an Orc's goblins
//! and golems are the actors whose parent it is. [`Place`] says whether the actor owns its folder as a [`Workspace`] or borrows one, and
//! [`Status`] tracks its process, and whether its pi is in a run. A closed actor stays, dead, until
//! it's forgotten; its workspace, removed, keeps the [`ChangeId`]s it sat on, so a resume can add
//! it back.
//!
//! ```text
//!            Orc (Free)
//!           /          \
//!   goblin (Supervised)  goblin (Supervised)
//!   Place::Owned         Place::Borrowed
//!                           |
//!                        golem (Golem)
//! ```

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::golem::Golem;

/// A pi session id. pi's ids are UUIDv7, so their order is the order the sessions were made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActorId(Uuid);

impl From<Uuid> for ActorId {
    fn from(id: Uuid) -> Self {
        Self(id)
    }
}

impl Display for ActorId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for ActorId {
    type Err = uuid::Error;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(id).map(Self)
    }
}

/// Who can command the daemon: the user, one command per connection, or an actor through its pi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    User,
    Actor(ActorId),
}

/// What the user and other actors call an actor, e.g. `goblin-75-loan-variants`. pi shows it as
/// the session name. It has no whitespace, so it reads as one word on a command line and in a
/// message tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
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

impl Name {
    /// The name with `-n` appended, for the nth actor that asked for it: `orc` → `orc-2`.
    pub fn numbered(&self, n: usize) -> Name {
        Name(format!("{}-{n}", self.0))
    }
}

impl TryFrom<String> for Name {
    type Error = NameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        name.parse()
    }
}

impl Display for Name {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Name> for String {
    fn from(name: Name) -> Self {
        name.0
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PathBuf", into = "PathBuf")]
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

impl AsRef<Path> for SessionFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<SessionFile> for PathBuf {
    fn from(file: SessionFile) -> Self {
        file.0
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Actor {
    id: ActorId,
    name: Name,
    session: SessionFile,
    place: Place,
    pane: Pane,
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
        pane: Pane,
        supervision: Supervision,
    ) -> Self {
        Self {
            id,
            name,
            session,
            place,
            pane,
            supervision,
            status: Status::Starting,
        }
    }

    pub fn id(&self) -> &ActorId {
        &self.id
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn session(&self) -> &SessionFile {
        &self.session
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn pane(&self) -> &Pane {
        &self.pane
    }

    pub fn supervision(&self) -> &Supervision {
        &self.supervision
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// `None` for a free actor; a golem's is its maker.
    pub fn parent(&self) -> Option<&ActorId> {
        self.supervision.parent()
    }

    /// `None` unless it is a golem.
    pub fn golem(&self) -> Option<&Golem> {
        match &self.supervision {
            Supervision::Golem(golem) => Some(golem),
            Supervision::Free | Supervision::Supervised { .. } => None,
        }
    }
}

impl Actor {
    /// Only the actor itself or its parent frees it.
    pub fn may_free(&self, by: &ActorId) -> Result<(), CannotFree> {
        if *by != self.id && self.parent() != Some(by) {
            return Err(CannotFree);
        }
        Ok(())
    }

    pub fn free(&mut self, by: &ActorId) -> Result<(), CannotFree> {
        self.may_free(by)?;
        self.supervision = Supervision::Free;
        Ok(())
    }

    pub fn adopt(&mut self, parent: ActorId, caps: Caps) {
        self.supervision = Supervision::Supervised { parent, caps };
    }
}

impl Actor {
    /// Its pi said hello.
    pub fn connect(&mut self) {
        self.status = Status::Idle;
    }

    /// Its pi started a run.
    pub fn run(&mut self) {
        self.status = Status::Running;
    }

    /// Its pi's run settled.
    pub fn settle(&mut self) {
        self.status = Status::Idle;
    }

    /// A tick of its golem fell due at `now`. Nothing happens to an actor that isn't a golem.
    pub fn ticked(&mut self, now: SystemTime) {
        match &mut self.supervision {
            Supervision::Golem(golem) => golem.ticked(now),
            Supervision::Free | Supervision::Supervised { .. } => {}
        }
    }

    pub fn die(&mut self, exit: Exit) {
        self.status = Status::Dead(exit);
    }

    /// Closing removed the workspace it owns, whose working copy sat on `on`.
    pub fn workspace_removed(&mut self, on: Vec<ChangeId>) {
        if let Place::Owned(workspace) = &mut self.place {
            workspace.removed = Some(on);
        }
    }

    /// Its pi was stopped, and its workspace removed if it owns one.
    pub fn close(&mut self) {
        self.status = Status::Closed;
    }

    /// The daemon restarted: a live actor waits for its pi to say hello again. A dead one stays
    /// dead.
    pub fn await_hello(&mut self) {
        match self.status {
            Status::Idle | Status::Running => self.status = Status::Starting,
            Status::Starting | Status::Dead(_) | Status::Closed => {}
        }
    }

    /// A resume launched it again, in a new pane.
    pub fn restart(&mut self, pane: Pane) {
        if let Place::Owned(workspace) = &mut self.place {
            workspace.removed = None;
        }
        self.pane = pane;
        self.status = Status::Starting;
    }

    /// Its pi said hello again, perhaps from another pane or session file.
    pub fn reattach(&mut self, session: SessionFile, pane: Pane) {
        self.session = session;
        self.pane = pane;
    }

    /// Whether its pi is connected, so lines can be pushed to it.
    pub fn is_connected(&self) -> bool {
        match self.status {
            Status::Idle | Status::Running => true,
            Status::Starting | Status::Dead(_) | Status::Closed => false,
        }
    }
}

/// Only an actor's parent, or the actor itself, may free it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CannotFree;

impl Display for CannotFree {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("only an actor's parent or the actor itself can free it")
    }
}

impl Error for CannotFree {}

/// The folder an actor works in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// A folder the actor doesn't own: its Orc's for a read-only goblin, or wherever the user
    /// started pi.
    Borrowed(PathBuf),
    /// A jj workspace made for the actor. Closing the actor removes it, and resuming it adds it
    /// back.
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub dir: PathBuf,
    /// The workspace it was added from, where its commits get integrated.
    pub source: PathBuf,
    /// While closing has it removed, the changes its working copy sat on, which resuming adds it
    /// back on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<Vec<ChangeId>>,
}

/// A jj change, by the id that stays the same as the change is rewritten, as jj writes it: letters
/// from `k` to `z`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ChangeId(String);

impl ChangeId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ChangeId {
    type Err = ChangeIdError;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        if id.is_empty() || !id.bytes().all(|letter| (b'k'..=b'z').contains(&letter)) {
            return Err(ChangeIdError(id.to_owned()));
        }
        Ok(Self(id.to_owned()))
    }
}

impl TryFrom<String> for ChangeId {
    type Error = ChangeIdError;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        id.parse()
    }
}

impl From<ChangeId> for String {
    fn from(id: ChangeId) -> Self {
        id.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIdError(String);

impl Display for ChangeIdError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} isn't a jj change id", self.0)
    }
}

impl Error for ChangeIdError {}

/// Where an actor's pi runs: the Rex block of its terminal, written `rex:<block id>`, like
/// `rex:block:01a2…`. dnd drives Rex only, so a pane anywhere else doesn't parse.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pane {
    block: String,
}

impl Pane {
    pub fn block(&self) -> &str {
        &self.block
    }
}

impl FromStr for Pane {
    type Err = PaneError;

    fn from_str(pane: &str) -> Result<Self, Self::Err> {
        match pane.strip_prefix("rex:") {
            None => Err(PaneError::NotRex),
            Some("") => Err(PaneError::NoBlock),
            Some(block) => Ok(Self {
                block: block.to_owned(),
            }),
        }
    }
}

impl TryFrom<String> for Pane {
    type Error = PaneError;

    fn try_from(pane: String) -> Result<Self, Self::Error> {
        pane.parse()
    }
}

impl From<Pane> for String {
    fn from(pane: Pane) -> Self {
        format!("rex:{}", pane.block)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneError {
    NotRex,
    NoBlock,
}

impl Display for PaneError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRex => f.write_str("isn't a Rex block, as in rex:block:…"),
            Self::NoBlock => f.write_str("needs a block id after rex:"),
        }
    }
}

impl Error for PaneError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Supervision {
    /// Answers to nobody and runs under no policy, like a pi the user started.
    Free,
    /// Reports to `parent` at every settle and works under `caps`.
    Supervised { parent: ActorId, caps: Caps },
    /// Runs its maker's prompt on a schedule, read-only, and shows its maker each settle without
    /// telling its model. Nothing frees, adopts or resumes it.
    Golem(Golem),
}

impl Supervision {
    /// `None` when free; a golem's is its maker.
    pub fn parent(&self) -> Option<&ActorId> {
        match self {
            Self::Free => None,
            Self::Supervised { parent, .. } => Some(parent),
            Self::Golem(golem) => Some(golem.maker()),
        }
    }
}

/// What a supervised actor may do beyond the base policy, which allows committing, pushing and
/// MR writes, and writing only inside jj working copies and temporary folders.
///
/// A root has every cap. A goblin works under its own caps [`within`](Caps::within) its parent's
/// effective caps, so caps only narrow down the tree; the stored caps stay as granted, and apply
/// again once the goblin's ancestors allow them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Caps {
    pub force_push: bool,
    /// May spawn goblins of its own.
    pub subagents: bool,
    pub tools: Tools,
}

impl Caps {
    /// Whether an actor with these caps may grant `granted` to a goblin: it can't grant what it
    /// lacks.
    pub fn covers(&self, granted: &Caps) -> bool {
        granted.within(self) == *granted
    }

    /// These caps, narrowed to what `limit` allows too.
    pub fn within(&self, limit: &Caps) -> Caps {
        let tools = match (&self.tools, &limit.tools) {
            (Tools::All, Tools::All) => Tools::All,
            (Tools::All, Tools::Only(tools)) | (Tools::Only(tools), Tools::All) => {
                Tools::Only(tools.clone())
            }
            (Tools::Only(own), Tools::Only(allowed)) => {
                Tools::Only(own.intersection(allowed).cloned().collect())
            }
        };

        Caps {
            force_push: self.force_push && limit.force_push,
            subagents: self.subagents && limit.subagents,
            tools,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tools {
    #[default]
    All,
    Only(BTreeSet<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Its terminal and pi are starting, and pi hasn't connected yet.
    Starting,
    /// Its pi is in a run, from when it says it started one until it settles, whatever started
    /// it: a message the daemon delivered, a prompt the user typed, or pi itself.
    Running,
    Idle,
    Dead(Exit),
    /// Dead because it was closed. Only forgetting drops it.
    Closed,
}

impl Status {
    /// Whether its pi is gone, having exited or been closed, so only a resume brings it back.
    pub fn is_dead(&self) -> bool {
        matches!(self, Self::Dead(_) | Self::Closed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
    /// The terminal's last lines.
    pub tail: Vec<String>,
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use uuid::Uuid;

    use crate::golem::{Golem, Timing};

    use super::{
        Actor, ActorId, Caps, ChangeId, Exit, Pane, PaneError, Place, SessionFile, Status,
        Supervision, Tools, Workspace,
    };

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

    #[test]
    fn an_actor_id_is_a_uuid() {
        let cases = [
            ("01a20d51-6ee6-715e-835b-c0883aedcaee", true),
            ("goblin-75-loan-variants", false),
            ("", false),
        ];

        for (input, parses) in cases {
            assert_eq!((input, input.parse::<ActorId>().is_ok()), (input, parses));
        }
    }

    fn only(tools: &[&str]) -> Tools {
        Tools::Only(tools.iter().map(|&tool| tool.to_owned()).collect())
    }

    fn caps(force_push: bool, subagents: bool, tools: Tools) -> Caps {
        Caps {
            force_push,
            subagents,
            tools,
        }
    }

    #[test]
    fn caps_within_a_limit_keep_only_what_both_allow() {
        let cases = [
            (
                "flags the limit lacks",
                caps(true, true, Tools::All),
                caps(false, true, Tools::All),
                caps(false, true, Tools::All),
            ),
            (
                "flags it lacks itself",
                caps(false, false, Tools::All),
                caps(true, true, Tools::All),
                caps(false, false, Tools::All),
            ),
            (
                "all tools within a few",
                caps(false, false, Tools::All),
                caps(false, false, only(&["read"])),
                caps(false, false, only(&["read"])),
            ),
            (
                "a few tools within all",
                caps(false, false, only(&["read"])),
                caps(false, false, Tools::All),
                caps(false, false, only(&["read"])),
            ),
            (
                "the tools both allow",
                caps(false, false, only(&["read", "bash"])),
                caps(false, false, only(&["bash", "edit"])),
                caps(false, false, only(&["bash"])),
            ),
            (
                "no tools in common",
                caps(false, false, only(&["read"])),
                caps(false, false, only(&["bash"])),
                caps(false, false, only(&[])),
            ),
        ];

        for (case, own, limit, expected) in cases {
            assert_eq!((case, own.within(&limit)), (case, expected));
        }
    }

    #[test]
    fn a_goblin_grants_only_caps_it_has() {
        let cases = [
            (
                "nothing from nothing",
                caps(false, false, Tools::All),
                caps(false, false, Tools::All),
                true,
            ),
            (
                "force-push it lacks",
                caps(false, true, Tools::All),
                caps(true, false, Tools::All),
                false,
            ),
            (
                "subagents it lacks",
                caps(true, false, Tools::All),
                caps(false, true, Tools::All),
                false,
            ),
            (
                "less than it has",
                caps(true, true, Tools::All),
                caps(false, false, only(&["read"])),
                true,
            ),
            (
                "all tools from a few",
                caps(false, false, only(&["read"])),
                caps(false, false, Tools::All),
                false,
            ),
            (
                "a subset of its tools",
                caps(false, false, only(&["read", "bash"])),
                caps(false, false, only(&["read"])),
                true,
            ),
            (
                "a tool it lacks",
                caps(false, false, only(&["read"])),
                caps(false, false, only(&["bash"])),
                false,
            ),
        ];

        for (case, own, granted, covers) in cases {
            assert_eq!((case, own.covers(&granted)), (case, covers));
        }
    }

    #[test]
    fn only_its_parent_or_itself_frees_an_actor() {
        let cases = [
            ("its parent", id(1), true),
            ("itself", id(2), true),
            ("a stranger", id(3), false),
        ];

        for (case, by, frees) in cases {
            let mut goblin = goblin_of(1);
            let freed = goblin.free(&by).is_ok();
            assert_eq!(
                (case, freed, goblin.parent().is_none()),
                (case, frees, frees)
            );
        }
    }

    #[test]
    fn a_golems_parent_is_its_maker_and_it_is_the_only_one_with_a_golem() {
        let cases = [
            ("a free actor", actor(1, Supervision::Free), None, false),
            ("a goblin", goblin_of(1), Some(id(1)), false),
            ("a golem", golem_of(1), Some(id(1)), true),
        ];

        for (case, actor, parent, is_golem) in cases {
            assert_eq!(
                (case, actor.parent().copied(), actor.golem().is_some()),
                (case, parent, is_golem)
            );
        }
    }

    #[test]
    fn a_change_id_is_letters_from_k_to_z() {
        let cases = [
            ("kpqvunts", true),
            ("zzzzzzzz", true),
            ("", false),
            ("abc123", false),
            ("kpq vunts", false),
        ];

        for (input, parses) in cases {
            assert_eq!((input, input.parse::<ChangeId>().is_ok()), (input, parses));
        }
    }

    #[test]
    fn an_exited_or_closed_actor_is_dead() {
        let exit = Exit {
            code: None,
            tail: Vec::new(),
        };
        let cases = [
            (Status::Starting, false),
            (Status::Running, false),
            (Status::Idle, false),
            (Status::Dead(exit), true),
            (Status::Closed, true),
        ];

        for (status, dead) in cases {
            assert_eq!((&status, status.is_dead()), (&status, dead));
        }
    }

    #[test]
    fn closing_an_owner_keeps_its_workspace_as_removed_on_its_changes() {
        let on = vec!["kpqvunts".parse::<ChangeId>().expect("a change id")];
        let mut owner = goblin_of(1);
        owner.place = Place::Owned(Workspace {
            dir: PathBuf::from("/code/repo-owner"),
            source: PathBuf::from("/code/repo"),
            removed: None,
        });

        owner.workspace_removed(on.clone());
        owner.close();

        let Place::Owned(workspace) = owner.place() else {
            panic!("the owner still owns its workspace");
        };
        assert_eq!(
            (workspace.removed.as_ref(), owner.status()),
            (Some(&on), &Status::Closed)
        );

        owner.restart("rex:block:9".parse().expect("a pane"));
        let Place::Owned(workspace) = owner.place() else {
            panic!("the owner still owns its workspace");
        };
        assert_eq!(
            (workspace.removed.as_ref(), owner.status()),
            (None, &Status::Starting)
        );
    }

    #[test]
    fn only_a_rex_block_is_a_pane() {
        let cases = [
            ("rex:block:01a2", Ok("block:01a2")),
            ("nvim:/run/orc.pipe", Err(PaneError::NotRex)),
            ("/run/orc.pipe", Err(PaneError::NotRex)),
            (":block:01a2", Err(PaneError::NotRex)),
            ("rex:", Err(PaneError::NoBlock)),
        ];

        for (text, expected) in cases {
            let parsed = text.parse::<Pane>();
            let observed = parsed.as_ref().map(Pane::block).map_err(|error| *error);
            assert_eq!((text, observed), (text, expected));
        }
    }
}
