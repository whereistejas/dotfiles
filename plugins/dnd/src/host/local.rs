//! [`LocalHost`], the [`Host`] the binary runs with, on this machine.
//!
//! It launches and stops pis through a [`Terminals`] adapter, adds and removes jj workspaces
//! through [`Workspaces`], writes and reads session files through [`Sessions`] and `peek`, and
//! finds and ends actors' processes through [`Processes`].
//! It doesn't own the pis' connections: a pushed line waits in its outbox until the socket loop
//! [takes](Host::take_outbox) it and writes it.
//!
//! ```text
//!   Daemon ──push──▶ LocalHost.outbox ──take_outbox──▶ socket loop ──▶ pi
//! ```

use std::mem;
use std::path::Path;
use std::time::SystemTime;

use uuid::Uuid;

use crate::actor::{ActorId, Name, Pane, SessionFile, Workspace};
use crate::command::Context;
use crate::message::MessageId;
use crate::terminal::Terminals;
use crate::wire::DaemonLine;

use super::process::{Pid, Processes, Snapshot};
use super::session::{Sessions, peek};
use super::workspace::Workspaces;
use super::{Host, HostError, Launch};

pub struct LocalHost<T> {
    terminals: T,
    workspaces: Workspaces,
    sessions: Sessions,
    processes: Processes,
    outbox: Vec<(ActorId, DaemonLine)>,
}

impl<T: Terminals> LocalHost<T> {
    pub fn new(terminals: T, workspaces: Workspaces, sessions: Sessions) -> Self {
        Self {
            terminals,
            workspaces,
            sessions,
            processes: Processes::default(),
            outbox: Vec::new(),
        }
    }
}

impl<T: Terminals> Host for LocalHost<T> {
    fn add_workspace(&mut self, from: &Path, name: &Name) -> Result<Workspace, HostError> {
        self.workspaces.add(from, name)
    }

    fn remove_workspace(&mut self, workspace: &Workspace) -> Result<(), HostError> {
        self.workspaces.remove(workspace)
    }

    fn session(
        &mut self,
        context: &Context,
        cwd: &Path,
    ) -> Result<(ActorId, SessionFile), HostError> {
        self.sessions.start(context, cwd)
    }

    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError> {
        self.terminals.launch(launch)
    }

    fn stop(&mut self, pane: &Pane) -> Result<(), HostError> {
        self.terminals.stop(pane)
    }

    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        self.terminals.rehome(pane, name, near)
    }

    fn label(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) {
        if let Err(error) = self.terminals.label(pane, name, near) {
            eprintln!("dnd: the tab of {name} wasn't labelled: {error}");
        }
    }

    fn processes(&mut self) -> Snapshot {
        self.processes.snapshot().unwrap_or_else(|error| {
            eprintln!("dnd: the processes weren't listed: {error}");
            Snapshot::default()
        })
    }

    fn kill(&mut self, actor: &ActorId, pi: Option<Pid>) {
        if let Err(error) = self.processes.kill(actor, pi) {
            eprintln!("dnd: the processes of {actor} weren't all ended: {error}");
        }
    }

    fn peek(&mut self, session: &SessionFile) -> Result<String, HostError> {
        peek(session)
    }

    fn push(&mut self, to: &ActorId, line: DaemonLine) {
        self.outbox.push((*to, line));
    }

    fn take_outbox(&mut self) -> Vec<(ActorId, DaemonLine)> {
        mem::take(&mut self.outbox)
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn message_id(&mut self) -> MessageId {
        MessageId::new(Uuid::now_v7().to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use uuid::Uuid;

    use crate::actor::tests::id;
    use crate::actor::{Name, Pane, SessionFile, Supervision};
    use crate::host::session::Sessions;
    use crate::host::workspace::Workspaces;
    use crate::host::{Host, HostError, Launch};
    use crate::terminal::Terminals;
    use crate::wire::{DaemonLine, Response};

    use super::LocalHost;

    /// Records what it's asked to launch, stop, rehome and label, and fails to label `failing`.
    #[derive(Default)]
    struct FakeTerminals {
        launched: Vec<Launch>,
        stopped: Vec<Pane>,
        rehomed: Vec<(Pane, Name, Option<Pane>)>,
        labelled: Vec<(Pane, Name, Option<Pane>)>,
        failing: Option<Pane>,
    }

    impl Terminals for FakeTerminals {
        fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError> {
            self.launched.push(launch.clone());
            Ok(pane())
        }

        fn stop(&mut self, pane: &Pane) -> Result<(), HostError> {
            self.stopped.push(pane.clone());
            Ok(())
        }

        fn alive(&self, _pane: &Pane) -> Result<bool, HostError> {
            Ok(true)
        }

        fn rehome(
            &mut self,
            pane: &Pane,
            name: &Name,
            near: Option<&Pane>,
        ) -> Result<(), HostError> {
            self.rehomed
                .push((pane.clone(), name.clone(), near.cloned()));
            Ok(())
        }

        fn label(
            &mut self,
            pane: &Pane,
            name: &Name,
            near: Option<&Pane>,
        ) -> Result<(), HostError> {
            if self.failing.as_ref() == Some(pane) {
                return Err(HostError("the tab wasn't labelled".to_owned()));
            }

            self.labelled
                .push((pane.clone(), name.clone(), near.cloned()));
            Ok(())
        }
    }

    fn pane() -> Pane {
        "fake:1"
            .parse()
            .expect("a pane names an adapter and a handle")
    }

    fn host() -> LocalHost<FakeTerminals> {
        LocalHost::new(
            FakeTerminals::default(),
            Workspaces::new("false"),
            Sessions::new(PathBuf::from("/sessions")),
        )
    }

    #[test]
    fn pushed_lines_wait_in_the_outbox_in_order_until_taken() {
        let mut host = host();

        host.push(&id(1), DaemonLine::Response(Response::Done));
        host.push(&id(2), DaemonLine::Supervision(Supervision::Free));

        assert_eq!(
            host.take_outbox(),
            [
                (id(1), DaemonLine::Response(Response::Done)),
                (id(2), DaemonLine::Supervision(Supervision::Free)),
            ]
        );
        assert_eq!(host.take_outbox(), []);
    }

    #[test]
    fn launch_stop_and_rehome_go_to_the_terminals() {
        let mut host = host();
        let launch = Launch {
            actor: id(1),
            name: "goblin".parse().expect("a valid name"),
            session: SessionFile::try_from(PathBuf::from("/sessions/1.jsonl"))
                .expect("an absolute .jsonl path"),
            cwd: PathBuf::from("/repo"),
            model: None,
            near: None,
        };

        let launched = host.launch(&launch).expect("the fake launches");
        host.rehome(&launched, &launch.name, None)
            .expect("the fake rehomes");
        host.stop(&launched).expect("the fake stops");

        assert_eq!(launched, pane());
        assert_eq!(
            host.terminals.rehomed,
            [(pane(), launch.name.clone(), None)]
        );
        assert_eq!(host.terminals.launched, [launch]);
        assert_eq!(host.terminals.stopped, [pane()]);
    }

    #[test]
    fn a_label_goes_to_the_terminals_and_a_failed_one_is_only_logged() {
        let mut host = host();
        let name: Name = "orc".parse().expect("a valid name");
        let failing: Pane = "fake:2"
            .parse()
            .expect("a pane names an adapter and a handle");
        host.terminals.failing = Some(failing.clone());

        host.label(&pane(), &name, None);
        host.label(&failing, &name, None);

        assert_eq!(host.terminals.labelled, [(pane(), name, None)]);
    }

    #[test]
    fn message_ids_are_fresh_uuid_v7s() {
        let mut host = host();

        let ids = [host.message_id(), host.message_id()].map(|id| {
            let text = serde_json::to_value(id).expect("an id serializes");
            Uuid::parse_str(text.as_str().expect("an id is a string")).expect("an id is a uuid")
        });

        assert_ne!(ids[0], ids[1]);
        assert_eq!(ids.map(|id| id.get_version_num()), [7, 7]);
    }
}
