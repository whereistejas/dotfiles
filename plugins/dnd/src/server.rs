//! The daemon's socket: the connections of pis and of the user's commands, and the lines on them.
//!
//! [`serve`] accepts connections on `dnd.sock` and gives each a reader thread, which turns what
//! the client writes into [`Event`]s on one channel. One thread owns the [`Server`] and handles
//! the events in order. The [`Server`] holds the [`Daemon`], the [`Store`] and each connection's
//! [`Peer`], the end the daemon writes to. After every event it saves the daemon's state and writes
//! the host's outbox to the connected pis. A line for an actor with no connection is dropped: its
//! message stays queued in the daemon, which sends it again on the actor's next hello.
//!
//! Time reaches the daemon through [`Server::wake`], which `serve` calls whenever the next golem
//! tick or deadline is due, [`Server::until_wake`] away, so a quiet daemon sleeps.
//!
//! A connection opens with an [`Opening`]. A user command gets one [`Response`] and the
//! connection closes. A pi's hello makes the connection that actor's until it closes, which the
//! daemon takes as the pi's exit.
//!
//! ```text
//!   Opened ──▶ Opening ──Command──▶ Response, closed
//!                      └─Hello────▶ Pi ──PiLine…──▶ Closed: the actor exited
//! ```

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::actor::{ActorId, Exit};
use crate::daemon::{Daemon, Refusal};
use crate::host::Host;
use crate::store::Store;
use crate::wire::{DaemonLine, Opening, PiLine, Response};

/// Which connection an event is about, numbered by the socket loop as they're accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId(pub u64);

/// What happens on the socket, in the order the daemon thread handles it.
pub enum Event<P> {
    /// A client connected; the daemon writes to it through `P`.
    Opened(ConnectionId, P),
    /// The client wrote a line.
    Line(ConnectionId, String),
    /// The client went away, or the daemon closed the connection.
    Closed(ConnectionId),
}

/// The daemon's end of a connection.
pub trait Peer {
    /// Writes the line and a newline.
    fn send(&mut self, line: &str) -> io::Result<()>;

    /// Ends the connection. Its reader then reports it [`Closed`](Event::Closed).
    fn close(&mut self);
}

pub struct Server<H, S, P> {
    daemon: Daemon<H>,
    store: S,
    connections: HashMap<ConnectionId, Connection<P>>,
    /// The connection each connected actor's pi said hello on.
    pis: HashMap<ActorId, ConnectionId>,
}

enum Connection<P> {
    /// Waiting for its [`Opening`].
    Opening(P),
    /// A pi's, after its hello.
    Pi(ActorId, P),
}

impl<H: Host, S: Store, P: Peer> Server<H, S, P> {
    pub fn new(daemon: Daemon<H>, store: S) -> Self {
        Self {
            daemon,
            store,
            connections: HashMap::new(),
            pis: HashMap::new(),
        }
    }

    pub fn handle(&mut self, event: Event<P>) {
        match event {
            Event::Opened(id, peer) => {
                self.connections.insert(id, Connection::Opening(peer));
            }
            Event::Line(id, line) => self.line(id, &line),
            Event::Closed(id) => self.closed(id),
        }

        self.save();
        self.flush();
    }

    fn save(&mut self) {
        if let Err(error) = self.store.save(self.daemon.state()) {
            eprintln!("dnd: the state wasn't saved: {error}");
        }
    }

    /// How long until the daemon has something to do for the clock: at most [`IDLE`], and at
    /// least [`RETRY`], so a golem that fails to close doesn't spin the daemon thread.
    pub fn until_wake(&self) -> Duration {
        let now = self.daemon.host().now();
        self.daemon
            .next_wake()
            .map_or(IDLE, |at| at.duration_since(now).unwrap_or_default())
            .clamp(RETRY, IDLE)
    }

    /// Does what the clock made due, if anything: a golem's tick or its closing. It saves and
    /// writes the outbox only then.
    pub fn wake(&mut self) {
        let now = self.daemon.host().now();
        if self.daemon.next_wake().is_none_or(|at| at > now) {
            return;
        }

        self.daemon.wake();
        self.save();
        self.flush();
    }

    fn line(&mut self, id: ConnectionId, line: &str) {
        let Some(connection) = self.connections.get_mut(&id) else {
            return;
        };

        match connection {
            Connection::Opening(peer) => match serde_json::from_str(line) {
                Ok(Opening::Command(command)) => {
                    let response = answer(self.daemon.from_user(command));
                    send(peer, &response);
                    peer.close();
                }
                Ok(Opening::Pi(hello)) => {
                    let actor = hello.actor;
                    let Some(Connection::Opening(peer)) = self.connections.remove(&id) else {
                        unreachable!("the connection was just found opening");
                    };
                    self.connections.insert(id, Connection::Pi(actor, peer));
                    self.pis.insert(actor, id);
                    self.daemon.connected(hello);
                }
                Err(error) => refuse(id, peer, line, &error),
            },
            Connection::Pi(actor, peer) => match serde_json::from_str(line) {
                Ok(PiLine::Started) => self.daemon.started(actor),
                Ok(PiLine::Accepted(message)) => self.daemon.accepted(actor, &message),
                Ok(PiLine::Consumed(message)) => self.daemon.consumed(actor, &message),
                Ok(PiLine::Settled(outcome)) => self.daemon.settled(actor, outcome),
                Ok(PiLine::Command(command)) => {
                    let response = answer(self.daemon.from_actor(actor, command));
                    send(peer, &DaemonLine::Response(response));
                }
                Err(error) => refuse(id, peer, line, &error),
            },
        }
    }

    /// A pi's connection closing is its exit, unless it has said hello on a newer one since.
    fn closed(&mut self, id: ConnectionId) {
        let Some(Connection::Pi(actor, _)) = self.connections.remove(&id) else {
            return;
        };
        if self.pis.get(&actor) != Some(&id) {
            return;
        }

        self.pis.remove(&actor);
        let exit = Exit {
            code: None,
            tail: Vec::new(),
        };
        self.daemon.exited(&actor, exit);
    }

    /// Writes the host's outbox to the pis it's for, dropping what an unconnected pi would get.
    fn flush(&mut self) {
        for (actor, line) in self.daemon.host_mut().take_outbox() {
            let peer = self
                .pis
                .get(&actor)
                .and_then(|id| self.connections.get_mut(id));
            if let Some(Connection::Pi(_, peer)) = peer {
                send(peer, &line);
            }
        }
    }
}

fn answer(result: Result<Response, Refusal>) -> Response {
    result.unwrap_or_else(|refusal| Response::Refused(refusal.to_string()))
}

fn send(peer: &mut impl Peer, line: &impl Serialize) {
    let line = serde_json::to_string(line).expect("the daemon's lines are plain JSON");
    if let Err(error) = peer.send(&line) {
        eprintln!("dnd: a line wasn't written: {error}");
    }
}

/// Closes a connection that wrote a line it shouldn't have.
fn refuse(id: ConnectionId, peer: &mut impl Peer, line: &str, error: &serde_json::Error) {
    eprintln!("dnd: closing connection {}: {error}: {line}", id.0);
    peer.close();
}

impl Peer for UnixStream {
    fn send(&mut self, line: &str) -> io::Result<()> {
        self.write_all(format!("{line}\n").as_bytes())
    }

    fn close(&mut self) {
        // The client may be gone already, which is as closed as it gets.
        let _ = self.shutdown(Shutdown::Both);
    }
}

/// How long the daemon thread waits for an event when no golem needs waking.
const IDLE: Duration = Duration::from_secs(60);

/// The least the daemon thread waits between wakes.
const RETRY: Duration = Duration::from_secs(1);

/// How long a write to a client may block the daemon thread before it gives up on the line.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Accepts connections and handles every event on this thread, for as long as the daemon runs.
pub fn serve<H: Host, S: Store>(listener: UnixListener, mut server: Server<H, S, UnixStream>) {
    let (events, received) = mpsc::channel();
    thread::spawn(move || accept(&listener, &events));

    loop {
        match received.recv_timeout(server.until_wake()) {
            Ok(event) => server.handle(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        server.wake();
    }
}

/// Hands each new connection to the daemon thread, then reads its lines on a thread of its own.
/// A connection that fails before it's handed over is dropped, and the daemon goes on.
fn accept(listener: &UnixListener, events: &Sender<Event<UnixStream>>) {
    for (n, stream) in (0..).zip(listener.incoming()) {
        let id = ConnectionId(n);
        let opened = stream.and_then(|stream| {
            stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
            let reader = stream.try_clone()?;
            Ok((stream, reader))
        });
        let (stream, reader) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                eprintln!("dnd: connection {n} dropped: {error}");
                continue;
            }
        };
        if events.send(Event::Opened(id, stream)).is_err() {
            return;
        }

        let events = events.clone();
        thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                if events.send(Event::Line(id, line)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::Closed(id));
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::actor::{Caps, Exit, Status};
    use crate::command::{ActorCommand, Context, Folder, Spawn};
    use crate::daemon::Daemon;
    use crate::daemon::tests::FakeHost;
    use crate::message::{MessageId, Outgoing, WhenBusy};
    use crate::store::Store;
    use crate::store::sqlite::SqliteStore;
    use crate::test_helpers::{id, name};

    use super::{ConnectionId, Event, IDLE, Peer, Server};

    /// What a client read, shared with the test that plays it.
    #[derive(Clone, Default)]
    struct FakePeer(Rc<RefCell<Wire>>);

    #[derive(Default)]
    struct Wire {
        lines: Vec<Value>,
        closed: bool,
    }

    impl Peer for FakePeer {
        fn send(&mut self, line: &str) -> io::Result<()> {
            let line = serde_json::from_str(line).expect("the daemon writes JSON lines");
            self.0.borrow_mut().lines.push(line);
            Ok(())
        }

        fn close(&mut self) {
            self.0.borrow_mut().closed = true;
        }
    }

    impl FakePeer {
        fn lines(&self) -> Vec<Value> {
            self.0.borrow().lines.clone()
        }

        fn closed(&self) -> bool {
            self.0.borrow().closed
        }
    }

    type TestServer = Server<FakeHost, SqliteStore, FakePeer>;

    fn server() -> TestServer {
        Server::new(
            Daemon::new(FakeHost::default()),
            SqliteStore::in_memory().expect("an in-memory database opens"),
        )
    }

    /// A client on connection `n`.
    fn open(server: &mut TestServer, n: u64) -> FakePeer {
        let peer = FakePeer::default();
        server.handle(Event::Opened(ConnectionId(n), peer.clone()));
        peer
    }

    fn say(server: &mut TestServer, n: u64, line: Value) {
        server.handle(Event::Line(ConnectionId(n), line.to_string()));
    }

    /// The pi of actor `n` saying hello on connection `connection`, as `name`.
    fn pi(server: &mut TestServer, connection: u64, n: u128, name: &str) -> FakePeer {
        let peer = open(server, connection);
        say(
            server,
            connection,
            json!({"pi": {
                "actor": id(n),
                "name": name,
                "session": format!("/sessions/{n}.jsonl"),
                "cwd": "/repo",
                "pane": format!("rex:block:{n}"),
            }}),
        );
        peer
    }

    fn status(server: &TestServer, n: u128) -> Option<Status> {
        server
            .daemon
            .state()
            .actors()
            .find(|found| *found.id() == id(n))
            .map(|found| found.status().clone())
    }

    #[test]
    fn a_hello_registers_the_pi_and_tells_it_its_supervision() {
        let mut server = server();

        let orc = pi(&mut server, 1, 1, "orc");

        assert_eq!(orc.lines(), [json!({"supervision": "free"})]);
        assert_eq!(status(&server, 1), Some(Status::Idle));
    }

    #[test]
    fn a_pis_command_gets_its_response_on_its_connection() {
        let mut server = server();
        let orc = pi(&mut server, 1, 1, "orc");

        say(&mut server, 1, json!({"command": {"peek": "nobody"}}));

        assert_eq!(
            orc.lines().last(),
            Some(&json!({"response": {"refused": "no actor is named \"nobody\""}}))
        );
        assert!(!orc.closed());
    }

    #[test]
    fn a_bare_list_from_an_extension_older_than_its_filters_lists_every_actor() {
        let mut server = server();
        let orc = pi(&mut server, 1, 1, "orc");

        say(&mut server, 1, json!({"command": "list"}));

        let response = orc.lines().last().cloned().expect("the pi got a response");
        assert_eq!(response["response"]["actors"][0]["name"], json!("orc"));
        assert!(!orc.closed());
    }

    #[test]
    fn a_user_command_gets_one_response_then_its_connection_closes() {
        let cases = [
            (json!({"command": {"list": {}}}), json!({"actors": []})),
            (json!({"command": "list"}), json!({"actors": []})),
            (
                json!({"command": {"close": "nobody"}}),
                json!({"refused": "no actor is named \"nobody\""}),
            ),
            (
                json!({"command": {"forget": "nobody"}}),
                json!({"refused": "no actor is named \"nobody\""}),
            ),
        ];

        for (command, expected) in cases {
            let mut server = server();
            let user = open(&mut server, 1);

            say(&mut server, 1, command.clone());

            assert_eq!(
                (&command, user.lines(), user.closed()),
                (&command, vec![expected], true)
            );
        }
    }

    #[test]
    fn a_pi_that_starts_a_run_marks_its_actor_running() {
        let mut server = server();
        pi(&mut server, 1, 1, "orc");

        say(&mut server, 1, json!("started"));

        assert_eq!(status(&server, 1), Some(Status::Running));
    }

    #[test]
    fn a_pis_dropped_connection_marks_its_actor_exited() {
        let mut server = server();
        pi(&mut server, 1, 1, "orc");

        server.handle(Event::Closed(ConnectionId(1)));

        let exit = Exit {
            code: None,
            tail: Vec::new(),
        };
        assert_eq!(status(&server, 1), Some(Status::Dead(exit)));
    }

    #[test]
    fn an_old_connection_closing_leaves_a_pi_that_said_hello_again_alone() {
        let mut server = server();
        pi(&mut server, 1, 1, "orc");
        pi(&mut server, 2, 1, "orc");

        server.handle(Event::Closed(ConnectionId(1)));

        assert_eq!(status(&server, 1), Some(Status::Idle));
    }

    #[test]
    fn a_pi_that_said_hello_twice_exits_once_whichever_connection_closes_first() {
        let exit = Status::Dead(Exit {
            code: None,
            tail: Vec::new(),
        });
        let cases = [
            ("the old one first", [1, 2], (Status::Idle, 0)),
            ("the newer one first", [2, 1], (exit.clone(), 1)),
        ];

        for (case, closing, after_first) in cases {
            let mut server = server();
            let orc = pi(&mut server, 0, 1000, "orc");
            let spawn = Spawn {
                name: name("goblin"),
                context: Context::Fresh,
                folder: Folder::Borrow(PathBuf::from("/repo")),
                model: None,
                task: Outgoing {
                    id: MessageId::new("task"),
                    text: "do it".to_owned(),
                    when_busy: WhenBusy::Steer,
                },
            };
            let command = ActorCommand::Spawn {
                spawn,
                caps: Caps::default(),
            };
            server
                .daemon
                .from_actor(&id(1000), command)
                .expect("the orc spawns a goblin");
            pi(&mut server, 1, 1, "goblin");
            pi(&mut server, 2, 1, "goblin");
            let observed = |server: &TestServer| {
                let downs = orc
                    .lines()
                    .iter()
                    .filter(|line| line.to_string().contains(r#""down":"#))
                    .count();
                (status(server, 1).expect("the goblin is registered"), downs)
            };

            server.handle(Event::Closed(ConnectionId(closing[0])));
            let first = observed(&server);
            server.handle(Event::Closed(ConnectionId(closing[1])));

            assert_eq!(
                (case, first, observed(&server)),
                (case, after_first, (exit.clone(), 1))
            );
        }
    }

    #[test]
    fn every_line_is_saved() {
        let mut server = server();

        pi(&mut server, 1, 1, "orc");
        let after_hello = server.daemon.state().clone();
        let saved_after_hello = server.store.load().expect("the store loads");
        server.handle(Event::Closed(ConnectionId(1)));
        let saved_after_close = server.store.load().expect("the store loads");

        assert_eq!(saved_after_hello, after_hello);
        assert_eq!(saved_after_close, *server.daemon.state());
        assert_ne!(saved_after_hello, saved_after_close);
    }

    #[test]
    fn a_pushed_line_reaches_its_recipients_connection_only() {
        let mut server = server();
        let sender = pi(&mut server, 1, 1, "sender");
        let recipient = pi(&mut server, 2, 2, "recipient");
        let bystander = pi(&mut server, 3, 3, "bystander");

        say(
            &mut server,
            1,
            json!({"command": {"send": {"to": "recipient", "message": {"id": "m1", "text": "hi", "when_busy": "steer"}}}}),
        );

        let delivered = recipient.lines()[1]["deliver"].clone();
        assert_eq!(
            (&delivered["id"], &delivered["body"]),
            (
                &json!("m1"),
                &json!({"request": {"text": "hi", "when_busy": "steer"}})
            )
        );
        assert_eq!(sender.lines().last(), Some(&json!({"response": "done"})));
        assert_eq!(bystander.lines(), [json!({"supervision": "free"})]);
    }

    #[test]
    fn a_line_that_does_not_parse_closes_its_connection_unanswered() {
        let cases = [
            ("garbage", false, "not json".to_owned()),
            (
                "a pi line before hello",
                false,
                json!({"accepted": "m1"}).to_string(),
            ),
            (
                "a hello after hello",
                true,
                json!({"pi": {"actor": id(1)}}).to_string(),
            ),
        ];

        for (case, said_hello, line) in cases {
            let mut server = server();
            let client = if said_hello {
                pi(&mut server, 1, 1, "orc")
            } else {
                open(&mut server, 1)
            };
            let before = client.lines().len();

            server.handle(Event::Line(ConnectionId(1), line));

            assert_eq!(
                (case, client.lines().len(), client.closed()),
                (case, before, true)
            );
        }
    }

    #[test]
    fn a_golem_is_ticked_when_the_clock_reaches_it_and_the_daemon_wakes_for_it_in_time() {
        let mut server = server();
        pi(&mut server, 1, 1000, "orc");
        say(
            &mut server,
            1,
            json!({"command": {"golem": {"name": "watch", "task": "check the build", "model": "anthropic/claude-haiku-5-5"}}}),
        );
        let watch = pi(&mut server, 2, 2, "watch");
        let prompts = |watch: &FakePeer| {
            watch
                .lines()
                .iter()
                .filter(|line| line["deliver"]["body"]["input"]["text"] == json!("check the build"))
                .count()
        };
        let far = server.until_wake();
        for message in watch
            .lines()
            .iter()
            .filter_map(|line| line["deliver"]["id"].as_str().map(str::to_owned))
        {
            say(&mut server, 2, json!({"accepted": message}));
            say(&mut server, 2, json!({"consumed": message}));
        }

        server.daemon.host_mut().advance(Duration::from_secs(299));
        server.wake();
        let (near, before) = (server.until_wake(), prompts(&watch));
        server.daemon.host_mut().advance(Duration::from_secs(1));
        server.wake();

        assert_eq!(
            (far, near, before, prompts(&watch)),
            (IDLE, Duration::from_secs(1), 1, 2)
        );
        assert_eq!(
            server.store.load().expect("the store loads"),
            *server.daemon.state()
        );
    }

    #[test]
    fn a_server_with_no_golem_sleeps_for_the_idle_wait() {
        assert_eq!(server().until_wake(), IDLE);
    }
}
