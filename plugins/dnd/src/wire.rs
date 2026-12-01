//! The lines on `dnd.sock`.
//!
//! The lines on a connection are JSON. The first is an [`Opening`]. A client sends one command for
//! the user as [`Opening::Command`] and reads one [`Response`]. A pi says [`Opening::Pi`] and keeps
//! the connection open: it sends [`PiLine`]s, and the daemon pushes [`DaemonLine`]s, delivering
//! messages and changes to its supervision. A pi's commands come from the actor that said hello,
//! so an actor can't pass itself off as the user or another actor.
//!
//! ```text
//!  pi                           daemon
//!   ── Opening::Pi(Hello) ──────▶
//!   ◀──────────── Deliver(env) ──
//!   ── Accepted(id) ────────────▶   pi took it into the conversation
//!   ── Started ─────────────────▶   pi runs, on it or anything else
//!   ── Consumed(id) ────────────▶   the model saw it
//!   ── Settled(outcome) ────────▶   daemon sends the report and owed replies
//!   ◀──── Supervision(Free) ─────   after `free`: lift the policy
//! ```

use std::path::PathBuf;

use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::actor::{Actor, ActorId, Name, Pane, SessionFile, Supervision};
use crate::command::{ActorCommand, UserCommand};
use crate::host::process::Pid;
use crate::message::{Envelope, MessageId, Outcome};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    Pi(Hello),
    Command(#[serde(deserialize_with = "command")] UserCommand),
}

/// Who a pi is. A pi that `dnd` didn't start registers as a free actor in a borrowed folder.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Hello {
    pub actor: ActorId,
    /// The session's name in pi, which the extension sets if the user didn't.
    pub name: Name,
    pub session: SessionFile,
    pub cwd: PathBuf,
    pub pane: Pane,
    /// pi's process, so the daemon finds what runs under it. An older extension doesn't say.
    #[serde(default)]
    pub pid: Option<Pid>,
}

/// Every later line from a pi.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PiLine {
    /// pi started a run, on a message the daemon delivered or not, and again on every connect while
    /// it runs. The run lasts until it's [`Settled`](PiLine::Settled).
    Started,
    Accepted(MessageId),
    Consumed(MessageId),
    Settled(Outcome),
    Command(#[serde(deserialize_with = "command")] ActorCommand),
}

/// A command, with the bare `"list"` an extension older than `list`'s filters sends taken as
/// `list` with none.
fn command<'de, D: Deserializer<'de>, C: DeserializeOwned>(deserializer: D) -> Result<C, D::Error> {
    let value = match Value::deserialize(deserializer)? {
        Value::String(bare) if bare == "list" => json!({ "list": {} }),
        value => value,
    };
    C::deserialize(value).map_err(D::Error::custom)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonLine {
    Deliver(Envelope),
    /// On connect, and whenever the actor's parent or effective caps change. The caps are the
    /// effective ones; the policy hook follows them from the next tool call. A golem is told its
    /// maker, model and timeout, with the rest of its [`Golem`](crate::golem::Golem).
    Supervision(Supervision),
    /// On connect, when another actor already had the name the pi asked for. pi takes it as its
    /// session name.
    Renamed(Name),
    Response(Response),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Done,
    Spawned(ActorId),
    Actors(Vec<Listed>),
    /// A compact view of an actor's progress, for `peek`.
    Progress(String),
    Refused(String),
}

/// An actor as `list` shows it: its fields, and how many processes its pi started that still
/// run, as far as [`Snapshot::of`](crate::host::process::Snapshot::of) finds them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub actor: Actor,
    pub processes: usize,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use uuid::Uuid;

    use crate::actor::{ActorId, SessionFile};
    use crate::command::{ActorCommand, Target};
    use crate::host::process::Pid;
    use crate::message::{MessageId, Outgoing, WhenBusy};

    use super::{Hello, Opening, PiLine};

    const UUID: &str = "01a20d51-6ee6-715e-835b-c0883aedcaee";

    #[test]
    fn a_pi_opens_with_hello_then_sends_commands() {
        let hello = format!(
            r#"{{"pi":{{"actor":"{UUID}","name":"orc","session":"/sessions/orc.jsonl","cwd":"/repo","pane":"rex:block:01a2","pid":4242}}}}"#
        );
        let send = r#"{"command":{"send":{"to":"goblin-75","message":{"id":"m1","text":"skip the tests","when_busy":"steer"}}}}"#;

        let expected_hello = Opening::Pi(Hello {
            actor: ActorId::from(Uuid::parse_str(UUID).expect("a valid uuid")),
            name: "orc".parse().expect("a valid name"),
            session: SessionFile::try_from(PathBuf::from("/sessions/orc.jsonl"))
                .expect("an absolute .jsonl path"),
            cwd: PathBuf::from("/repo"),
            pane: "rex:block:01a2".parse().expect("a pane is a Rex block"),
            pid: Some(Pid::from(4242)),
        });
        let expected_send = PiLine::Command(ActorCommand::Send {
            to: Target::Name("goblin-75".parse().expect("a valid name")),
            message: Outgoing {
                id: MessageId::new("m1"),
                text: "skip the tests".to_owned(),
                when_busy: WhenBusy::Steer,
            },
        });

        assert_eq!(
            serde_json::from_str::<Opening>(&hello).expect("hello parses"),
            expected_hello
        );
        assert_eq!(
            serde_json::from_str::<PiLine>(send).expect("send parses"),
            expected_send
        );
    }

    #[test]
    fn a_line_with_a_value_that_does_not_parse_is_refused() {
        let cases = [
            ("can't contain whitespace", r#"{"command":{"close":"two words"}}"#.to_owned()),
            ("isn't an absolute path", format!(r#"{{"pi":{{"actor":"{UUID}","name":"orc","session":"sessions/orc.jsonl","cwd":"/repo","pane":"rex:block:01a2"}}}}"#)),
            ("isn't a Rex block", format!(r#"{{"pi":{{"actor":"{UUID}","name":"orc","session":"/sessions/orc.jsonl","cwd":"/repo","pane":"nvim:/run/orc.pipe"}}}}"#)),
            ("UUID parsing failed", r#"{"pi":{"actor":"orc","name":"orc","session":"/s.jsonl","cwd":"/repo","pane":"rex:block:01a2"}}"#.to_owned()),
            ("needs a provider", r#"{"command":{"start":{"name":"g","context":"fresh","folder":{"borrow":"/repo"},"model":"claude","task":{"id":"m0","text":"t","when_busy":"steer"}}}}"#.to_owned()),
            ("isn't a .jsonl file", format!(r#"{{"pi":{{"actor":"{UUID}","name":"orc","session":"/sessions/orc","cwd":"/repo","pane":"rex:block:01a2"}}}}"#)),
        ];

        for (reason, line) in cases {
            let error = serde_json::from_str::<Opening>(&line)
                .expect_err(reason)
                .to_string();
            assert!(error.contains(reason), "expected {reason:?}, got {error:?}");
        }
    }
}
