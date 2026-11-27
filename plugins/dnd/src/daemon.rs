//! The daemon core: the registry of actors and the messages between them, and the rules that
//! change them.
//!
//! [`Daemon`] applies a [`Command`] from an [`Author`] and the events a connected pi reports, and
//! acts on the world only through its [`Host`]. A command it won't carry out comes back as a
//! [`Refusal`].
//!
//! ```text
//!   Command ──command──▶ ┌────────────────────┐ ──▶ Host: workspaces, nvim, pi
//!   Hello ───connected─▶ │ Daemon             │ ──▶ Host::push: Deliver, Supervision
//!   PiLine ──accepted, ─▶ │  actors: the tree  │
//!            consumed,   │  messages: Tracked │
//!            settled     └────────────────────┘
//!   exit ────exited────▶
//! ```
//!
//! A message waits as [`Delivery::Queued`](crate::message::Delivery::Queued) until its recipient's
//! pi is connected, and is pushed again on every connect until pi accepts it.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Display, Formatter};

use crate::actor::{Actor, ActorId, Author, CannotFree, Exit, Name};
use crate::command::{Command, Target};
use crate::host::{Host, HostError};
use crate::message::{MessageId, Outcome, Tracked};
use crate::wire::{Hello, Response};

pub struct Daemon<H> {
    host: H,
    actors: BTreeMap<ActorId, Actor>,
    messages: Vec<Tracked>,
}

impl<H: Host> Daemon<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            actors: BTreeMap::new(),
            messages: Vec::new(),
        }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
}

impl<H: Host> Daemon<H> {
    pub fn command(&mut self, from: &Author, command: Command) -> Result<Response, Refusal> {
        todo!()
    }
}

impl<H: Host> Daemon<H> {
    /// A pi connected. One the daemon didn't start registers as a free actor in its folder.
    pub fn connected(&mut self, hello: Hello) {
        todo!()
    }

    pub fn accepted(&mut self, actor: &ActorId, message: &MessageId) {
        todo!()
    }

    pub fn consumed(&mut self, actor: &ActorId, message: &MessageId) {
        todo!()
    }

    /// A run ended: report to the parent and answer the requests the run consumed.
    pub fn settled(&mut self, actor: &ActorId, outcome: Outcome) {
        todo!()
    }

    /// The actor's pi or nvim died.
    pub fn exited(&mut self, actor: &ActorId, exit: Exit) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoSuchActor(Target),
    NameTaken(Name),
    /// Only an actor can adopt: it becomes the parent.
    NotAnActor,
    CannotFree,
    /// Only the user or one of its ancestors can close an actor.
    NotAncestor,
    /// Adopt and send need a live actor; resume it first.
    Dead(ActorId),
    /// Resume needs a dead actor.
    Alive(ActorId),
    /// An actor can't adopt itself or one of its ancestors.
    Cycle,
    /// Only an Orc spawns or adopts: a free actor, or a goblin with the `subagents` cap.
    NoSubagents,
    /// A supervised actor can't grant caps it lacks.
    CapsExceeded,
    Host(HostError),
}

impl Display for Refusal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchActor(Target::Id(id)) => write!(f, "no actor has the id {id:?}"),
            Self::NoSuchActor(Target::Name(name)) => write!(f, "no actor is named {name:?}"),
            Self::NameTaken(name) => write!(f, "an actor is already named {name:?}"),
            Self::NotAnActor => f.write_str("only an actor can adopt"),
            Self::CannotFree => CannotFree.fmt(f),
            Self::NotAncestor => f.write_str("only the user or an actor's ancestor can close it"),
            Self::Dead(id) => write!(f, "actor {id:?} is dead; resume it first"),
            Self::Alive(id) => write!(f, "actor {id:?} is still running"),
            Self::Cycle => f.write_str("an actor can't adopt itself or its ancestors"),
            Self::NoSubagents => f.write_str("a goblin needs the subagents cap for that"),
            Self::CapsExceeded => f.write_str("a goblin can't grant caps it lacks"),
            Self::Host(error) => error.fmt(f),
        }
    }
}

impl Error for Refusal {}

impl From<CannotFree> for Refusal {
    fn from(_: CannotFree) -> Self {
        Self::CannotFree
    }
}

impl From<HostError> for Refusal {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use uuid::Uuid;

    use crate::actor::{
        Actor, ActorId, Author, Caps, Exit, Name, NvimServer, Place, SessionFile, Status,
        Supervision, Workspace,
    };
    use crate::command::{Command, Context, Folder, Spawn, Target};
    use crate::host::{Host, HostError, Launch};
    use crate::message::{Body, MessageId, Notice, Outcome, Outgoing, WhenBusy};
    use crate::wire::{DaemonLine, Hello, Response};

    use super::{Daemon, Refusal};

    /// Hands out ids 1, 2, 3, … and records what the daemon asked of the world.
    #[derive(Default)]
    struct FakeHost {
        next: u128,
        calls: Vec<Call>,
        failing_launch: bool,
        launched: HashMap<ActorId, Launch>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        AddWorkspace(Name),
        RemoveWorkspace(PathBuf),
        Launch(ActorId),
        Stop(PathBuf),
        Push(ActorId, DaemonLine),
    }

    impl FakeHost {
        fn next(&mut self) -> u128 {
            self.next += 1;
            self.next
        }

        /// What the actor's pi says when it connects.
        fn hello(&self, actor: &ActorId) -> Hello {
            let launch = &self.launched[actor];
            Hello {
                actor: *actor,
                name: launch.name.clone(),
                session: launch.session.clone(),
                cwd: launch.cwd.clone(),
                nvim: nvim(actor),
            }
        }

        fn bodies_to(&self, to: &ActorId) -> Vec<Body> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Push(id, DaemonLine::Deliver(envelope)) if id == to => {
                        Some(envelope.body().clone())
                    }
                    Call::AddWorkspace(_)
                    | Call::RemoveWorkspace(_)
                    | Call::Launch(_)
                    | Call::Stop(_)
                    | Call::Push(..) => None,
                })
                .collect()
        }

        fn supervisions_to(&self, to: &ActorId) -> Vec<Supervision> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Push(id, DaemonLine::Supervision(supervision)) if id == to => {
                        Some(supervision.clone())
                    }
                    Call::AddWorkspace(_)
                    | Call::RemoveWorkspace(_)
                    | Call::Launch(_)
                    | Call::Stop(_)
                    | Call::Push(..) => None,
                })
                .collect()
        }

        /// The calls that change the world, without pushes.
        fn effects(&self) -> Vec<Call> {
            self.calls
                .iter()
                .filter(|call| !matches!(call, Call::Push(..)))
                .cloned()
                .collect()
        }
    }

    impl Host for FakeHost {
        fn add_workspace(&mut self, from: &Path, name: &Name) -> Result<Workspace, HostError> {
            self.calls.push(Call::AddWorkspace(name.clone()));
            Ok(Workspace {
                dir: from.with_file_name(format!("repo-{}", String::from(name.clone()))),
                source: from.to_owned(),
            })
        }

        fn remove_workspace(&mut self, workspace: &Workspace) -> Result<(), HostError> {
            self.calls
                .push(Call::RemoveWorkspace(workspace.dir.clone()));
            Ok(())
        }

        fn session(&mut self, _: &Context, _: &Path) -> Result<(ActorId, SessionFile), HostError> {
            let n = self.next();
            let session = SessionFile::try_from(PathBuf::from(format!("/sessions/{n}.jsonl")))
                .expect("an absolute .jsonl path");
            Ok((ActorId::from(Uuid::from_u128(n)), session))
        }

        fn launch(&mut self, launch: &Launch) -> Result<NvimServer, HostError> {
            if self.failing_launch {
                return Err(HostError("nvim didn't start".to_owned()));
            }

            self.calls.push(Call::Launch(launch.actor));
            self.launched.insert(launch.actor, launch.clone());
            Ok(nvim(&launch.actor))
        }

        fn stop(&mut self, nvim: &NvimServer) -> Result<(), HostError> {
            self.calls.push(Call::Stop(nvim.socket.clone()));
            Ok(())
        }

        fn peek(&mut self, _: &SessionFile) -> Result<String, HostError> {
            Ok(String::new())
        }

        fn push(&mut self, to: &ActorId, line: DaemonLine) {
            self.calls.push(Call::Push(*to, line));
        }

        fn now(&self) -> SystemTime {
            SystemTime::UNIX_EPOCH
        }

        fn message_id(&mut self) -> MessageId {
            let n = self.next();
            MessageId::new(format!("daemon-{n}"))
        }
    }

    fn nvim(actor: &ActorId) -> NvimServer {
        NvimServer {
            socket: PathBuf::from(format!("/run/{actor:?}.pipe")),
        }
    }

    fn name(name: &str) -> Name {
        name.parse().expect("test names have no whitespace")
    }

    fn outgoing(id: &str, text: &str) -> Outgoing {
        Outgoing {
            id: MessageId::new(id),
            text: text.to_owned(),
            when_busy: WhenBusy::Steer,
        }
    }

    fn supervised(parent: ActorId) -> Supervision {
        Supervision::Supervised {
            parent,
            caps: Caps::default(),
        }
    }

    fn with_subagents(parent: ActorId) -> Supervision {
        Supervision::Supervised {
            parent,
            caps: Caps {
                subagents: true,
                ..Caps::default()
            },
        }
    }

    fn new_daemon() -> Daemon<FakeHost> {
        Daemon::new(FakeHost::default())
    }

    /// A pi the user started, connected. Its id is far from the ones the fake hands out.
    fn orc(daemon: &mut Daemon<FakeHost>, n: u128) -> ActorId {
        let id = ActorId::from(Uuid::from_u128(1000 + n));
        let session = SessionFile::try_from(PathBuf::from(format!("/sessions/orc-{n}.jsonl")))
            .expect("an absolute .jsonl path");
        daemon.connected(Hello {
            actor: id,
            name: name(&format!("orc-{n}")),
            session,
            cwd: PathBuf::from("/repo"),
            nvim: nvim(&id),
        });
        id
    }

    fn orc_peer(daemon: &mut Daemon<FakeHost>) -> ActorId {
        orc(daemon, 99)
    }

    fn try_spawn(
        daemon: &mut Daemon<FakeHost>,
        by: &Author,
        called: &str,
        folder: Folder,
        supervision: Supervision,
    ) -> Result<ActorId, Refusal> {
        let spawn = Spawn {
            name: name(called),
            context: Context::Fresh,
            folder,
            supervision,
            model: None,
            task: outgoing(&format!("task-{called}"), "do it"),
        };

        match daemon.command(by, Command::Spawn(spawn))? {
            Response::Spawned(id) => Ok(id),
            other => panic!("spawn answered {other:?}"),
        }
    }

    /// A connected read-only goblin of `parent` that may spawn its own, spawned by the user.
    fn goblin(daemon: &mut Daemon<FakeHost>, parent: ActorId, called: &str) -> ActorId {
        connected(daemon, called, with_subagents(parent))
    }

    fn connected(daemon: &mut Daemon<FakeHost>, called: &str, supervision: Supervision) -> ActorId {
        let id = try_spawn(
            daemon,
            &Author::User,
            called,
            Folder::Borrow(PathBuf::from("/repo")),
            supervision,
        )
        .expect("the spawn succeeds");
        let hello = daemon.host().hello(&id);
        daemon.connected(hello);
        id
    }

    fn listed(daemon: &mut Daemon<FakeHost>) -> Vec<Actor> {
        match daemon
            .command(&Author::User, Command::List)
            .expect("list always succeeds")
        {
            Response::Actors(actors) => actors,
            other => panic!("list answered {other:?}"),
        }
    }

    fn find(daemon: &mut Daemon<FakeHost>, id: &ActorId) -> Option<Actor> {
        listed(daemon).into_iter().find(|actor| actor.id() == id)
    }

    fn answered(text: &str) -> Outcome {
        let transcript = SessionFile::try_from(PathBuf::from("/sessions/t.jsonl"))
            .expect("an absolute .jsonl path");
        Outcome::Answered {
            text: text.to_owned(),
            transcript,
        }
    }

    fn exit() -> Exit {
        Exit {
            code: Some(1),
            tail: Vec::new(),
        }
    }

    #[test]
    fn a_spawned_actor_starts_under_the_supervision_it_was_given() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);

        let cases = [("goblin", supervised(orc)), ("free", Supervision::Free)];

        for (called, supervision) in cases {
            let id = try_spawn(
                &mut daemon,
                &Author::User,
                called,
                Folder::Borrow(PathBuf::from("/repo")),
                supervision.clone(),
            )
            .expect("the spawn succeeds");
            let actor = find(&mut daemon, &id).expect("the spawned actor is listed");
            assert_eq!(
                (called, actor.supervision(), actor.status()),
                (called, &supervision, &Status::Starting)
            );
        }
    }

    #[test]
    fn a_spawn_in_a_new_workspace_owns_it_and_a_borrow_does_not() {
        let mut daemon = new_daemon();

        let owned = try_spawn(
            &mut daemon,
            &Author::User,
            "owner",
            Folder::NewWorkspace {
                from: PathBuf::from("/code/repo"),
            },
            Supervision::Free,
        )
        .expect("the spawn succeeds");
        let borrowed = try_spawn(
            &mut daemon,
            &Author::User,
            "borrower",
            Folder::Borrow(PathBuf::from("/code/repo")),
            Supervision::Free,
        )
        .expect("the spawn succeeds");

        let workspace = Workspace {
            dir: PathBuf::from("/code/repo-owner"),
            source: PathBuf::from("/code/repo"),
        };
        assert_eq!(
            find(&mut daemon, &owned).expect("listed").place(),
            &Place::Owned(workspace)
        );
        assert_eq!(
            find(&mut daemon, &borrowed).expect("listed").place(),
            &Place::Borrowed(PathBuf::from("/code/repo"))
        );
    }

    #[test]
    fn a_failed_launch_removes_the_workspace_it_added() {
        let mut daemon = new_daemon();
        daemon.host_mut().failing_launch = true;

        let spawned = try_spawn(
            &mut daemon,
            &Author::User,
            "owner",
            Folder::NewWorkspace {
                from: PathBuf::from("/code/repo"),
            },
            Supervision::Free,
        );

        assert!(matches!(spawned, Err(Refusal::Host(_))), "{spawned:?}");
        assert_eq!(
            daemon.host().effects(),
            [
                Call::AddWorkspace(name("owner")),
                Call::RemoveWorkspace(PathBuf::from("/code/repo-owner"))
            ]
        );
        assert_eq!(listed(&mut daemon), []);
    }

    #[test]
    fn a_name_is_taken_until_its_actor_is_closed() {
        let mut daemon = new_daemon();
        let first = try_spawn(
            &mut daemon,
            &Author::User,
            "twin",
            Folder::Borrow(PathBuf::from("/repo")),
            Supervision::Free,
        )
        .expect("the spawn succeeds");

        let again = try_spawn(
            &mut daemon,
            &Author::User,
            "twin",
            Folder::Borrow(PathBuf::from("/repo")),
            Supervision::Free,
        );
        assert_eq!(again, Err(Refusal::NameTaken(name("twin"))));

        daemon.exited(&first, exit());
        let after_death = try_spawn(
            &mut daemon,
            &Author::User,
            "twin",
            Folder::Borrow(PathBuf::from("/repo")),
            Supervision::Free,
        );
        assert_eq!(after_death, Err(Refusal::NameTaken(name("twin"))));

        daemon
            .command(&Author::User, Command::Close(Target::Id(first)))
            .expect("the user closes anything");
        let after_close = try_spawn(
            &mut daemon,
            &Author::User,
            "twin",
            Folder::Borrow(PathBuf::from("/repo")),
            Supervision::Free,
        );
        assert!(after_close.is_ok(), "{after_close:?}");
    }

    #[test]
    fn a_goblin_spawns_only_with_subagents_and_grants_only_caps_it_has() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let plain = connected(&mut daemon, "plain", supervised(orc));
        let able = goblin(&mut daemon, orc, "able");

        let force_push = Caps {
            force_push: true,
            ..Caps::default()
        };
        let cases = [
            ("the user", Author::User, force_push.clone(), Ok(())),
            (
                "a free actor",
                Author::Actor(orc),
                force_push.clone(),
                Ok(()),
            ),
            (
                "a goblin with subagents",
                Author::Actor(able),
                Caps::default(),
                Ok(()),
            ),
            (
                "a goblin granting force-push",
                Author::Actor(able),
                force_push,
                Err(Refusal::CapsExceeded),
            ),
        ];

        for (n, (case, by, caps, expected)) in cases.into_iter().enumerate() {
            let parent = match &by {
                Author::User => orc,
                Author::Actor(id) => *id,
            };
            let spawned = try_spawn(
                &mut daemon,
                &by,
                &format!("child-{n}"),
                Folder::Borrow(PathBuf::from("/repo")),
                Supervision::Supervised { parent, caps },
            );
            assert_eq!((case, spawned.map(|_| ())), (case, expected));
        }

        let without = try_spawn(
            &mut daemon,
            &Author::Actor(plain),
            "child",
            Folder::Borrow(PathBuf::from("/repo")),
            supervised(plain),
        );
        assert_eq!(without, Err(Refusal::NoSubagents));
    }

    #[test]
    fn the_task_reaches_a_goblin_after_its_supervision_once_it_connects() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let id = try_spawn(
            &mut daemon,
            &Author::Actor(orc),
            "goblin",
            Folder::Borrow(PathBuf::from("/repo")),
            supervised(orc),
        )
        .expect("the spawn succeeds");

        assert_eq!(daemon.host().bodies_to(&id), []);

        let hello = daemon.host().hello(&id);
        daemon.connected(hello);

        let task = Body::Input {
            text: "do it".to_owned(),
            when_busy: WhenBusy::Steer,
        };
        let pushed: Vec<_> = daemon
            .host()
            .calls
            .iter()
            .filter(|call| matches!(call, Call::Push(to, _) if *to == id))
            .collect();
        assert!(
            matches!(
                pushed.as_slice(),
                [
                    Call::Push(_, DaemonLine::Supervision(_)),
                    Call::Push(_, DaemonLine::Deliver(_))
                ]
            ),
            "{pushed:?}"
        );
        assert_eq!(daemon.host().bodies_to(&id), [task]);
        assert_eq!(daemon.host().supervisions_to(&id), [supervised(orc)]);
    }

    #[test]
    fn resending_a_message_id_delivers_it_once() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, orc, "goblin");

        for _ in 0..2 {
            let send = Command::Send {
                to: Target::Id(goblin),
                message: outgoing("m1", "skip the tests"),
            };
            daemon
                .command(&Author::Actor(orc), send)
                .expect("the send succeeds");
        }

        let steer = Body::Input {
            text: "skip the tests".to_owned(),
            when_busy: WhenBusy::Steer,
        };
        let task = Body::Input {
            text: "do it".to_owned(),
            when_busy: WhenBusy::Steer,
        };
        assert_eq!(daemon.host().bodies_to(&goblin), [task, steer]);
    }

    #[test]
    fn a_settle_reports_to_the_current_parent_only() {
        let mut daemon = new_daemon();
        let first = orc(&mut daemon, 1);
        let second = orc(&mut daemon, 2);
        let goblin = goblin(&mut daemon, first, "goblin");

        daemon.settled(&goblin, answered("one"));
        daemon
            .command(
                &Author::Actor(second),
                Command::Adopt {
                    actor: Target::Id(goblin),
                    caps: Caps::default(),
                },
            )
            .expect("the adopt succeeds");
        daemon.settled(&goblin, answered("two"));
        daemon
            .command(&Author::Actor(second), Command::Free(Target::Id(goblin)))
            .expect("the parent frees");
        daemon.settled(&goblin, answered("three"));

        assert_eq!(
            daemon.host().bodies_to(&first),
            [Body::Report(answered("one"))]
        );
        assert_eq!(
            daemon.host().bodies_to(&second),
            [Body::Report(answered("two"))]
        );
    }

    #[test]
    fn a_consumed_request_is_replied_at_the_next_settle() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let peer = orc_peer(&mut daemon);
        let goblin = goblin(&mut daemon, orc, "goblin");

        for id in ["consumed", "unread"] {
            daemon
                .command(
                    &Author::Actor(peer),
                    Command::Send {
                        to: Target::Id(goblin),
                        message: outgoing(id, "what's the plan?"),
                    },
                )
                .expect("the send succeeds");
        }
        daemon.accepted(&goblin, &MessageId::new("consumed"));
        daemon.consumed(&goblin, &MessageId::new("consumed"));
        daemon.accepted(&goblin, &MessageId::new("unread"));
        daemon.settled(&goblin, answered("the plan"));

        assert_eq!(
            daemon.host().bodies_to(&peer),
            [Body::Reply {
                re: MessageId::new("consumed"),
                outcome: answered("the plan")
            }]
        );
    }

    #[test]
    fn a_dead_goblin_sends_down_to_its_parent() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, orc, "goblin");

        daemon.exited(&goblin, exit());

        assert_eq!(
            daemon.host().bodies_to(&orc),
            [Body::Down {
                actor: goblin,
                exit: exit()
            }]
        );
        assert_eq!(
            find(&mut daemon, &goblin)
                .expect("a dead actor stays listed")
                .status(),
            &Status::Dead(exit())
        );
    }

    #[test]
    fn messages_to_a_dead_actor_wait_until_it_is_resumed() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, orc, "goblin");

        daemon.exited(&orc, exit());
        daemon.settled(&goblin, answered("done"));
        assert_eq!(daemon.host().bodies_to(&orc), []);

        daemon
            .command(&Author::User, Command::Resume(Target::Id(orc)))
            .expect("a dead actor resumes");
        let hello = Hello {
            actor: orc,
            name: name("orc-1"),
            session: find(&mut daemon, &orc).expect("listed").session().clone(),
            cwd: PathBuf::from("/repo"),
            nvim: nvim(&orc),
        };
        daemon.connected(hello);

        assert_eq!(
            daemon.host().bodies_to(&orc),
            [Body::Report(answered("done"))]
        );
    }

    #[test]
    fn resume_relaunches_only_a_dead_actor_and_keeps_its_parent() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, orc, "goblin");

        let alive = daemon.command(&Author::User, Command::Resume(Target::Id(goblin)));
        assert_eq!(alive, Err(Refusal::Alive(goblin)));

        daemon.exited(&goblin, exit());
        daemon
            .command(&Author::User, Command::Resume(Target::Id(goblin)))
            .expect("a dead actor resumes");

        let actor = find(&mut daemon, &goblin).expect("listed");
        assert_eq!(
            (actor.parent(), actor.status()),
            (Some(&orc), &Status::Starting)
        );
        assert_eq!(
            daemon
                .host()
                .effects()
                .iter()
                .filter(|call| **call == Call::Launch(goblin))
                .count(),
            2
        );
    }

    #[test]
    fn only_an_orc_adopts_and_only_a_live_actor_outside_its_own_ancestry() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let middle = goblin(&mut daemon, orc, "middle");
        let leaf = goblin(&mut daemon, middle, "leaf");
        let plain = connected(&mut daemon, "plain", supervised(orc));
        let dead = goblin(&mut daemon, orc, "dead");
        daemon.exited(&dead, exit());
        let stray = orc_peer(&mut daemon);
        let force_push = Caps {
            force_push: true,
            ..Caps::default()
        };

        let cases = [
            (
                "itself",
                Author::Actor(leaf),
                leaf,
                Caps::default(),
                Err(Refusal::Cycle),
            ),
            (
                "its parent",
                Author::Actor(leaf),
                middle,
                Caps::default(),
                Err(Refusal::Cycle),
            ),
            (
                "its grandparent",
                Author::Actor(leaf),
                orc,
                Caps::default(),
                Err(Refusal::Cycle),
            ),
            (
                "a dead actor",
                Author::Actor(orc),
                dead,
                Caps::default(),
                Err(Refusal::Dead(dead)),
            ),
            (
                "as the user",
                Author::User,
                stray,
                Caps::default(),
                Err(Refusal::NotAnActor),
            ),
            (
                "a free actor, as a goblin without subagents",
                Author::Actor(plain),
                stray,
                Caps::default(),
                Err(Refusal::NoSubagents),
            ),
            (
                "another's goblin, as a goblin without subagents",
                Author::Actor(plain),
                leaf,
                Caps::default(),
                Err(Refusal::NoSubagents),
            ),
            (
                "granting caps it lacks",
                Author::Actor(middle),
                stray,
                force_push.clone(),
                Err(Refusal::CapsExceeded),
            ),
            (
                "a free actor, as a goblin with subagents",
                Author::Actor(middle),
                stray,
                Caps::default(),
                Ok(Response::Done),
            ),
            (
                "another's goblin, as a free actor",
                Author::Actor(orc),
                leaf,
                force_push,
                Ok(Response::Done),
            ),
        ];

        for (case, by, actor, caps, expected) in cases {
            let adopted = daemon.command(
                &by,
                Command::Adopt {
                    actor: Target::Id(actor),
                    caps,
                },
            );
            assert_eq!((case, adopted), (case, expected));
        }
    }

    #[test]
    fn adopt_and_free_tell_the_actor() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let stray = orc_peer(&mut daemon);

        daemon
            .command(
                &Author::Actor(orc),
                Command::Adopt {
                    actor: Target::Id(stray),
                    caps: Caps::default(),
                },
            )
            .expect("the adopt succeeds");
        daemon
            .command(&Author::Actor(stray), Command::Free(Target::Id(stray)))
            .expect("an actor frees itself");

        assert_eq!(
            daemon.host().supervisions_to(&stray),
            [Supervision::Free, supervised(orc), Supervision::Free]
        );
        assert_eq!(
            daemon.host().bodies_to(&stray),
            [
                Body::Notice(Notice::Adopted { by: orc }),
                Body::Notice(Notice::Freed)
            ]
        );
    }

    #[test]
    fn only_the_user_or_an_ancestor_closes_an_actor() {
        let cases = [
            ("the user", None, Ok(Response::Done)),
            ("its grandparent", Some(0), Ok(Response::Done)),
            ("its parent", Some(1), Ok(Response::Done)),
            ("itself", Some(2), Err(Refusal::NotAncestor)),
            ("a stranger", Some(3), Err(Refusal::NotAncestor)),
        ];

        for (case, by, expected) in cases {
            let mut daemon = new_daemon();
            let orc = orc(&mut daemon, 1);
            let middle = goblin(&mut daemon, orc, "middle");
            let leaf = goblin(&mut daemon, middle, "leaf");
            let stranger = orc_peer(&mut daemon);

            let by = by.map_or(Author::User, |n| {
                Author::Actor([orc, middle, leaf, stranger][n])
            });
            let closed = daemon.command(&by, Command::Close(Target::Id(leaf)));
            assert_eq!((case, closed), (case, expected));
        }
    }

    #[test]
    fn close_stops_goblins_bottom_up_and_removes_only_owned_workspaces() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let owner = try_spawn(
            &mut daemon,
            &Author::User,
            "owner",
            Folder::NewWorkspace {
                from: PathBuf::from("/code/repo"),
            },
            with_subagents(orc),
        )
        .expect("the spawn succeeds");
        let hello = daemon.host().hello(&owner);
        daemon.connected(hello);
        let reader = goblin(&mut daemon, owner, "reader");
        let before = daemon.host().effects().len();

        daemon
            .command(&Author::User, Command::Close(Target::Id(orc)))
            .expect("the user closes anything");

        let expected = [
            Call::Stop(nvim(&reader).socket),
            Call::Stop(nvim(&owner).socket),
            Call::RemoveWorkspace(PathBuf::from("/code/repo-owner")),
            Call::Stop(nvim(&orc).socket),
        ];
        assert_eq!(daemon.host().effects()[before..], expected);
        assert_eq!(listed(&mut daemon), []);
    }

    #[test]
    fn a_pi_the_daemon_did_not_start_registers_as_free_in_its_folder() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);

        let actor = find(&mut daemon, &orc).expect("a connected pi is listed");

        assert_eq!(
            (actor.supervision(), actor.place(), actor.status()),
            (
                &Supervision::Free,
                &Place::Borrowed(PathBuf::from("/repo")),
                &Status::Idle
            )
        );
        assert_eq!(daemon.host().supervisions_to(&orc), [Supervision::Free]);
    }
}
