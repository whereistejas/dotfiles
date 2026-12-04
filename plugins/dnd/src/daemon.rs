//! The daemon core: the registry of actors and the messages between them, and the rules that
//! change them.
//!
//! [`Daemon`] applies a [`UserCommand`] or an [`ActorCommand`] and the events a connected pi
//! reports, and acts on the world only through its [`Host`]. A command it won't carry out comes
//! back as a [`Refusal`].
//!
//! ```text
//!   Command ──from_*───▶ ┌────────────────────┐ ──▶ Host: workspaces, panes, pi
//!   Hello ───connected─▶ │ Daemon             │ ──▶ Host::push: Deliver, Supervision
//!   PiLine ──started, ─▶ │  actors: the tree  │
//!            accepted,   │  messages: Tracked │
//!            consumed,   └────────────────────┘
//!            settled
//!   exit ────exited────▶
//! ```
//!
//! A golem is an actor the daemon also ticks: [`Daemon::wake`] sends the prompt of each golem whose
//! tick has fallen due, and closes each whose deadline has come, as [`Daemon::next_wake`] says is
//! due. A golem's maker closing or dying closes it too.
//!
//! A message waits as [`Delivery::Queued`](crate::message::Delivery::Queued) until its recipient's
//! pi is connected, and is pushed again on every connect until pi accepts it.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::time::SystemTime;

use crate::actor::{
    Actor, ActorId, Author, Caps, Exit, Name, Pane, Place, Status, Supervision, Workspace,
};
use crate::command::{ActorCommand, Context, Filter, Folder, Model, Spawn, Target, UserCommand};
use crate::golem::{Golem, Timing};
use crate::host::process::Pid;
use crate::host::{Host, HostError, Launch};
use crate::message::{
    Body, Delivery, Envelope, MessageId, Notice, Outcome, Outgoing, Sender, Tracked, WhenBusy,
};
use crate::wire::{DaemonLine, Hello, Listed, Response};

pub struct Daemon<H> {
    host: H,
    state: State,
    /// The process of each connected pi that said it, to find what runs under it. The store
    /// doesn't keep it: a pi says it again on every hello.
    pis: BTreeMap<ActorId, Pid>,
}

/// The actors and the messages the daemon tracks: everything a [`Store`](crate::store::Store)
/// keeps across restarts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    actors: BTreeMap<ActorId, Actor>,
    messages: Vec<Tracked>,
}

impl State {
    pub fn new(actors: impl IntoIterator<Item = Actor>, messages: Vec<Tracked>) -> Self {
        let actors = actors
            .into_iter()
            .map(|actor| (*actor.id(), actor))
            .collect();
        Self { actors, messages }
    }

    /// In the order they were made.
    pub fn actors(&self) -> impl Iterator<Item = &Actor> {
        self.actors.values()
    }

    /// In the order they were sent.
    pub fn messages(&self) -> &[Tracked] {
        &self.messages
    }

    /// The messages for the actor its pi hasn't taken yet, in the order they were sent.
    fn queued_for<'a>(&'a self, to: &'a ActorId) -> impl Iterator<Item = &'a Tracked> {
        self.messages.iter().filter(move |tracked| {
            tracked.envelope.to() == to && tracked.delivery == Delivery::Queued
        })
    }

    /// The requests the actor's pi consumed that nobody has replied to.
    fn unanswered_by<'a>(&'a self, actor: &'a ActorId) -> impl Iterator<Item = &'a Envelope> {
        self.messages
            .iter()
            .filter(move |tracked| {
                tracked.envelope.to() == actor && tracked.delivery == Delivery::Consumed
            })
            .map(|tracked| &tracked.envelope)
            .filter(|envelope| matches!(envelope.body(), Body::Request { .. }))
            .filter(|request| !self.is_answered(request.id()))
    }

    fn is_answered(&self, request: &MessageId) -> bool {
        self.messages.iter().any(
            |tracked| matches!(tracked.envelope.body(), Body::Reply { re, .. } if re == request),
        )
    }

    /// Whether an input from `from` to the actor is still waiting for its pi to consume it.
    fn has_unconsumed_input(&self, to: &ActorId, from: Sender) -> bool {
        self.messages.iter().any(|tracked| {
            tracked.envelope.to() == to
                && *tracked.envelope.from() == from
                && matches!(tracked.envelope.body(), Body::Input { .. })
                && tracked.delivery != Delivery::Consumed
        })
    }

    fn is_tracked(&self, message: &MessageId) -> bool {
        self.messages
            .iter()
            .any(|tracked| tracked.envelope.id() == message)
    }

    /// The message to the actor with that id.
    fn sent_to_mut(&mut self, to: &ActorId, message: &MessageId) -> Option<&mut Tracked> {
        self.messages
            .iter_mut()
            .find(|tracked| tracked.envelope.to() == to && tracked.envelope.id() == message)
    }

    fn drop_messages_to(&mut self, to: &ActorId) {
        self.messages.retain(|tracked| tracked.envelope.to() != to);
    }
}

impl<H: Host> Daemon<H> {
    pub fn new(host: H) -> Self {
        Self::restart(host, State::default())
    }

    /// A daemon that picks up a state saved before it stopped. Every live actor waits for its pi
    /// to say hello again; a message its pi hadn't taken goes out again on that hello.
    pub fn restart(host: H, mut state: State) -> Self {
        state.actors.values_mut().for_each(Actor::await_hello);
        Self {
            host,
            state,
            pis: BTreeMap::new(),
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
}

impl<H: Host> Daemon<H> {
    pub fn from_user(&mut self, command: UserCommand) -> Result<Response, Refusal> {
        match command {
            UserCommand::Start(spawn) => self.spawn(spawn, Supervision::Free, Author::User),
            UserCommand::Resume(target) => self.resume(&target),
            UserCommand::Send { to, message } => self.send(&to, message, Author::User),
            UserCommand::Peek(target) => self.peek(&target),
            UserCommand::List(filter) => self.list(&filter),
            UserCommand::Close(target) => {
                let id = self.resolve(&target)?;
                self.close(&id)
            }
            UserCommand::Forget(target) => self.forget(&target),
        }
    }

    pub fn from_actor(&mut self, by: &ActorId, command: ActorCommand) -> Result<Response, Refusal> {
        if !self.state.actors.contains_key(by) {
            return Err(Refusal::NoSuchActor(Target::Id(*by)));
        }

        self.may_command(by, &command)?;

        match command {
            ActorCommand::Golem {
                name,
                task,
                model,
                timing,
            } => self.golem(by, name, task, model, timing),
            ActorCommand::Spawn { spawn, caps } => {
                self.may_grant(by, &caps)?;
                self.spawn(
                    spawn,
                    Supervision::Supervised { parent: *by, caps },
                    Author::Actor(*by),
                )
            }
            ActorCommand::Adopt { actor, caps } => self.adopt(by, &actor, caps),
            ActorCommand::Free(target) => self.free(by, &target),
            ActorCommand::Resume(target) => self.resume(&target),
            ActorCommand::Send { to, message } => self.send(&to, message, Author::Actor(*by)),
            ActorCommand::Peek(target) => self.peek(&target),
            ActorCommand::List(filter) => self.list(&filter),
            ActorCommand::Close(target) => {
                let id = self.resolve(&target)?;
                self.may_close(by, &id)?;
                self.close(&id)
            }
        }
    }
}

impl<H: Host> Daemon<H> {
    /// The actors every filter admits, `under` resolved to its subtree.
    fn list(&mut self, filter: &Filter) -> Result<Response, Refusal> {
        let subtree = match &filter.under {
            Some(target) => {
                let id = self.resolve(target)?;
                Some(self.subtree(&id))
            }
            None => None,
        };

        let running = self.host.processes();
        Ok(Response::Actors(
            self.state
                .actors
                .values()
                .filter(|actor| filter.admits(actor))
                .filter(|actor| subtree.as_ref().is_none_or(|ids| ids.contains(actor.id())))
                .map(|actor| Listed {
                    actor: actor.clone(),
                    processes: running
                        .of(actor.id(), self.pis.get(actor.id()).copied())
                        .len(),
                })
                .collect(),
        ))
    }

    fn spawn(
        &mut self,
        spawn: Spawn,
        supervision: Supervision,
        from: Author,
    ) -> Result<Response, Refusal> {
        let Spawn {
            name,
            context,
            folder,
            model,
            task,
        } = spawn;
        if self
            .state
            .actors
            .values()
            .any(|actor| *actor.name() == name)
        {
            return Err(Refusal::NameTaken(name));
        }

        let place = match folder {
            Folder::Borrow(dir) => Place::Borrowed(dir),
            Folder::NewWorkspace { from } => Place::Owned(self.host.add_workspace(&from, &name)?),
        };

        let near = self.near(&supervision);
        let launched = self
            .host
            .session(&context, place.cwd())
            .and_then(|(id, session)| {
                let launch = Launch {
                    actor: id,
                    name: name.clone(),
                    session,
                    cwd: place.cwd().to_owned(),
                    model,
                    near: near.clone(),
                };
                let pane = self.host.launch(&launch)?;
                Ok((launch, pane))
            });
        let (launch, pane) = match launched {
            Ok(launched) => launched,
            Err(error) => return Err(self.undo_place(&place, error).into()),
        };

        let actor = Actor::new(launch.actor, name, launch.session, place, pane, supervision);
        let task = Envelope::address(task, from, &actor, self.host.now());
        self.state.actors.insert(launch.actor, actor);
        self.deliver(task);

        Ok(Response::Spawned(launch.actor))
    }

    /// Removes a workspace a failed spawn added, keeping the error that failed it.
    fn undo_place(&mut self, place: &Place, error: HostError) -> HostError {
        match place {
            Place::Borrowed(_) => error,
            Place::Owned(workspace) => undo_workspace(&mut self.host, workspace, error),
        }
    }

    /// Makes a golem under `maker`: fresh, in its folder, on `model`, with its prompt as the first
    /// tick.
    fn golem(
        &mut self,
        maker: &ActorId,
        name: Name,
        task: String,
        model: Model,
        timing: Timing,
    ) -> Result<Response, Refusal> {
        let now = self.host.now();
        let cwd = self.state.actors[maker].place().cwd().to_owned();
        let golem = Golem::new(*maker, model.clone(), task.clone(), timing, now);
        let spawn = Spawn {
            name,
            context: Context::Fresh,
            folder: Folder::Borrow(cwd),
            model: Some(model),
            task: Outgoing {
                id: self.host.message_id(),
                text: task,
                when_busy: WhenBusy::Steer,
            },
        };

        self.spawn(spawn, Supervision::Golem(golem), Author::Actor(*maker))
    }

    fn resume(&mut self, target: &Target) -> Result<Response, Refusal> {
        let id = self.resolve(target)?;
        self.not_golem(&id)?;
        let actor = &self.state.actors[&id];
        if !actor.status().is_dead() {
            return Err(Refusal::Alive(id));
        }

        let launch = Launch {
            actor: id,
            name: actor.name().clone(),
            session: actor.session().clone(),
            cwd: actor.place().cwd().to_owned(),
            model: None,
            near: self.near(actor.supervision()),
        };
        let restored = match actor.place() {
            Place::Owned(
                workspace @ Workspace {
                    removed: Some(on), ..
                },
            ) => {
                self.host.restore_workspace(workspace, actor.name(), on)?;
                Some(workspace)
            }
            Place::Owned(_) | Place::Borrowed(_) => None,
        };
        let pane = match (self.host.launch(&launch), restored) {
            (Ok(pane), _) => pane,
            (Err(error), None) => return Err(error.into()),
            (Err(error), Some(workspace)) => {
                return Err(undo_workspace(&mut self.host, workspace, error).into());
            }
        };
        self.actor_mut(&id).restart(pane);

        Ok(Response::Done)
    }

    fn send(&mut self, to: &Target, message: Outgoing, from: Author) -> Result<Response, Refusal> {
        let id = self.resolve(to)?;
        let actor = &self.state.actors[&id];
        if actor.status().is_dead() {
            return Err(Refusal::Dead(id));
        }

        let envelope = Envelope::address(message, from, actor, self.host.now());
        self.deliver(envelope);

        Ok(Response::Done)
    }

    fn peek(&mut self, target: &Target) -> Result<Response, Refusal> {
        let id = self.resolve(target)?;
        let progress = self.host.peek(self.state.actors[&id].session())?;
        Ok(Response::Progress(progress))
    }

    fn adopt(&mut self, by: &ActorId, target: &Target, caps: Caps) -> Result<Response, Refusal> {
        let id = self.resolve(target)?;
        self.not_golem(&id)?;
        if self.state.actors[&id].status().is_dead() {
            return Err(Refusal::Dead(id));
        }
        if id == *by || self.ancestors(by).contains(&id) {
            return Err(Refusal::Cycle);
        }
        self.may_grant(by, &caps)?;
        rehome(
            &mut self.host,
            &self.state.actors,
            &id,
            Some(self.state.actors[by].pane()),
        )?;

        let before = self.told_in_subtree(&id);
        self.actor_mut(&id).adopt(*by, caps);
        self.retell(before);
        self.notify(&id, Notice::Adopted { by: *by });

        Ok(Response::Done)
    }

    fn free(&mut self, by: &ActorId, target: &Target) -> Result<Response, Refusal> {
        let id = self.resolve(target)?;
        self.not_golem(&id)?;
        if !self.state.actors[&id].may_free(by) {
            return Err(Refusal::CannotFree);
        }
        rehome(&mut self.host, &self.state.actors, &id, None)?;

        let before = self.told_in_subtree(&id);
        self.actor_mut(&id).free();
        self.retell(before);
        self.notify(&id, Notice::Freed);

        Ok(Response::Done)
    }

    /// Closes the actor's goblins deepest first, then the actor, skipping any already closed. Each
    /// one's processes end before its pi does, while they still run under it. They stay registered,
    /// closed, with the changes their removed workspaces sat on, so a resume can bring them back.
    ///
    /// It goes through the whole subtree whatever the host says, and refuses at the end with each
    /// actor it couldn't close cleanly: one whose pane didn't stop stays live, for a retry.
    fn close(&mut self, id: &ActorId) -> Result<Response, Refusal> {
        let failures: Vec<(ActorId, HostError)> = self
            .subtree(id)
            .into_iter()
            .filter_map(|id| self.close_one(&id).err().map(|error| (id, error)))
            .collect();

        if failures.is_empty() {
            Ok(Response::Done)
        } else {
            Err(Refusal::NotClosed(failures))
        }
    }

    /// Stops the actor's pane, removes the workspace it owns and closes it. When the workspace
    /// can't be removed the actor still closes, with the workspace not marked removed: the folder
    /// is still there for a resume.
    fn close_one(&mut self, id: &ActorId) -> Result<(), HostError> {
        let actor = &self.state.actors[id];
        if *actor.status() == Status::Closed {
            return Ok(());
        }
        self.host.kill(id, self.pis.get(id).copied());
        self.host.stop(actor.pane())?;

        let removal = match actor.place() {
            Place::Owned(workspace) => self.host.remove_workspace(workspace).map(Some),
            Place::Borrowed(_) => Ok(None),
        };
        let kept = match removal {
            Ok(Some(on)) => {
                self.actor_mut(id).workspace_removed(on);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        self.actor_mut(id).close();
        self.pis.remove(id);
        self.state.drop_messages_to(id);

        kept
    }

    /// Drops a dead actor and its goblins, and leaves the world alone: their panes, session files
    /// and folders stay as they are. A live one among them refuses it.
    fn forget(&mut self, target: &Target) -> Result<Response, Refusal> {
        let id = self.resolve(target)?;
        let forgotten = self.subtree(&id);
        let live = forgotten
            .iter()
            .rev()
            .find(|id| !self.state.actors[id].status().is_dead());
        if let Some(live) = live {
            return Err(Refusal::Alive(*live));
        }

        forgotten.iter().for_each(|id| self.unregister(id));
        Ok(Response::Done)
    }

    /// Drops the actor and the messages waiting for it.
    fn unregister(&mut self, id: &ActorId) {
        self.state.actors.remove(id);
        self.pis.remove(id);
        self.state.drop_messages_to(id);
    }
}

impl<H: Host> Daemon<H> {
    /// A pi connected. One the daemon didn't start registers as a free actor in its folder.
    pub fn connected(&mut self, hello: Hello) {
        let Hello {
            actor: id,
            name,
            session,
            cwd,
            pane,
            pid,
        } = hello;

        if let Some(known) = self.state.actors.get_mut(&id) {
            known.reattach(session, pane);
        } else {
            let free = self.free_name(name);
            if let Some(renamed) = &free.renamed {
                self.host.push(&id, DaemonLine::Renamed(renamed.clone()));
            }
            let actor = Actor::new(
                id,
                free.name,
                session,
                Place::Borrowed(cwd),
                pane,
                Supervision::Free,
            );
            self.state.actors.insert(id, actor);
        }
        self.actor_mut(&id).connect();
        match pid {
            Some(pid) => self.pis.insert(id, pid),
            None => self.pis.remove(&id),
        };

        let supervision = self.told(&id);
        self.host.push(&id, DaemonLine::Supervision(supervision));

        for tracked in self.state.queued_for(&id) {
            self.host
                .push(&id, DaemonLine::Deliver(tracked.envelope.clone()));
        }
    }

    pub fn accepted(&mut self, actor: &ActorId, message: &MessageId) {
        self.mark(actor, message, Delivery::Delivered);
    }

    pub fn consumed(&mut self, actor: &ActorId, message: &MessageId) {
        self.mark(actor, message, Delivery::Consumed);
    }

    /// Its pi started a run, whatever started it. It runs until it settles.
    pub fn started(&mut self, actor: &ActorId) {
        if let Some(actor) = self.state.actors.get_mut(actor) {
            actor.run();
        }
    }

    /// A run ended: report to the parent and answer the requests the run consumed.
    pub fn settled(&mut self, actor: &ActorId, outcome: Outcome) {
        let Some(settled) = self.state.actors.get_mut(actor) else {
            return;
        };
        settled.settle();

        let replies: Vec<Envelope> = self
            .state
            .unanswered_by(actor)
            .filter_map(|request| {
                let id = self.host.message_id();
                request.reply_to(id, outcome.clone(), self.host.now())
            })
            .collect();
        for reply in replies {
            self.deliver(reply);
        }

        let id = self.host.message_id();
        if let Some(report) =
            Envelope::report(id, &self.state.actors[actor], outcome, self.host.now())
        {
            self.deliver(report);
        }
    }

    /// Time passed: sends the prompt of each golem whose tick has fallen due, unless it still runs
    /// the last or hasn't consumed it, and closes each golem whose deadline has come.
    pub fn wake(&mut self) {
        let now = self.host.now();

        for id in self.live_golems() {
            let golem = self.state.actors[&id]
                .golem()
                .expect("live_golems lists golems");
            if golem.is_over(now) {
                self.end_golem(&id);
            } else if golem.is_due(now) {
                self.tick(&id, now);
            }
        }
    }

    /// When [`wake`](Daemon::wake) next has something to do, or `None` while no golem lives.
    pub fn next_wake(&self) -> Option<SystemTime> {
        self.live_golems()
            .into_iter()
            .filter_map(|id| self.state.actors[&id].golem().map(Golem::next_wake))
            .min()
    }

    /// The actor's pi or its terminal died.
    pub fn exited(&mut self, actor: &ActorId, exit: Exit) {
        let Some(dead) = self.state.actors.get_mut(actor) else {
            return;
        };
        if *dead.status() == Status::Closed {
            return;
        }
        dead.die(exit.clone());
        self.pis.remove(actor);

        let id = self.host.message_id();
        if let Some(down) = Envelope::down(id, &self.state.actors[actor], exit, self.host.now()) {
            self.deliver(down);
        }
        self.close_golems_of(actor);
    }

    /// Closes the live golems of `maker`, which died.
    fn close_golems_of(&mut self, maker: &ActorId) {
        let golems: Vec<ActorId> = self
            .live_golems()
            .into_iter()
            .filter(|golem| self.state.actors[golem].parent() == Some(maker))
            .collect();

        golems.iter().for_each(|golem| self.end_golem(golem));
    }

    /// Closes a golem whose time or maker ended. A failure only goes to the log, and the next
    /// wake closes it again.
    fn end_golem(&mut self, golem: &ActorId) {
        if let Err(refusal) = self.close(golem) {
            eprintln!("dnd: golem {golem} wasn't closed: {refusal}");
        }
    }

    /// Sends the golem its prompt as its maker's input and moves its schedule on, unless it runs
    /// or hasn't consumed an input from its maker yet: that tick is skipped, not queued.
    fn tick(&mut self, id: &ActorId, now: SystemTime) {
        let actor = &self.state.actors[id];
        let golem = actor.golem().expect("only golems are ticked");
        let maker = *golem.maker();
        let prompt = golem.prompt().to_owned();
        let unconsumed = self.state.has_unconsumed_input(id, Sender::Actor(maker));
        let skip = unconsumed || *actor.status() == Status::Running;

        self.actor_mut(id).ticked(now);
        if skip {
            return;
        }

        let prompt = Outgoing {
            id: self.host.message_id(),
            text: prompt,
            when_busy: WhenBusy::Steer,
        };
        let tick = Envelope::address(prompt, Author::Actor(maker), &self.state.actors[id], now);
        self.deliver(tick);
    }
}

impl<H: Host> Daemon<H> {
    fn resolve(&self, target: &Target) -> Result<ActorId, Refusal> {
        let found = match target {
            Target::Id(id) => self.state.actors.get(id),
            Target::Name(name) => self
                .state
                .actors
                .values()
                .find(|actor| actor.name() == name),
        };
        found
            .map(|actor| *actor.id())
            .ok_or_else(|| Refusal::NoSuchActor(target.clone()))
    }

    /// `name` if no actor has it, else the first of `name-2`, `name-3`, … that none has.
    fn free_name(&self, name: Name) -> FreeName {
        let taken = |name: &Name| self.state.actors.values().any(|actor| actor.name() == name);
        if !taken(&name) {
            return FreeName {
                name,
                renamed: None,
            };
        }

        let numbered = (2..)
            .map(|n| name.numbered(n))
            .find(|numbered| !taken(numbered))
            .expect("finitely many actors leave a number free");
        FreeName {
            name: numbered.clone(),
            renamed: Some(numbered),
        }
    }

    /// The pane of the parent an actor runs under, so it can open beside it.
    fn near(&self, supervision: &Supervision) -> Option<Pane> {
        supervision
            .parent()
            .and_then(|parent| self.state.actors.get(parent))
            .map(|parent| parent.pane().clone())
    }

    fn actor_mut(&mut self, id: &ActorId) -> &mut Actor {
        self.state
            .actors
            .get_mut(id)
            .expect("resolved ids are registered actors")
    }

    /// The golems that aren't dead, in the order they were made.
    fn live_golems(&self) -> Vec<ActorId> {
        self.state
            .actors
            .values()
            .filter(|actor| actor.golem().is_some() && !actor.status().is_dead())
            .map(|actor| *actor.id())
            .collect()
    }

    /// Parent first, root last.
    fn ancestors(&self, id: &ActorId) -> Vec<ActorId> {
        let mut ancestors = Vec::new();
        let mut current = self.state.actors.get(id).and_then(Actor::parent);
        while let Some(parent) = current {
            ancestors.push(*parent);
            current = self.state.actors.get(parent).and_then(Actor::parent);
        }
        ancestors
    }

    /// The actor and everything under it, deepest first, so every goblin comes before its parent
    /// and the actor itself comes last.
    fn subtree(&self, id: &ActorId) -> Vec<ActorId> {
        let mut subtree: Vec<ActorId> = self
            .state
            .actors
            .values()
            .filter(|actor| actor.parent() == Some(id))
            .flat_map(|child| self.subtree(child.id()))
            .collect();
        subtree.push(*id);
        subtree
    }

    /// `None` for a root, which has every cap.
    fn effective_caps(&self, id: &ActorId) -> Option<Caps> {
        let actor = self.state.actors.get(id)?;
        match actor.supervision() {
            Supervision::Free | Supervision::Golem(_) => None,
            Supervision::Supervised { parent, caps } => Some(match self.effective_caps(parent) {
                Some(limit) => caps.within(&limit),
                None => caps.clone(),
            }),
        }
    }

    /// The supervision the actor's pi enforces: its parent, under its effective caps, or its
    /// golem's policy.
    fn told(&self, id: &ActorId) -> Supervision {
        let actor = &self.state.actors[id];
        if let Some(golem) = actor.golem() {
            return Supervision::Golem(golem.clone());
        }

        match (actor.parent(), self.effective_caps(id)) {
            (Some(parent), Some(caps)) => Supervision::Supervised {
                parent: *parent,
                caps,
            },
            (None, _) | (_, None) => Supervision::Free,
        }
    }

    /// Refuses a command a golem may not give: it only peeks and lists.
    fn may_command(&self, by: &ActorId, command: &ActorCommand) -> Result<(), Refusal> {
        match (self.state.actors[by].golem(), command) {
            (None, _) | (Some(_), ActorCommand::Peek(_) | ActorCommand::List(_)) => Ok(()),
            (Some(_), _) => Err(Refusal::ReadOnly),
        }
    }

    /// Refuses to free, adopt or resume a golem.
    fn not_golem(&self, id: &ActorId) -> Result<(), Refusal> {
        match self.state.actors[id].golem() {
            None => Ok(()),
            Some(_) => Err(Refusal::Golem(*id)),
        }
    }

    fn told_in_subtree(&self, id: &ActorId) -> Vec<(ActorId, Supervision)> {
        self.subtree(id)
            .into_iter()
            .map(|id| (id, self.told(&id)))
            .collect()
    }

    /// Pushes the supervision of every actor whose supervision changed since `before`.
    fn retell(&mut self, before: Vec<(ActorId, Supervision)>) {
        for (id, was) in before {
            let now = self.told(&id);
            if now != was && self.state.actors[&id].is_connected() {
                self.host.push(&id, DaemonLine::Supervision(now));
            }
        }
    }

    /// An actor closes its own goblins and golems, and an Orc anyone's, but nobody closes a free
    /// actor, itself or one of its ancestors.
    fn may_close(&self, by: &ActorId, id: &ActorId) -> Result<(), Refusal> {
        let ancestors = self.ancestors(id);
        if ancestors.contains(by) {
            return Ok(());
        }
        if ancestors.is_empty() {
            return Err(Refusal::CloseFree);
        }
        if id == by || self.ancestors(by).contains(id) {
            return Err(Refusal::CloseOwnLine);
        }

        match self.effective_caps(by) {
            Some(own) if !own.subagents => Err(Refusal::NoSubagents),
            _ => Ok(()),
        }
    }

    fn may_grant(&self, by: &ActorId, caps: &Caps) -> Result<(), Refusal> {
        match self.effective_caps(by) {
            None => Ok(()),
            Some(own) if !own.subagents => Err(Refusal::NoSubagents),
            Some(own) if !own.covers(caps) => Err(Refusal::CapsExceeded),
            Some(_) => Ok(()),
        }
    }

    fn notify(&mut self, id: &ActorId, notice: Notice) {
        let envelope = Envelope::notice(
            self.host.message_id(),
            &self.state.actors[id],
            notice,
            self.host.now(),
        );
        self.deliver(envelope);
    }

    /// Names the actors the envelope mentions, tracks it and pushes it if its recipient is
    /// connected. A message id already tracked is not delivered again.
    fn deliver(&mut self, envelope: Envelope) {
        if self.state.is_tracked(envelope.id()) {
            return;
        }
        let envelope =
            envelope.named(|id| self.state.actors.get(id).map(|actor| actor.name().clone()));

        let to = *envelope.to();
        if self.state.actors.get(&to).is_some_and(Actor::is_connected) {
            self.host.push(&to, DaemonLine::Deliver(envelope.clone()));
        }
        self.state.messages.push(Tracked {
            envelope,
            delivery: Delivery::Queued,
        });
    }

    /// The message, now marked, if the actor was sent it.
    fn mark(
        &mut self,
        actor: &ActorId,
        message: &MessageId,
        delivery: Delivery,
    ) -> Option<&Tracked> {
        let tracked = self.state.sent_to_mut(actor, message)?;
        tracked.delivery = delivery;
        Some(tracked)
    }
}

/// Removes a workspace added for a launch that failed, keeping the error that failed it.
fn undo_workspace<H: Host>(host: &mut H, workspace: &Workspace, error: HostError) -> HostError {
    match host.remove_workspace(workspace) {
        Ok(_) => error,
        Err(removing) => HostError(format!(
            "{error}; removing its workspace failed too: {removing}"
        )),
    }
}

/// Moves the window of `id` beside `near`, its new parent's pane, or on its own for a new root,
/// then each of its goblins beside its parent. A dead actor has no window, and its goblins stay
/// where they are.
fn rehome<H: Host>(
    host: &mut H,
    actors: &BTreeMap<ActorId, Actor>,
    id: &ActorId,
    near: Option<&Pane>,
) -> Result<(), HostError> {
    let actor = &actors[id];
    if actor.status().is_dead() {
        return Ok(());
    }
    host.rehome(actor.pane(), actor.name(), near)?;

    actors
        .values()
        .filter(|goblin| goblin.parent() == Some(id))
        .try_for_each(|goblin| rehome(host, actors, goblin.id(), Some(actor.pane())))
}

struct FreeName {
    name: Name,
    /// Set when the name differs from the one asked for.
    renamed: Option<Name>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoSuchActor(Target),
    NameTaken(Name),
    CannotFree,
    /// Only the user closes a free actor.
    CloseFree,
    /// An actor can't close itself or one of its ancestors.
    CloseOwnLine,
    /// Adopt and send need a live actor; resume it first.
    Dead(ActorId),
    /// Resume needs a dead or closed actor, and forget needs the actor and its goblins dead.
    Alive(ActorId),
    /// An actor can't adopt itself or one of its ancestors.
    Cycle,
    /// Only an Orc spawns, adopts or closes another's goblins: a free actor, or a goblin with the
    /// `subagents` cap.
    NoSubagents,
    /// A supervised actor can't grant caps it lacks.
    CapsExceeded,
    /// A golem is read-only: it may only peek and list.
    ReadOnly,
    /// A golem can't be freed, adopted or resumed: make a new one.
    Golem(ActorId),
    /// A close went through the whole subtree, but not every actor closed cleanly: each one that
    /// didn't, and why.
    NotClosed(Vec<(ActorId, HostError)>),
    Host(HostError),
}

impl Display for Refusal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchActor(Target::Id(id)) => write!(f, "no actor has the id {id}"),
            Self::NoSuchActor(Target::Name(name)) => write!(f, "no actor is named \"{name}\""),
            Self::NameTaken(name) => write!(f, "an actor is already named \"{name}\""),
            Self::CannotFree => {
                f.write_str("only an actor's parent or the actor itself can free it")
            }
            Self::CloseFree => f.write_str("only the user can close a free actor"),
            Self::CloseOwnLine => f.write_str("an actor can't close itself or its ancestors"),
            Self::Dead(id) => write!(f, "actor {id} is dead; resume it first"),
            Self::Alive(id) => write!(f, "actor {id} is still running"),
            Self::Cycle => f.write_str("an actor can't adopt itself or its ancestors"),
            Self::NoSubagents => f.write_str("a goblin needs the subagents cap for that"),
            Self::CapsExceeded => f.write_str("a goblin can't grant caps it lacks"),
            Self::ReadOnly => f.write_str("a golem is read-only: it may only peek and list"),
            Self::Golem(id) => write!(
                f,
                "actor {id} is a golem, which can't be freed, adopted or resumed: make a new one"
            ),
            Self::NotClosed(failures) => {
                for (position, (id, error)) in failures.iter().enumerate() {
                    if position > 0 {
                        f.write_str("\n")?;
                    }
                    write!(f, "actor {id} wasn't closed cleanly: {error}")?;
                }
                Ok(())
            }
            Self::Host(error) => error.fmt(f),
        }
    }
}

impl Error for Refusal {}

impl From<HostError> for Refusal {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::mem;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use uuid::Uuid;

    use crate::actor::{
        Actor, ActorId, Caps, ChangeId, Exit, Name, Pane, Place, SessionFile, Status, Supervision,
        Tools, Workspace,
    };
    use crate::command::{
        ActorCommand, Context, Filter, Folder, Glob, Model, Spawn, StatusFilter, Target,
        UserCommand,
    };
    use crate::golem::Timing;
    use crate::host::process::{Pid, Snapshot};
    use crate::host::{Host, HostError, Launch};
    use crate::message::{Body, Delivery, Envelope, MessageId, Notice, Outgoing, Sender, WhenBusy};
    use crate::test_helpers::{actor, answered, id, name};
    use crate::wire::{DaemonLine, Hello, Response};

    use super::{Daemon, Refusal, State};

    /// Hands out ids 1, 2, 3, … and records what the daemon asked of the world. Its clock stands
    /// at the epoch until a test [advances](FakeHost::advance) it.
    #[derive(Default)]
    pub(crate) struct FakeHost {
        next: u128,
        elapsed: Duration,
        calls: Vec<Call>,
        failing_launch: bool,
        /// The pane whose stop fails.
        failing_stop: Option<Pane>,
        /// The folder of the workspace whose removal fails.
        failing_remove: Option<PathBuf>,
        failing_rehome: bool,
        launched: HashMap<ActorId, Launch>,
        processes: Snapshot,
        outbox: Vec<(ActorId, DaemonLine)>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        AddWorkspace(Name),
        RemoveWorkspace(PathBuf),
        /// A workspace's folder, and the changes it's added back on.
        RestoreWorkspace(PathBuf, Vec<ChangeId>),
        Launch(ActorId),
        Stop(Pane),
        /// A pane, and the pane it moves beside.
        Rehome(Pane, Option<Pane>),
        /// An actor, and its pi's process.
        Kill(ActorId, Option<Pid>),
        Push(ActorId, DaemonLine),
    }

    impl FakeHost {
        fn next(&mut self) -> u128 {
            self.next += 1;
            self.next
        }

        pub(crate) fn advance(&mut self, by: Duration) {
            self.elapsed += by;
        }

        /// What the actor's pi says when it connects.
        fn hello(&self, actor: &ActorId) -> Hello {
            let launch = &self.launched[actor];
            Hello {
                actor: *actor,
                name: launch.name.clone(),
                session: launch.session.clone(),
                cwd: launch.cwd.clone(),
                pane: pane(actor),
                pid: Some(pid(actor)),
            }
        }

        fn bodies_to(&self, to: &ActorId) -> Vec<Body> {
            self.envelopes_to(to)
                .into_iter()
                .map(|envelope| envelope.body().clone())
                .collect()
        }

        fn envelopes_to(&self, to: &ActorId) -> Vec<Envelope> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Push(id, DaemonLine::Deliver(envelope)) if id == to => {
                        Some(envelope.clone())
                    }
                    Call::AddWorkspace(_)
                    | Call::RemoveWorkspace(_)
                    | Call::RestoreWorkspace(..)
                    | Call::Launch(_)
                    | Call::Stop(_)
                    | Call::Rehome(..)
                    | Call::Kill(..)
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
                    | Call::RestoreWorkspace(..)
                    | Call::Launch(_)
                    | Call::Stop(_)
                    | Call::Rehome(..)
                    | Call::Kill(..)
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
                removed: None,
            })
        }

        fn remove_workspace(&mut self, workspace: &Workspace) -> Result<Vec<ChangeId>, HostError> {
            if self.failing_remove.as_ref() == Some(&workspace.dir) {
                return Err(HostError("the folder didn't go".to_owned()));
            }

            self.calls
                .push(Call::RemoveWorkspace(workspace.dir.clone()));
            Ok(sat_on())
        }

        fn restore_workspace(
            &mut self,
            workspace: &Workspace,
            _: &Name,
            on: &[ChangeId],
        ) -> Result<(), HostError> {
            self.calls
                .push(Call::RestoreWorkspace(workspace.dir.clone(), on.to_vec()));
            Ok(())
        }

        fn session(&mut self, _: &Context, _: &Path) -> Result<(ActorId, SessionFile), HostError> {
            let n = self.next();
            let session = SessionFile::try_from(PathBuf::from(format!("/sessions/{n}.jsonl")))
                .expect("an absolute .jsonl path");
            Ok((ActorId::from(Uuid::from_u128(n)), session))
        }

        fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError> {
            if self.failing_launch {
                return Err(HostError("the terminal didn't start".to_owned()));
            }

            self.calls.push(Call::Launch(launch.actor));
            self.launched.insert(launch.actor, launch.clone());
            Ok(pane(&launch.actor))
        }

        fn stop(&mut self, pane: &Pane) -> Result<(), HostError> {
            if self.failing_stop.as_ref() == Some(pane) {
                return Err(HostError("the terminal didn't stop".to_owned()));
            }

            self.calls.push(Call::Stop(pane.clone()));
            Ok(())
        }

        fn rehome(&mut self, pane: &Pane, _: &Name, near: Option<&Pane>) -> Result<(), HostError> {
            if self.failing_rehome {
                return Err(HostError("the window didn't move".to_owned()));
            }

            self.calls.push(Call::Rehome(pane.clone(), near.cloned()));
            Ok(())
        }

        fn processes(&mut self) -> Snapshot {
            self.processes.clone()
        }

        fn kill(&mut self, actor: &ActorId, pi: Option<Pid>) {
            self.calls.push(Call::Kill(*actor, pi));
        }

        fn peek(&mut self, _: &SessionFile) -> Result<String, HostError> {
            Ok(String::new())
        }

        fn push(&mut self, to: &ActorId, line: DaemonLine) {
            self.calls.push(Call::Push(*to, line.clone()));
            self.outbox.push((*to, line));
        }

        fn take_outbox(&mut self) -> Vec<(ActorId, DaemonLine)> {
            mem::take(&mut self.outbox)
        }

        fn now(&self) -> SystemTime {
            SystemTime::UNIX_EPOCH + self.elapsed
        }

        fn message_id(&mut self) -> MessageId {
            let n = self.next();
            MessageId::new(format!("daemon-{n}"))
        }
    }

    /// The changes the fake says every workspace's working copy sat on when it was removed.
    fn sat_on() -> Vec<ChangeId> {
        vec!["kpqvunts".parse().expect("a change id")]
    }

    fn pane(actor: &ActorId) -> Pane {
        format!("rex:block:{actor}")
            .parse()
            .expect("test panes are Rex blocks")
    }

    /// The process a test actor's pi runs as.
    fn pid(actor: &ActorId) -> Pid {
        let low = u32::from_str_radix(&actor.to_string()[32..], 16).expect("a uuid ends in hex");
        Pid::from(10_000 + low)
    }

    fn outgoing(id: &str, text: &str) -> Outgoing {
        Outgoing {
            id: MessageId::new(id),
            text: text.to_owned(),
            when_busy: WhenBusy::Steer,
        }
    }

    fn with_subagents() -> Caps {
        Caps {
            subagents: true,
            ..Caps::default()
        }
    }

    fn with_force_push() -> Caps {
        Caps {
            force_push: true,
            ..Caps::default()
        }
    }

    fn repo() -> Folder {
        Folder::Borrow(PathBuf::from("/repo"))
    }

    fn new_workspace() -> Folder {
        Folder::NewWorkspace {
            from: PathBuf::from("/code/repo"),
        }
    }

    fn new_daemon() -> Daemon<FakeHost> {
        Daemon::new(FakeHost::default())
    }

    /// A root the user started by running pi, connected. Its id is far from the ones the fake
    /// hands out.
    fn orc(daemon: &mut Daemon<FakeHost>, n: u128) -> ActorId {
        let id = id(1000 + n);
        let session = SessionFile::try_from(PathBuf::from(format!("/sessions/orc-{n}.jsonl")))
            .expect("an absolute .jsonl path");
        daemon.connected(Hello {
            actor: id,
            name: name(&format!("orc-{n}")),
            session,
            cwd: PathBuf::from("/repo"),
            pane: pane(&id),
            pid: Some(pid(&id)),
        });
        id
    }

    fn orc_peer(daemon: &mut Daemon<FakeHost>) -> ActorId {
        orc(daemon, 99)
    }

    fn spawn(called: &str, folder: Folder) -> Spawn {
        Spawn {
            name: name(called),
            context: Context::Fresh,
            folder,
            model: None,
            task: outgoing(&format!("task-{called}"), "do it"),
        }
    }

    /// A root the user starts.
    fn start(
        daemon: &mut Daemon<FakeHost>,
        called: &str,
        folder: Folder,
    ) -> Result<ActorId, Refusal> {
        match daemon.from_user(UserCommand::Start(spawn(called, folder)))? {
            Response::Spawned(id) => Ok(id),
            other => panic!("start answered {other:?}"),
        }
    }

    /// A goblin `parent` spawns under itself.
    fn try_spawn(
        daemon: &mut Daemon<FakeHost>,
        parent: &ActorId,
        called: &str,
        folder: Folder,
        caps: Caps,
    ) -> Result<ActorId, Refusal> {
        match daemon.from_actor(
            parent,
            ActorCommand::Spawn {
                spawn: spawn(called, folder),
                caps,
            },
        )? {
            Response::Spawned(id) => Ok(id),
            other => panic!("spawn answered {other:?}"),
        }
    }

    fn connect(daemon: &mut Daemon<FakeHost>, id: &ActorId) {
        let hello = daemon.host().hello(id);
        daemon.connected(hello);
    }

    /// A connected goblin of `parent` with the caps given.
    fn connected(
        daemon: &mut Daemon<FakeHost>,
        parent: &ActorId,
        called: &str,
        folder: Folder,
        caps: Caps,
    ) -> ActorId {
        let id = try_spawn(daemon, parent, called, folder, caps).expect("the spawn succeeds");
        connect(daemon, &id);
        id
    }

    /// A connected read-only goblin of `parent` that may spawn its own.
    fn goblin(daemon: &mut Daemon<FakeHost>, parent: &ActorId, called: &str) -> ActorId {
        connected(daemon, parent, called, repo(), with_subagents())
    }

    const PROMPT: &str = "check the build";

    fn golem_model() -> Model {
        "anthropic/claude-haiku-5-5:low"
            .parse()
            .expect("a model with a provider")
    }

    /// A golem `maker` makes with the default timing.
    fn make_golem(
        daemon: &mut Daemon<FakeHost>,
        maker: &ActorId,
        called: &str,
    ) -> Result<ActorId, Refusal> {
        let make = ActorCommand::Golem {
            name: name(called),
            task: PROMPT.to_owned(),
            model: golem_model(),
            timing: Timing::default(),
        };
        match daemon.from_actor(maker, make)? {
            Response::Spawned(id) => Ok(id),
            other => panic!("golem answered {other:?}"),
        }
    }

    /// A connected golem of `maker` that has taken and consumed its first tick, so it idles.
    fn idle_golem(daemon: &mut Daemon<FakeHost>, maker: &ActorId, called: &str) -> ActorId {
        let id = make_golem(daemon, maker, called).expect("the golem is made");
        connect(daemon, &id);
        take_tick(daemon, &id);
        id
    }

    /// The golem takes the oldest tick it hasn't, and runs on it.
    fn take_tick(daemon: &mut Daemon<FakeHost>, golem: &ActorId) {
        let waiting = daemon
            .state()
            .messages()
            .iter()
            .find(|tracked| {
                tracked.envelope.to() == golem
                    && tracked.delivery != Delivery::Consumed
                    && matches!(tracked.envelope.body(), Body::Input { .. })
            })
            .expect("a tick is waiting")
            .envelope
            .id()
            .clone();
        daemon.accepted(golem, &waiting);
        daemon.consumed(golem, &waiting);
        daemon.started(golem);
        daemon.settled(golem, answered("green"));
    }

    fn minutes(minutes: u64) -> Duration {
        Duration::from_secs(60 * minutes)
    }

    /// How many ticks the daemon has sent the golem, taken or not.
    fn ticks(daemon: &Daemon<FakeHost>, golem: &ActorId) -> usize {
        daemon
            .state()
            .messages()
            .iter()
            .filter(|tracked| tracked.envelope.to() == golem)
            .filter(|tracked| matches!(tracked.envelope.body(), Body::Input { text, .. } if text == PROMPT))
            .count()
    }

    fn listed(daemon: &mut Daemon<FakeHost>) -> Vec<Actor> {
        counted(daemon)
            .into_iter()
            .map(|(actor, _)| actor)
            .collect()
    }

    /// Each actor `list` shows, with its count of processes.
    fn counted(daemon: &mut Daemon<FakeHost>) -> Vec<(Actor, usize)> {
        match daemon
            .from_user(UserCommand::List(Filter::default()))
            .expect("list always succeeds")
        {
            Response::Actors(listed) => listed
                .into_iter()
                .map(|listed| (listed.actor, listed.processes))
                .collect(),
            other => panic!("list answered {other:?}"),
        }
    }

    /// The names of the actors `list` shows through `filter`.
    fn names_through(
        daemon: &mut Daemon<FakeHost>,
        filter: Filter,
    ) -> Result<BTreeSet<String>, Refusal> {
        match daemon.from_user(UserCommand::List(filter))? {
            Response::Actors(listed) => Ok(listed
                .iter()
                .map(|listed| listed.actor.name().to_string())
                .collect()),
            other => panic!("list answered {other:?}"),
        }
    }

    fn find(daemon: &mut Daemon<FakeHost>, id: &ActorId) -> Option<Actor> {
        listed(daemon).into_iter().find(|actor| actor.id() == id)
    }

    fn exit() -> Exit {
        Exit {
            code: Some(1),
            tail: Vec::new(),
        }
    }

    #[test]
    fn the_user_starts_a_root_and_an_orc_spawns_its_own_child() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);

        let root = start(&mut daemon, "root", repo()).expect("the start succeeds");
        let child = try_spawn(&mut daemon, &orc, "child", repo(), with_force_push())
            .expect("the spawn succeeds");

        let cases = [
            ("root", root, Supervision::Free),
            (
                "child",
                child,
                Supervision::Supervised {
                    parent: orc,
                    caps: with_force_push(),
                },
            ),
        ];

        for (case, id, supervision) in cases {
            let actor = find(&mut daemon, &id).expect("the new actor is listed");
            assert_eq!(
                (case, actor.supervision(), actor.status()),
                (case, &supervision, &Status::Starting)
            );
        }
    }

    #[test]
    fn a_spawn_in_a_new_workspace_owns_it_and_a_borrow_does_not() {
        let mut daemon = new_daemon();
        let workspace = Workspace {
            dir: PathBuf::from("/code/repo-owner"),
            source: PathBuf::from("/code/repo"),
            removed: None,
        };

        let cases = [
            ("owner", new_workspace(), Place::Owned(workspace)),
            (
                "borrower",
                Folder::Borrow(PathBuf::from("/code/repo")),
                Place::Borrowed(PathBuf::from("/code/repo")),
            ),
        ];

        for (called, folder, place) in cases {
            let id = start(&mut daemon, called, folder).expect("the start succeeds");
            assert_eq!(
                (called, find(&mut daemon, &id).expect("listed").place()),
                (called, &place)
            );
        }
    }

    #[test]
    fn a_failed_launch_removes_the_workspace_it_added() {
        let mut daemon = new_daemon();
        daemon.host_mut().failing_launch = true;

        let started = start(&mut daemon, "owner", new_workspace());

        assert!(matches!(started, Err(Refusal::Host(_))), "{started:?}");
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
    fn a_name_is_taken_until_its_actor_is_forgotten() {
        let mut daemon = new_daemon();
        let first = start(&mut daemon, "twin", repo()).expect("the start succeeds");

        assert_eq!(
            start(&mut daemon, "twin", repo()),
            Err(Refusal::NameTaken(name("twin")))
        );

        daemon.exited(&first, exit());
        assert_eq!(
            start(&mut daemon, "twin", repo()),
            Err(Refusal::NameTaken(name("twin")))
        );

        daemon
            .from_user(UserCommand::Close(Target::Id(first)))
            .expect("the user closes anything");
        assert_eq!(
            start(&mut daemon, "twin", repo()),
            Err(Refusal::NameTaken(name("twin")))
        );

        daemon
            .from_user(UserCommand::Forget(Target::Id(first)))
            .expect("a closed actor is forgotten");
        let after_forget = start(&mut daemon, "twin", repo());
        assert!(after_forget.is_ok(), "{after_forget:?}");
    }

    #[test]
    fn only_an_orc_spawns_and_grants_only_caps_it_has() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let able = goblin(&mut daemon, &orc, "able");
        let plain = connected(&mut daemon, &orc, "plain", repo(), Caps::default());

        let cases = [
            ("a root granting force-push", orc, with_force_push(), Ok(())),
            ("a goblin with subagents", able, Caps::default(), Ok(())),
            (
                "a goblin granting force-push it lacks",
                able,
                with_force_push(),
                Err(Refusal::CapsExceeded),
            ),
            (
                "a goblin without subagents",
                plain,
                Caps::default(),
                Err(Refusal::NoSubagents),
            ),
        ];

        for (n, (case, parent, caps, expected)) in cases.into_iter().enumerate() {
            let spawned = try_spawn(&mut daemon, &parent, &format!("child-{n}"), repo(), caps);
            assert_eq!((case, spawned.map(|_| ())), (case, expected));
        }
    }

    fn last_supervision(daemon: &Daemon<FakeHost>, id: &ActorId) -> Supervision {
        daemon
            .host()
            .supervisions_to(id)
            .pop()
            .expect("a connected pi has been told its supervision")
    }

    #[test]
    fn a_goblin_works_under_only_the_caps_all_its_ancestors_have() {
        let mut daemon = new_daemon();
        let other_orc = orc(&mut daemon, 2);
        let orc = orc(&mut daemon, 1);
        let middle = connected(
            &mut daemon,
            &orc,
            "middle",
            repo(),
            Caps {
                force_push: true,
                subagents: true,
                ..Caps::default()
            },
        );
        let leaf = connected(&mut daemon, &middle, "leaf", repo(), with_force_push());
        let narrow = goblin(&mut daemon, &orc, "narrow");

        let under_middle = |caps| Supervision::Supervised {
            parent: middle,
            caps,
        };
        assert_eq!(
            last_supervision(&daemon, &leaf),
            under_middle(with_force_push())
        );

        let steps = [
            (
                "a goblin without force-push adopts its parent",
                narrow,
                ActorCommand::Adopt {
                    actor: Target::Id(middle),
                    caps: with_subagents(),
                },
                Caps::default(),
            ),
            (
                "its parent frees itself",
                middle,
                ActorCommand::Free(Target::Id(middle)),
                with_force_push(),
            ),
            (
                "the narrow goblin adopts its parent again",
                narrow,
                ActorCommand::Adopt {
                    actor: Target::Id(middle),
                    caps: with_subagents(),
                },
                Caps::default(),
            ),
            (
                "a root adopts its parent, granting force-push",
                other_orc,
                ActorCommand::Adopt {
                    actor: Target::Id(middle),
                    caps: Caps {
                        force_push: true,
                        subagents: true,
                        ..Caps::default()
                    },
                },
                with_force_push(),
            ),
        ];

        for (step, by, command, effective) in steps {
            daemon.from_actor(&by, command).expect("the step succeeds");
            assert_eq!(
                (step, last_supervision(&daemon, &leaf)),
                (step, under_middle(effective))
            );
        }
    }

    #[test]
    fn a_goblin_grants_only_caps_its_ancestors_let_it_have() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let high = connected(
            &mut daemon,
            &orc,
            "high",
            repo(),
            Caps {
                force_push: true,
                subagents: true,
                ..Caps::default()
            },
        );
        let low = connected(
            &mut daemon,
            &high,
            "low",
            repo(),
            Caps {
                force_push: true,
                subagents: true,
                ..Caps::default()
            },
        );
        let narrow = goblin(&mut daemon, &orc, "narrow");
        daemon
            .from_actor(
                &narrow,
                ActorCommand::Adopt {
                    actor: Target::Id(high),
                    caps: with_subagents(),
                },
            )
            .expect("the adopt succeeds");

        let granted = try_spawn(&mut daemon, &low, "child", repo(), with_force_push());

        assert_eq!(granted, Err(Refusal::CapsExceeded));
    }

    #[test]
    fn the_task_reaches_a_goblin_after_its_supervision_once_it_connects() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let id = try_spawn(&mut daemon, &orc, "goblin", repo(), Caps::default())
            .expect("the spawn succeeds");

        assert_eq!(daemon.host().bodies_to(&id), []);

        connect(&mut daemon, &id);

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
        assert_eq!(
            daemon.host().supervisions_to(&id),
            [Supervision::Supervised {
                parent: orc,
                caps: Caps::default()
            }]
        );
    }

    #[test]
    fn resending_a_message_id_delivers_it_once() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");

        for _ in 0..2 {
            let send = ActorCommand::Send {
                to: Target::Id(goblin),
                message: outgoing("m1", "skip the tests"),
            };
            daemon.from_actor(&orc, send).expect("the send succeeds");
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
        let goblin = goblin(&mut daemon, &first, "goblin");

        daemon.settled(&goblin, answered("one"));
        daemon
            .from_actor(
                &second,
                ActorCommand::Adopt {
                    actor: Target::Id(goblin),
                    caps: Caps::default(),
                },
            )
            .expect("the adopt succeeds");
        daemon.settled(&goblin, answered("two"));
        daemon
            .from_actor(&second, ActorCommand::Free(Target::Id(goblin)))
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
        let goblin = goblin(&mut daemon, &orc, "goblin");

        for id in ["consumed", "unread"] {
            let send = ActorCommand::Send {
                to: Target::Id(goblin),
                message: outgoing(id, "what's the plan?"),
            };
            daemon.from_actor(&peer, send).expect("the send succeeds");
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
    fn a_request_is_replied_once_across_several_settles_even_when_consumed_during_an_earlier_run() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let peer = orc_peer(&mut daemon);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let ask = |daemon: &mut Daemon<FakeHost>, id: &str| {
            let send = ActorCommand::Send {
                to: Target::Id(goblin),
                message: outgoing(id, "what's the plan?"),
            };
            daemon.from_actor(&peer, send).expect("the send succeeds");
            daemon.accepted(&goblin, &MessageId::new(id));
            daemon.consumed(&goblin, &MessageId::new(id));
        };
        let reply = |re: &str, outcome| Body::Reply {
            re: MessageId::new(re),
            outcome,
        };

        ask(&mut daemon, "first");
        daemon.started(&goblin);
        ask(&mut daemon, "second");
        daemon.settled(&goblin, answered("one"));
        daemon.settled(&goblin, answered("two"));
        ask(&mut daemon, "third");
        daemon.settled(&goblin, answered("three"));
        daemon.settled(&goblin, answered("four"));

        assert_eq!(
            daemon.host().bodies_to(&peer),
            [
                reply("first", answered("one")),
                reply("second", answered("one")),
                reply("third", answered("three")),
            ]
        );
    }

    #[test]
    fn a_delivery_names_the_actors_it_mentions() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let peer = orc_peer(&mut daemon);

        daemon
            .from_actor(
                &peer,
                ActorCommand::Send {
                    to: Target::Id(goblin),
                    message: outgoing("ask", "what's left?"),
                },
            )
            .expect("the send succeeds");
        daemon.exited(&goblin, exit());

        let names = |to: &ActorId| -> Vec<BTreeMap<ActorId, Name>> {
            daemon
                .host()
                .envelopes_to(to)
                .iter()
                .map(|envelope| envelope.names().clone())
                .collect()
        };
        assert_eq!(
            (names(&goblin), names(&orc)),
            (
                vec![
                    BTreeMap::from([(orc, name("orc-1"))]),
                    BTreeMap::from([(peer, name("orc-99"))]),
                ],
                vec![BTreeMap::from([(goblin, name("goblin"))])],
            )
        );
    }

    #[test]
    fn a_dead_goblin_sends_down_to_its_parent() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");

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
        let goblin = goblin(&mut daemon, &orc, "goblin");

        daemon.exited(&orc, exit());
        daemon.settled(&goblin, answered("done"));
        assert_eq!(daemon.host().bodies_to(&orc), []);

        daemon
            .from_user(UserCommand::Resume(Target::Id(orc)))
            .expect("a dead actor resumes");
        connect(&mut daemon, &orc);

        assert_eq!(
            daemon.host().bodies_to(&orc),
            [Body::Report(answered("done"))]
        );
    }

    #[test]
    fn resume_relaunches_only_a_dead_actor_and_keeps_its_parent() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");

        assert_eq!(
            daemon.from_user(UserCommand::Resume(Target::Id(goblin))),
            Err(Refusal::Alive(goblin))
        );

        daemon.exited(&goblin, exit());
        daemon
            .from_actor(&orc, ActorCommand::Resume(Target::Id(goblin)))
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
        let middle = goblin(&mut daemon, &orc, "middle");
        let leaf = goblin(&mut daemon, &middle, "leaf");
        let plain = connected(&mut daemon, &orc, "plain", repo(), Caps::default());
        let dead = goblin(&mut daemon, &orc, "dead");
        daemon.exited(&dead, exit());
        let stray = orc_peer(&mut daemon);

        let cases = [
            ("itself", leaf, leaf, Caps::default(), Err(Refusal::Cycle)),
            (
                "its parent",
                leaf,
                middle,
                Caps::default(),
                Err(Refusal::Cycle),
            ),
            (
                "its grandparent",
                leaf,
                orc,
                Caps::default(),
                Err(Refusal::Cycle),
            ),
            (
                "a dead actor",
                orc,
                dead,
                Caps::default(),
                Err(Refusal::Dead(dead)),
            ),
            (
                "a root, as a goblin without subagents",
                plain,
                stray,
                Caps::default(),
                Err(Refusal::NoSubagents),
            ),
            (
                "another's goblin, as a goblin without subagents",
                plain,
                leaf,
                Caps::default(),
                Err(Refusal::NoSubagents),
            ),
            (
                "granting caps it lacks",
                middle,
                stray,
                with_force_push(),
                Err(Refusal::CapsExceeded),
            ),
            (
                "a root, as a goblin with subagents",
                middle,
                stray,
                Caps::default(),
                Ok(Response::Done),
            ),
            (
                "another's goblin, as a root",
                orc,
                leaf,
                with_force_push(),
                Ok(Response::Done),
            ),
        ];

        for (case, by, actor, caps, expected) in cases {
            let adopted = daemon.from_actor(
                &by,
                ActorCommand::Adopt {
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
            .from_actor(
                &orc,
                ActorCommand::Adopt {
                    actor: Target::Id(stray),
                    caps: Caps::default(),
                },
            )
            .expect("the adopt succeeds");
        daemon
            .from_actor(&stray, ActorCommand::Free(Target::Id(stray)))
            .expect("an actor frees itself");

        let adopted = Supervision::Supervised {
            parent: orc,
            caps: Caps::default(),
        };
        assert_eq!(
            daemon.host().supervisions_to(&stray),
            [Supervision::Free, adopted, Supervision::Free]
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
    fn an_actor_runs_from_its_pis_start_until_it_settles() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let status = |daemon: &mut Daemon<FakeHost>| {
            find(daemon, &goblin)
                .expect("the actor is listed")
                .status()
                .clone()
        };

        daemon.accepted(&goblin, &MessageId::new("task-goblin"));
        let accepted = status(&mut daemon);
        daemon.started(&goblin);
        let started = status(&mut daemon);
        daemon.settled(&goblin, answered("done"));
        let settled = status(&mut daemon);

        assert_eq!(
            [accepted, started, settled],
            [Status::Idle, Status::Running, Status::Idle]
        );
    }

    #[test]
    fn adopting_moves_the_live_subtree_beside_the_adopter_parents_first() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let stray = orc_peer(&mut daemon);
        let child = goblin(&mut daemon, &stray, "child");
        let grandchild = goblin(&mut daemon, &child, "grandchild");
        let dead = goblin(&mut daemon, &stray, "dead");
        daemon.exited(&dead, exit());
        let before = daemon.host().effects().len();

        daemon
            .from_actor(
                &orc,
                ActorCommand::Adopt {
                    actor: Target::Id(stray),
                    caps: Caps::default(),
                },
            )
            .expect("the adopt succeeds");

        let expected = [
            Call::Rehome(pane(&stray), Some(pane(&orc))),
            Call::Rehome(pane(&child), Some(pane(&stray))),
            Call::Rehome(pane(&grandchild), Some(pane(&child))),
        ];
        assert_eq!(daemon.host().effects()[before..], expected);
    }

    #[test]
    fn freeing_moves_the_subtree_into_a_terminal_of_its_own() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let child = goblin(&mut daemon, &orc, "child");
        let grandchild = goblin(&mut daemon, &child, "grandchild");
        let before = daemon.host().effects().len();

        daemon
            .from_actor(&orc, ActorCommand::Free(Target::Id(child)))
            .expect("a parent frees its goblin");

        let expected = [
            Call::Rehome(pane(&child), None),
            Call::Rehome(pane(&grandchild), Some(pane(&child))),
        ];
        assert_eq!(daemon.host().effects()[before..], expected);
    }

    #[test]
    fn a_failed_rehome_refuses_and_leaves_the_supervision() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let child = goblin(&mut daemon, &orc, "child");
        let stray = orc_peer(&mut daemon);
        daemon.host_mut().failing_rehome = true;

        let cases = [
            (
                "adopt",
                stray,
                ActorCommand::Adopt {
                    actor: Target::Id(stray),
                    caps: Caps::default(),
                },
            ),
            ("free", child, ActorCommand::Free(Target::Id(child))),
        ];

        for (case, actor, command) in cases {
            let was = find(&mut daemon, &actor)
                .expect("the actor is listed")
                .supervision()
                .clone();

            let refused = daemon.from_actor(&orc, command);

            let now = find(&mut daemon, &actor)
                .expect("the actor is listed")
                .supervision()
                .clone();
            assert_eq!(
                (case, matches!(refused, Err(Refusal::Host(_))), now),
                (case, true, was)
            );
        }
    }

    #[test]
    fn an_orc_closes_any_goblin_or_golem_but_not_a_free_actor_itself_or_its_ancestors() {
        let cases = [
            ("the user its leaf", None, 2, Ok(Response::Done)),
            ("the user an orc", None, 0, Ok(Response::Done)),
            ("a grandparent its leaf", Some(0), 2, Ok(Response::Done)),
            ("a parent its leaf", Some(1), 2, Ok(Response::Done)),
            ("a stranger orc a leaf", Some(3), 2, Ok(Response::Done)),
            ("a stranger orc a golem", Some(3), 6, Ok(Response::Done)),
            (
                "a stranger orc's orc goblin a leaf",
                Some(4),
                2,
                Ok(Response::Done),
            ),
            (
                "a stranger orc's plain goblin a leaf",
                Some(5),
                2,
                Err(Refusal::NoSubagents),
            ),
            (
                "a plain goblin its own golem",
                Some(5),
                7,
                Ok(Response::Done),
            ),
            ("a stranger orc an orc", Some(3), 0, Err(Refusal::CloseFree)),
            ("a leaf itself", Some(2), 2, Err(Refusal::CloseOwnLine)),
            ("a leaf its parent", Some(2), 1, Err(Refusal::CloseOwnLine)),
        ];

        for (case, by, target, expected) in cases {
            let mut daemon = new_daemon();
            let orc = orc(&mut daemon, 1);
            let middle = goblin(&mut daemon, &orc, "middle");
            let leaf = goblin(&mut daemon, &middle, "leaf");
            let stranger = orc_peer(&mut daemon);
            let able = goblin(&mut daemon, &stranger, "able");
            let plain = connected(&mut daemon, &stranger, "plain", repo(), Caps::default());
            let golem = make_golem(&mut daemon, &orc, "watch").expect("the golem is made");
            let plain_golem =
                make_golem(&mut daemon, &plain, "plain-watch").expect("the golem is made");
            let actors = [orc, middle, leaf, stranger, able, plain, golem, plain_golem];

            let close = Target::Id(actors[target]);
            let closed = match by {
                None => daemon.from_user(UserCommand::Close(close)),
                Some(n) => daemon.from_actor(&actors[n], ActorCommand::Close(close)),
            };
            assert_eq!((case, closed), (case, expected));
        }
    }

    #[test]
    fn close_stops_goblins_bottom_up_removes_only_owned_workspaces_and_keeps_them_closed() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let owner = connected(
            &mut daemon,
            &orc,
            "owner",
            new_workspace(),
            with_subagents(),
        );
        let reader = goblin(&mut daemon, &owner, "reader");
        let before = daemon.host().effects().len();

        daemon
            .from_user(UserCommand::Close(Target::Id(orc)))
            .expect("the user closes anything");

        let expected = [
            Call::Kill(reader, Some(pid(&reader))),
            Call::Stop(pane(&reader)),
            Call::Kill(owner, Some(pid(&owner))),
            Call::Stop(pane(&owner)),
            Call::RemoveWorkspace(PathBuf::from("/code/repo-owner")),
            Call::Kill(orc, Some(pid(&orc))),
            Call::Stop(pane(&orc)),
        ];
        assert_eq!(daemon.host().effects()[before..], expected);
        let kept: Vec<(ActorId, Status)> = listed(&mut daemon)
            .iter()
            .map(|actor| (*actor.id(), actor.status().clone()))
            .collect();
        assert_eq!(
            kept,
            [
                (owner, Status::Closed),
                (reader, Status::Closed),
                (orc, Status::Closed)
            ]
        );
        let workspace = Workspace {
            dir: PathBuf::from("/code/repo-owner"),
            source: PathBuf::from("/code/repo"),
            removed: Some(sat_on()),
        };
        assert_eq!(
            find(&mut daemon, &owner).expect("listed").place(),
            &Place::Owned(workspace)
        );
    }

    #[test]
    fn a_closed_actor_resumes_by_name_or_id_in_its_workspace_added_back_on_its_changes() {
        let cases = [
            ("by name", Target::Name(name("owner"))),
            ("by id", Target::Id(id(1))),
        ];

        for (case, target) in cases {
            let mut daemon = new_daemon();
            let orc = orc(&mut daemon, 1);
            let owner = connected(&mut daemon, &orc, "owner", new_workspace(), Caps::default());
            daemon
                .from_actor(&orc, ActorCommand::Close(Target::Id(owner)))
                .expect("an Orc closes its goblin");
            let before = daemon.host().effects().len();

            let resumed = daemon.from_actor(&orc, ActorCommand::Resume(target));

            assert_eq!((case, resumed), (case, Ok(Response::Done)));
            assert_eq!(
                (case, &daemon.host().effects()[before..]),
                (
                    case,
                    &[
                        Call::RestoreWorkspace(PathBuf::from("/code/repo-owner"), sat_on()),
                        Call::Launch(owner),
                    ][..]
                )
            );
            let actor = find(&mut daemon, &owner).expect("listed");
            let workspace = Workspace {
                dir: PathBuf::from("/code/repo-owner"),
                source: PathBuf::from("/code/repo"),
                removed: None,
            };
            assert_eq!(
                (case, actor.place(), actor.status()),
                (case, &Place::Owned(workspace), &Status::Starting)
            );
            assert_eq!(
                (case, &daemon.host().launched[&owner].cwd),
                (case, &PathBuf::from("/code/repo-owner"))
            );
        }
    }

    #[test]
    fn a_failed_launch_on_resume_removes_the_workspace_it_added_back_and_keeps_the_actor_closed() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let owner = connected(&mut daemon, &orc, "owner", new_workspace(), Caps::default());
        daemon
            .from_user(UserCommand::Close(Target::Id(owner)))
            .expect("the user closes anything");
        daemon.host_mut().failing_launch = true;
        let before = daemon.host().effects().len();

        let resumed = daemon.from_user(UserCommand::Resume(Target::Id(owner)));

        assert!(matches!(resumed, Err(Refusal::Host(_))), "{resumed:?}");
        assert_eq!(
            daemon.host().effects()[before..],
            [
                Call::RestoreWorkspace(PathBuf::from("/code/repo-owner"), sat_on()),
                Call::RemoveWorkspace(PathBuf::from("/code/repo-owner")),
            ]
        );
        let actor = find(&mut daemon, &owner).expect("listed");
        let Place::Owned(workspace) = actor.place() else {
            panic!("the owner keeps its workspace");
        };
        assert_eq!(
            (actor.status(), workspace.removed.as_ref()),
            (&Status::Closed, Some(&sat_on()))
        );
    }

    #[test]
    fn list_shows_only_the_actors_every_filter_admits() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let auth = connected(
            &mut daemon,
            &orc,
            "shop-auth",
            new_workspace(),
            with_subagents(),
        );
        let crates = Folder::Borrow(PathBuf::from("/code/repo/crates"));
        connected(&mut daemon, &auth, "shop-db", crates, Caps::default());
        let scout = goblin(&mut daemon, &orc, "scout");
        daemon.started(&scout);
        let gone = goblin(&mut daemon, &orc, "gone");
        daemon.exited(&gone, exit());
        let shut = goblin(&mut daemon, &orc, "shut");
        daemon
            .from_user(UserCommand::Close(Target::Id(shut)))
            .expect("the user closes anything");
        let lookalike = Folder::Borrow(PathBuf::from("/code/repository"));
        connected(&mut daemon, &orc, "lookalike", lookalike, Caps::default());

        let cwd = |dir: &str| Filter {
            cwd: Some(PathBuf::from(dir)),
            ..Filter::default()
        };
        let glob = |glob: &str| Filter {
            name: Some(Glob::from(glob.to_owned())),
            ..Filter::default()
        };
        let status = |status| Filter {
            status: Some(status),
            ..Filter::default()
        };
        let under = |target: &str| Filter {
            under: Some(target.parse().expect("a target")),
            ..Filter::default()
        };
        let every = [
            "orc-1",
            "shop-auth",
            "shop-db",
            "scout",
            "gone",
            "shut",
            "lookalike",
        ];
        let cases = [
            ("none", Filter::default(), Ok(&every[..])),
            (
                "cwd: source or under",
                cwd("/code/repo"),
                Ok(&["shop-auth", "shop-db"][..]),
            ),
            (
                "cwd: a workspace",
                cwd("/code/repo-shop-auth"),
                Ok(&["shop-auth"][..]),
            ),
            (
                "cwd: borrowed",
                cwd("/repo"),
                Ok(&["orc-1", "scout", "gone", "shut"][..]),
            ),
            (
                "name: star",
                glob("shop-*"),
                Ok(&["shop-auth", "shop-db"][..]),
            ),
            ("name: question mark", glob("?co*t"), Ok(&["scout"][..])),
            (
                "status: live",
                status(StatusFilter::Live),
                Ok(&["orc-1", "shop-auth", "shop-db", "scout", "lookalike"][..]),
            ),
            (
                "status: running",
                status(StatusFilter::Running),
                Ok(&["scout"][..]),
            ),
            (
                "status: idle",
                status(StatusFilter::Idle),
                Ok(&["orc-1", "shop-auth", "shop-db", "lookalike"][..]),
            ),
            (
                "status: dead",
                status(StatusFilter::Dead),
                Ok(&["gone", "shut"][..]),
            ),
            (
                "under a goblin",
                under("shop-auth"),
                Ok(&["shop-auth", "shop-db"][..]),
            ),
            ("under a root", under("orc-1"), Ok(&every[..])),
            (
                "all of them",
                Filter {
                    cwd: Some(PathBuf::from("/code/repo")),
                    name: Some(Glob::from("shop-*".to_owned())),
                    status: Some(StatusFilter::Idle),
                    under: Some(Target::Name(name("shop-db"))),
                },
                Ok(&["shop-db"][..]),
            ),
            (
                "under nobody",
                under("nobody"),
                Err(Refusal::NoSuchActor(Target::Name(name("nobody")))),
            ),
        ];

        for (case, filter, expected) in cases {
            let expected =
                expected.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
            assert_eq!((case, names_through(&mut daemon, filter)), (case, expected));
        }
    }

    #[test]
    fn a_closed_goblins_pi_exiting_leaves_it_closed_and_tells_its_parent_nothing() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        daemon
            .from_actor(&orc, ActorCommand::Close(Target::Id(goblin)))
            .expect("an Orc closes its goblin");

        daemon.exited(&goblin, exit());

        assert_eq!(
            find(&mut daemon, &goblin).expect("listed").status(),
            &Status::Closed
        );
        assert_eq!(daemon.host().bodies_to(&orc), []);
    }

    #[test]
    fn list_counts_the_processes_under_each_live_pi_or_carrying_its_actors_id() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let ps = format!(
            "  20 {orc_pi} /bin/bash -c cargo test\n\
             \x20 21    20 cargo test\n\
             \x20 30     1 python3 DND_ACTOR={goblin}\n",
            orc_pi = pid(&orc),
        );
        daemon.host_mut().processes = Snapshot::parse(&ps, Pid::from(99_999));

        let count = |daemon: &mut Daemon<FakeHost>, id: &ActorId| {
            counted(daemon)
                .into_iter()
                .find_map(|(actor, processes)| (actor.id() == id).then_some(processes))
                .expect("listed")
        };
        let live = [("the orc", orc, 2), ("the goblin", goblin, 1)];
        for (case, id, expected) in live {
            assert_eq!((case, count(&mut daemon, &id)), (case, expected));
        }

        daemon.exited(&orc, exit());
        assert_eq!(
            ("the dead orc", count(&mut daemon, &orc)),
            ("the dead orc", 0)
        );
    }

    #[test]
    fn a_pi_the_daemon_did_not_start_registers_as_a_root_in_its_folder() {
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

    /// A pi the user started, connected under the name it asked for.
    fn stranger(daemon: &mut Daemon<FakeHost>, n: u128, called: &str) -> ActorId {
        let id = id(2000 + n);
        let session = SessionFile::try_from(PathBuf::from(format!("/sessions/stranger-{n}.jsonl")))
            .expect("an absolute .jsonl path");
        daemon.connected(Hello {
            actor: id,
            name: name(called),
            session,
            cwd: PathBuf::from("/repo"),
            pane: pane(&id),
            pid: None,
        });
        id
    }

    #[test]
    fn a_hello_from_a_new_pane_moves_a_known_actor_there() {
        let mut daemon = new_daemon();
        let id = stranger(&mut daemon, 1, "wanderer");
        let moved: Pane = "rex:block:elsewhere".parse().expect("a Rex block");
        let session = SessionFile::try_from(PathBuf::from("/sessions/moved.jsonl"))
            .expect("an absolute .jsonl path");

        daemon.connected(Hello {
            actor: id,
            name: name("wanderer"),
            session: session.clone(),
            cwd: PathBuf::from("/repo"),
            pane: moved.clone(),
            pid: None,
        });

        let actor = &daemon.state().actors[&id];
        assert_eq!((actor.pane(), actor.session()), (&moved, &session));
    }

    #[test]
    fn a_send_to_a_dead_actor_is_refused() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        daemon.exited(&goblin, exit());

        let sent = daemon.from_actor(
            &orc,
            ActorCommand::Send {
                to: Target::Id(goblin),
                message: outgoing("m1", "still there?"),
            },
        );

        assert_eq!(sent, Err(Refusal::Dead(goblin)));
    }

    #[test]
    fn any_actor_resumes_peeks_at_and_sends_to_any_other() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let peer = orc_peer(&mut daemon);
        daemon.exited(&goblin, exit());

        let steps = [
            (
                "resume",
                ActorCommand::Resume(Target::Id(goblin)),
                Response::Done,
            ),
            (
                "peek",
                ActorCommand::Peek(Target::Id(goblin)),
                Response::Progress(String::new()),
            ),
            (
                "send",
                ActorCommand::Send {
                    to: Target::Id(goblin),
                    message: outgoing("m1", "hello"),
                },
                Response::Done,
            ),
        ];

        for (step, command, expected) in steps {
            assert_eq!(
                (step, daemon.from_actor(&peer, command)),
                (step, Ok(expected))
            );
        }
    }

    #[test]
    fn a_close_whose_stop_fails_goes_on_but_keeps_that_actor_live_and_its_workspace() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let middle = connected(
            &mut daemon,
            &orc,
            "middle",
            new_workspace(),
            with_subagents(),
        );
        let leaf = goblin(&mut daemon, &middle, "leaf");
        daemon.host_mut().failing_stop = Some(pane(&middle));
        let before = daemon.host().effects().len();

        let closed = daemon.from_user(UserCommand::Close(Target::Id(orc)));

        let failure = HostError("the terminal didn't stop".to_owned());
        assert_eq!(closed, Err(Refusal::NotClosed(vec![(middle, failure)])));
        let statuses: Vec<(ActorId, bool)> = [orc, middle, leaf]
            .iter()
            .map(|id| {
                (
                    *id,
                    find(&mut daemon, id).expect("listed").status().is_dead(),
                )
            })
            .collect();
        assert_eq!(statuses, [(orc, true), (middle, false), (leaf, true)]);
        assert!(
            !daemon.host().effects()[before..]
                .iter()
                .any(|call| matches!(call, Call::RemoveWorkspace(_))),
            "a workspace is removed only after its pane stopped"
        );
    }

    #[test]
    fn a_close_that_failed_can_be_retried_to_close_what_is_left() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let middle = goblin(&mut daemon, &orc, "middle");
        daemon.host_mut().failing_stop = Some(pane(&middle));
        daemon
            .from_user(UserCommand::Close(Target::Id(orc)))
            .expect_err("the stop fails");
        daemon.host_mut().failing_stop = None;

        let retried = daemon.from_user(UserCommand::Close(Target::Id(middle)));

        assert_eq!(retried, Ok(Response::Done));
        assert_eq!(
            find(&mut daemon, &middle).expect("listed").status(),
            &Status::Closed
        );
    }

    #[test]
    fn a_close_whose_workspace_removal_fails_closes_the_actor_but_keeps_its_workspace_unremoved() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let owner = connected(&mut daemon, &orc, "owner", new_workspace(), Caps::default());
        daemon.host_mut().failing_remove = Some(PathBuf::from("/code/repo-owner"));

        let closed = daemon.from_user(UserCommand::Close(Target::Id(orc)));

        let failure = HostError("the folder didn't go".to_owned());
        assert_eq!(closed, Err(Refusal::NotClosed(vec![(owner, failure)])));
        let actor = find(&mut daemon, &owner).expect("listed");
        let Place::Owned(workspace) = actor.place() else {
            panic!("the owner keeps its workspace");
        };
        assert_eq!(
            (actor.status(), workspace.removed.as_ref()),
            (&Status::Closed, None)
        );
        assert_eq!(
            find(&mut daemon, &orc).expect("listed").status(),
            &Status::Closed
        );

        let before = daemon.host().effects().len();
        daemon
            .from_user(UserCommand::Resume(Target::Id(owner)))
            .expect("the folder is still there");

        assert_eq!(daemon.host().effects()[before..], [Call::Launch(owner)]);
    }

    #[test]
    fn a_refusal_to_close_says_each_actor_that_failed_and_why_on_its_own_line() {
        let refusal = Refusal::NotClosed(vec![
            (id(1), HostError("the terminal didn't stop".to_owned())),
            (id(2), HostError("the folder didn't go".to_owned())),
        ]);

        assert_eq!(
            refusal.to_string(),
            "actor 00000000-0000-0000-0000-000000000001 wasn't closed cleanly: the terminal didn't stop\n\
             actor 00000000-0000-0000-0000-000000000002 wasn't closed cleanly: the folder didn't go"
        );
    }

    #[test]
    fn forgetting_drops_a_dead_actor_and_its_dead_goblins_and_touches_nothing_else() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let owner = connected(
            &mut daemon,
            &orc,
            "owner",
            new_workspace(),
            with_subagents(),
        );
        let reader = goblin(&mut daemon, &owner, "reader");
        daemon.exited(&reader, exit());
        daemon.exited(&owner, exit());
        let before = daemon.host().effects().len();

        let forgotten = daemon.from_user(UserCommand::Forget(Target::Name(name("owner"))));

        assert_eq!(forgotten, Ok(Response::Done));
        let left: Vec<ActorId> = listed(&mut daemon)
            .iter()
            .map(|actor| *actor.id())
            .collect();
        assert_eq!(left, [orc]);
        assert_eq!(daemon.host().effects()[before..], []);
        let waiting: Vec<ActorId> = daemon
            .state()
            .messages()
            .iter()
            .map(|tracked| *tracked.envelope.to())
            .collect();
        assert_eq!(waiting, [orc]);
    }

    #[test]
    fn only_a_dead_actor_whose_goblins_are_all_dead_is_forgotten() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let live = goblin(&mut daemon, &orc, "live");
        let orphaning = goblin(&mut daemon, &orc, "orphaning");
        let orphan = goblin(&mut daemon, &orphaning, "orphan");
        daemon.exited(&orphaning, exit());
        let dead = goblin(&mut daemon, &orc, "dead");
        daemon.exited(&dead, exit());
        let closed = goblin(&mut daemon, &orc, "closed");
        daemon
            .from_actor(&orc, ActorCommand::Close(Target::Id(closed)))
            .expect("an Orc closes its goblin");

        let cases = [
            ("a live actor", live, Err(Refusal::Alive(live))),
            ("a closed actor", closed, Ok(Response::Done)),
            (
                "a dead actor with a live goblin",
                orphaning,
                Err(Refusal::Alive(orphan)),
            ),
            ("a dead actor with no goblins", dead, Ok(Response::Done)),
        ];

        for (case, id, expected) in cases {
            let forgotten = daemon.from_user(UserCommand::Forget(Target::Id(id)));
            assert_eq!((case, forgotten), (case, expected));
        }
    }

    #[test]
    fn a_pi_whose_name_is_taken_is_renamed_and_told() {
        let mut daemon = new_daemon();
        let first = stranger(&mut daemon, 1, "twin");
        let second = stranger(&mut daemon, 2, "twin");
        let third = stranger(&mut daemon, 3, "twin");

        let cases = [
            (first, "twin", None),
            (second, "twin-2", Some(name("twin-2"))),
            (third, "twin-3", Some(name("twin-3"))),
        ];

        for (id, called, told) in cases {
            let actor = find(&mut daemon, &id).expect("a connected pi is listed");
            let renamed = daemon.host().calls.iter().find_map(|call| match call {
                Call::Push(to, DaemonLine::Renamed(name)) if *to == id => Some(name.clone()),
                Call::AddWorkspace(_)
                | Call::RemoveWorkspace(_)
                | Call::RestoreWorkspace(..)
                | Call::Launch(_)
                | Call::Stop(_)
                | Call::Rehome(..)
                | Call::Kill(..)
                | Call::Push(..) => None,
            });
            assert_eq!(
                (called, actor.name(), renamed),
                (called, &name(called), told)
            );
        }
    }

    #[test]
    fn a_restarted_daemon_waits_for_each_pi_and_sends_only_what_it_had_not_taken() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let goblin = goblin(&mut daemon, &orc, "goblin");
        daemon.accepted(&goblin, &MessageId::new("task-goblin"));
        daemon
            .from_actor(
                &orc,
                ActorCommand::Send {
                    to: Target::Id(goblin),
                    message: outgoing("unread", "and then?"),
                },
            )
            .expect("the send succeeds");
        daemon.exited(&orc, exit());
        daemon.settled(&goblin, answered("done"));

        let host = mem::take(daemon.host_mut());
        let mut daemon = Daemon::restart(host, daemon.state().clone());

        let statuses = [
            ("the live goblin", goblin, Status::Starting),
            ("the dead orc", orc, Status::Dead(exit())),
        ];
        for (case, id, expected) in statuses {
            assert_eq!(
                (case, find(&mut daemon, &id).expect("listed").status()),
                (case, &expected)
            );
        }

        let before = daemon.host().calls.len();
        connect(&mut daemon, &goblin);
        let pushed: Vec<&DaemonLine> = daemon.host().calls[before..]
            .iter()
            .filter_map(|call| match call {
                Call::Push(to, line) if *to == goblin => Some(line),
                Call::AddWorkspace(_)
                | Call::RemoveWorkspace(_)
                | Call::RestoreWorkspace(..)
                | Call::Launch(_)
                | Call::Stop(_)
                | Call::Rehome(..)
                | Call::Kill(..)
                | Call::Push(..) => None,
            })
            .collect();
        let unread = Body::Input {
            text: "and then?".to_owned(),
            when_busy: WhenBusy::Steer,
        };
        assert!(
            matches!(pushed.as_slice(), [DaemonLine::Supervision(_), DaemonLine::Deliver(envelope)] if *envelope.body() == unread),
            "{pushed:?}"
        );
    }

    #[test]
    fn a_goblin_opens_near_its_parent_and_a_root_wherever_the_terminal_puts_it() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let root = start(&mut daemon, "root", repo()).expect("the start succeeds");
        let goblin = goblin(&mut daemon, &orc, "goblin");
        let near =
            |daemon: &Daemon<FakeHost>, id: &ActorId| daemon.host().launched[id].near.clone();

        assert_eq!(("a root", near(&daemon, &root)), ("a root", None));
        assert_eq!(
            ("a goblin", near(&daemon, &goblin)),
            ("a goblin", Some(pane(&orc)))
        );

        daemon.exited(&goblin, exit());
        daemon
            .from_user(UserCommand::Resume(Target::Id(goblin)))
            .expect("a dead actor resumes");
        assert_eq!(
            ("a resumed goblin", near(&daemon, &goblin)),
            ("a resumed goblin", Some(pane(&orc)))
        );
    }

    #[test]
    fn a_golem_starts_fresh_in_its_makers_folder_on_its_model_with_the_prompt_as_its_first_tick() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);

        let golem = make_golem(&mut daemon, &orc, "watch").expect("the golem is made");
        connect(&mut daemon, &golem);

        let launch = &daemon.host().launched[&golem];
        assert_eq!(
            (&launch.model, launch.cwd.as_path(), &launch.near),
            (&Some(golem_model()), Path::new("/repo"), &Some(pane(&orc)))
        );
        let actor = find(&mut daemon, &golem).expect("the golem is listed");
        let Supervision::Golem(made) = actor.supervision() else {
            panic!("a golem is supervised as one: {:?}", actor.supervision());
        };
        assert_eq!(
            (made.maker(), made.model(), made.timeout().as_duration()),
            (&orc, &golem_model(), Duration::from_secs(30))
        );
        assert_eq!(
            daemon.host().supervisions_to(&golem),
            [Supervision::Golem(made.clone())]
        );
        let first = &daemon.host().envelopes_to(&golem)[0];
        assert_eq!(
            (first.body(), first.from()),
            (
                &Body::Input {
                    text: PROMPT.to_owned(),
                    when_busy: WhenBusy::Steer
                },
                &Sender::Actor(orc)
            )
        );
    }

    #[test]
    fn a_golem_gets_its_prompt_once_every_period() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let golem = idle_golem(&mut daemon, &orc, "watch");

        let steps = [
            (
                "a moment before the first period",
                minutes(5) - Duration::from_secs(1),
                1,
            ),
            ("when it falls due", Duration::from_secs(1), 2),
            ("woken again at once", Duration::ZERO, 2),
            ("a period after the tick", minutes(5), 3),
        ];

        let mut taken = 1;
        for (case, pass, expected) in steps {
            daemon.host_mut().advance(pass);
            daemon.wake();
            if ticks(&daemon, &golem) > taken {
                take_tick(&mut daemon, &golem);
                taken += 1;
            }
            assert_eq!((case, ticks(&daemon, &golem)), (case, expected));
        }
    }

    #[test]
    fn a_tick_is_skipped_while_the_golem_runs_or_has_not_consumed_the_last() {
        let cases = [
            ("running", true, 1, 2),
            ("the last tick unconsumed", false, 1, 1),
        ];

        for (case, running, after_skip, after_next) in cases {
            let mut daemon = new_daemon();
            let orc = orc(&mut daemon, 1);
            let golem = make_golem(&mut daemon, &orc, "watch").expect("the golem is made");
            connect(&mut daemon, &golem);
            if running {
                take_tick(&mut daemon, &golem);
                daemon.started(&golem);
            }

            daemon.host_mut().advance(minutes(5));
            daemon.wake();
            let skipped = ticks(&daemon, &golem);
            if running {
                daemon.settled(&golem, answered("green"));
            }
            daemon.host_mut().advance(minutes(5));
            daemon.wake();

            assert_eq!(
                (case, skipped, ticks(&daemon, &golem)),
                (case, after_skip, after_next)
            );
        }
    }

    #[test]
    fn a_restarted_daemon_sends_a_golem_one_tick_for_all_it_missed() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let golem = idle_golem(&mut daemon, &orc, "watch");

        let host = mem::take(daemon.host_mut());
        let mut daemon = Daemon::restart(host, daemon.state().clone());
        let before = daemon.host().bodies_to(&golem).len();
        daemon.host_mut().advance(minutes(60));
        daemon.wake();
        daemon.wake();
        connect(&mut daemon, &golem);

        let pushed = daemon.host().bodies_to(&golem).split_off(before);
        let prompts = pushed
            .iter()
            .filter(|body| matches!(body, Body::Input { text, .. } if text == PROMPT))
            .count();
        assert_eq!((ticks(&daemon, &golem), prompts), (2, 1));
    }

    #[test]
    fn a_golems_settle_goes_to_its_maker_as_a_tick_and_its_death_tells_nobody() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let golem = make_golem(&mut daemon, &orc, "watch").expect("the golem is made");
        connect(&mut daemon, &golem);

        take_tick(&mut daemon, &golem);
        daemon.exited(&golem, exit());

        assert_eq!(
            daemon.host().bodies_to(&orc),
            [Body::Tick(answered("green"))]
        );
    }

    #[test]
    fn a_golem_closes_at_its_deadline_and_wakes_nothing_after() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let golem = idle_golem(&mut daemon, &orc, "watch");

        let first_wake = daemon.next_wake();
        daemon.host_mut().advance(minutes(119));
        daemon.wake();
        let before = (
            find(&mut daemon, &golem).expect("listed").status().clone(),
            daemon.next_wake(),
        );
        daemon.host_mut().advance(minutes(1));
        daemon.wake();
        let closed = find(&mut daemon, &golem).expect("a closed golem is listed");
        let ticks_then = ticks(&daemon, &golem);
        daemon.host_mut().advance(minutes(10));
        daemon.wake();

        assert_eq!(first_wake, Some(SystemTime::UNIX_EPOCH + minutes(5)));
        assert_eq!(before.0, Status::Idle);
        assert_eq!(
            (
                closed.status(),
                daemon.host().effects().contains(&Call::Stop(pane(&golem)))
            ),
            (&Status::Closed, true)
        );
        assert_eq!(
            (ticks(&daemon, &golem), daemon.next_wake()),
            (ticks_then, None)
        );
    }

    #[test]
    fn a_golem_closes_when_its_maker_is_closed_or_dies_or_closes_it() {
        type End = fn(&mut Daemon<FakeHost>, &ActorId, &ActorId);
        let cases: [(&str, End, Status); 3] = [
            (
                "the maker is closed",
                |daemon, orc, _| {
                    daemon
                        .from_user(UserCommand::Close(Target::Id(*orc)))
                        .expect("the user closes anything");
                },
                Status::Closed,
            ),
            (
                "the maker dies",
                |daemon, orc, _| daemon.exited(orc, exit()),
                Status::Idle,
            ),
            (
                "the maker closes it",
                |daemon, orc, golem| {
                    daemon
                        .from_actor(orc, ActorCommand::Close(Target::Id(*golem)))
                        .expect("a maker closes its golem");
                },
                Status::Idle,
            ),
        ];

        for (case, end, goblins) in cases {
            let mut daemon = new_daemon();
            let orc = orc(&mut daemon, 1);
            let golem = idle_golem(&mut daemon, &orc, "watch");
            let goblin = goblin(&mut daemon, &orc, "goblin");

            end(&mut daemon, &orc, &golem);

            let status = |daemon: &mut Daemon<FakeHost>, id| {
                find(daemon, &id).expect("listed").status().clone()
            };
            assert_eq!(
                (
                    case,
                    status(&mut daemon, golem),
                    status(&mut daemon, goblin)
                ),
                (case, Status::Closed, goblins)
            );
        }
    }

    #[test]
    fn nobody_frees_adopts_or_resumes_a_golem() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let other = orc_peer(&mut daemon);
        let golem = idle_golem(&mut daemon, &orc, "watch");
        let target = Target::Id(golem);
        let refused = Err(Refusal::Golem(golem));

        let cases = [
            (
                "its maker frees it",
                daemon.from_actor(&orc, ActorCommand::Free(target.clone())),
            ),
            (
                "another actor adopts it",
                daemon.from_actor(
                    &other,
                    ActorCommand::Adopt {
                        actor: target.clone(),
                        caps: Caps::default(),
                    },
                ),
            ),
            (
                "the user resumes it",
                daemon.from_user(UserCommand::Resume(target.clone())),
            ),
        ];

        for (case, result) in cases {
            assert_eq!((case, result), (case, refused.clone()));
        }
    }

    #[test]
    fn a_golem_may_only_peek_and_list() {
        let mut daemon = new_daemon();
        let orc = orc(&mut daemon, 1);
        let golem = idle_golem(&mut daemon, &orc, "watch");
        let target = Target::Id(orc);

        let refused = [
            ActorCommand::Spawn {
                spawn: spawn("child", repo()),
                caps: Caps::default(),
            },
            ActorCommand::Golem {
                name: name("grandchild"),
                task: PROMPT.to_owned(),
                model: golem_model(),
                timing: Timing::default(),
            },
            ActorCommand::Adopt {
                actor: target.clone(),
                caps: Caps::default(),
            },
            ActorCommand::Free(target.clone()),
            ActorCommand::Resume(target.clone()),
            ActorCommand::Send {
                to: target.clone(),
                message: outgoing("hi", "hello"),
            },
            ActorCommand::Close(target.clone()),
        ];
        for command in refused {
            assert_eq!(
                (&command, daemon.from_actor(&golem, command.clone())),
                (&command, Err(Refusal::ReadOnly))
            );
        }

        assert!(matches!(
            daemon.from_actor(&golem, ActorCommand::Peek(target)),
            Ok(Response::Progress(_))
        ));
        assert!(matches!(
            daemon.from_actor(&golem, ActorCommand::List(Filter::default())),
            Ok(Response::Actors(_))
        ));
    }

    #[test]
    fn a_refusal_names_an_actor_by_its_plain_id() {
        let id = id(1);
        let cases = [
            (
                "no such actor",
                Refusal::NoSuchActor(Target::Id(id)),
                "no actor has the id 00000000-0000-0000-0000-000000000001",
            ),
            (
                "dead",
                Refusal::Dead(id),
                "actor 00000000-0000-0000-0000-000000000001 is dead; resume it first",
            ),
            (
                "alive",
                Refusal::Alive(id),
                "actor 00000000-0000-0000-0000-000000000001 is still running",
            ),
        ];

        for (case, refusal, expected) in cases {
            assert_eq!((case, refusal.to_string()), (case, expected.to_owned()));
        }
    }

    /// Every caps value over a small set: force-push, subagents and four tool sets.
    fn small_caps() -> Vec<Caps> {
        let tools = [
            Tools::All,
            Tools::Only(BTreeSet::from(["read".to_owned()])),
            Tools::Only(BTreeSet::from(["read".to_owned(), "bash".to_owned()])),
            Tools::Only(BTreeSet::new()),
        ];

        let mut all = Vec::new();
        for force_push in [false, true] {
            for subagents in [false, true] {
                for tools in &tools {
                    all.push(Caps {
                        force_push,
                        subagents,
                        tools: tools.clone(),
                    });
                }
            }
        }
        all
    }

    /// Whether `inner` allows nothing that `outer` doesn't, judged without the code under test.
    fn allows_no_more(inner: &Caps, outer: &Caps) -> bool {
        let tools = match (&inner.tools, &outer.tools) {
            (_, Tools::All) => true,
            (Tools::All, Tools::Only(_)) => false,
            (Tools::Only(inner), Tools::Only(outer)) => inner.is_subset(outer),
        };
        (!inner.force_push || outer.force_push) && (!inner.subagents || outer.subagents) && tools
    }

    #[test]
    fn a_goblin_is_told_caps_within_its_own_and_its_parents_for_every_chain_of_caps() {
        let all = small_caps();
        let mut checked = 0;

        for a in &all {
            for b in &all {
                for c in &all {
                    let granted = [a, b, c];
                    let chain = (1..=4).map(|n| {
                        let supervision = match n {
                            1 => Supervision::Free,
                            n => Supervision::Supervised {
                                parent: id(n - 1),
                                caps: granted[usize::try_from(n - 2).expect("a small index")]
                                    .clone(),
                            },
                        };
                        actor(n, supervision)
                    });
                    let daemon =
                        Daemon::restart(FakeHost::default(), State::new(chain, Vec::new()));

                    let case = (a, b, c);
                    assert_eq!((&case, daemon.told(&id(1))), (&case, Supervision::Free));
                    let mut parent_told: Option<Caps> = None;
                    for (n, granted) in (2..=4).zip(granted) {
                        let Supervision::Supervised { parent, caps } = daemon.told(&id(n)) else {
                            panic!("{case:?}: actor {n} isn't told it has a parent");
                        };

                        assert_eq!((&case, n, parent), (&case, n, id(n - 1)));
                        assert!(
                            allows_no_more(&caps, granted),
                            "{case:?}: actor {n} exceeds its own caps"
                        );
                        if let Some(limit) = &parent_told {
                            assert!(
                                allows_no_more(&caps, limit),
                                "{case:?}: actor {n} exceeds its parent's told caps"
                            );
                        }
                        parent_told = Some(caps);
                        checked += 1;
                    }
                }
            }
        }

        assert_eq!(checked, 16 * 16 * 16 * 3);
    }
}
