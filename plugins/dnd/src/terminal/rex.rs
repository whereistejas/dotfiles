//! [`Terminals`] in Rex blocks, through the `rex` CLI. A pane is `rex:<block id>`.
//!
//! Every actor's window sits in its root's Rex session. A root opens in a new session labelled
//! with its name; a goblin opens as a new window in its parent's session, without taking focus.
//! An adopt or a free moves the window to its new root's session with [`Terminals::rehome`].
//! Rex keeps a session that has lost its last window, so stopping or moving a window ends the
//! session it leaves empty.
//!
//! ```text
//!   session "orc" ─┬─ window: orc's pi
//!                  ├─ window: goblin's pi
//!                  └─ window: goblin's goblin's pi
//!   session "root" ── window: root's pi
//! ```
//!
//! pi runs directly (`--shell=none`), so its pane closes when it exits, and Rex's own session
//! resume brings it back after Rex restarts. Commands name a block's session by the block's full
//! id (`-s <block>`), so they reach blocks in any session.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::actor::{Name, Pane};
use crate::host::{HostError, Launch};

use super::Terminals;

const ADAPTER: &str = "rex";

pub struct RexTerminals {
    /// The `rex` binary.
    rex: PathBuf,
}

impl RexTerminals {
    pub fn new(rex: PathBuf) -> Self {
        Self { rex }
    }
}

impl Terminals for RexTerminals {
    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError> {
        todo!()
    }

    fn stop(&mut self, pane: &Pane) -> Result<(), HostError> {
        todo!()
    }

    fn alive(&self, pane: &Pane) -> Result<bool, HostError> {
        todo!()
    }

    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        todo!()
    }
}

impl RexTerminals {
    /// Runs `rex` and returns what it printed.
    fn rex<S: Into<OsString>>(&self, args: impl IntoIterator<Item = S>) -> Result<Vec<u8>, Failure> {
        let output = Command::new(&self.rex)
            .args(args.into_iter().map(Into::into))
            .output()
            .map_err(Failure::Spawn)?;

        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            return Err(Failure::Said(said.trim().to_owned()));
        }
        Ok(output.stdout)
    }
}

/// How running `rex` fails.
enum Failure {
    /// It didn't start.
    Spawn(io::Error),
    /// It refused, saying why.
    Said(String),
}

impl From<Failure> for HostError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Spawn(error) => HostError(format!("rex didn't run: {error}")),
            Failure::Said(said) => HostError(format!("rex failed: {said}")),
        }
    }
}

/// Where a block sits.
#[derive(Debug, PartialEq, Eq)]
struct Placed {
    session: String,
    window: String,
}

/// The arguments to `rex` that launch pi in a new window of `session`, which a block's full id
/// names too.
fn run_args(launch: &Launch, session: &str) -> Vec<OsString> {
    todo!()
}

/// The arguments to `rex` that make an empty session labelled with an actor's name.
fn create_args(name: &Name) -> Vec<OsString> {
    todo!()
}

/// The arguments to `rex` that move a window to another session.
fn transfer_args(from: &Placed, to: &str) -> Vec<OsString> {
    todo!()
}

#[derive(Deserialize)]
struct Made {
    block_ids: Vec<String>,
}

/// The pane `rex run --json` reports it made.
fn launched(stdout: &[u8]) -> Result<Pane, HostError> {
    let made: Made = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex run printed no blocks: {error}")))?;
    let block = made
        .block_ids
        .into_iter()
        .next()
        .ok_or_else(|| HostError("rex run made no block".to_owned()))?;

    format!("{ADAPTER}:{block}")
        .parse()
        .map_err(|error| HostError(format!("rex made an unusable block {block:?}: {error}")))
}

/// The session `session.create` reports it made.
fn created(stdout: &[u8]) -> Result<String, HostError> {
    todo!()
}

/// Where `rex block inspect --json` reports the block sits.
fn inspected(stdout: &[u8]) -> Result<Placed, HostError> {
    todo!()
}

/// Whether `rex session inspect --json` reports a session without windows.
fn windowless(stdout: &[u8]) -> Result<bool, HostError> {
    todo!()
}

/// What `rex block call process` reports; only whether these are set matters.
#[derive(Deserialize)]
struct Process {
    last_exit: Option<IgnoredAny>,
    child: Option<IgnoredAny>,
}

/// Whether `rex block call process` reports the program still running.
fn running(stdout: &[u8]) -> Result<bool, HostError> {
    let process: Process = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex reported no process: {error}")))?;
    Ok(process.last_exit.is_none() && process.child.is_some())
}

/// Whether `rex` refused because the block it acts on no longer exists.
fn gone(said: &str) -> bool {
    todo!()
}

/// The block a pane names, if this adapter wrote it.
fn block(pane: &Pane) -> Result<&str, HostError> {
    match pane.adapter() {
        ADAPTER => Ok(pane.handle()),
        other => Err(HostError(format!(
            "the rex adapter can't act on a {other} pane"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use uuid::Uuid;

    use crate::actor::{ActorId, Pane, SessionFile};
    use crate::host::{HostError, Launch};

    use super::{
        Placed, block, create_args, created, gone, inspected, launched, run_args, running,
        transfer_args, windowless,
    };

    const BLOCK: &str = "block:01a22267-84c1-7b62-a8a6-5354b73be333";
    const WINDOW: &str = "window:01a22267-84fc-7a44-a7e5-cc573a0f1ad2";
    const SESSION: &str = "session:01a22312-76e4-7d79-a391-835bd7e7a7fa";
    const OTHER_SESSION: &str = "session:01a22314-f618-7839-93c9-892dbf4cfcef";

    fn pane(text: &str) -> Pane {
        text.parse()
            .expect("test panes name an adapter and a handle")
    }

    fn launch(model: Option<&str>) -> Launch {
        Launch {
            actor: ActorId::from(Uuid::from_u128(1)),
            name: "goblin".parse().expect("no whitespace"),
            session: SessionFile::try_from(PathBuf::from("/sessions/g.jsonl"))
                .expect("an absolute .jsonl path"),
            cwd: PathBuf::from("/code/repo-goblin"),
            model: model.map(|model| model.parse().expect("a provider/id model")),
            near: None,
        }
    }

    fn args(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_launch_runs_pi_on_its_session_in_a_background_window_of_the_session_given() {
        let base = [
            "run",
            "--json",
            "--shell=none",
            "--focus=false",
            "--label",
            "goblin",
            "-c",
            "/code/repo-goblin",
            "-s",
        ];
        let pi = ["--", "pi", "--session", "/sessions/g.jsonl"];

        let cases = [
            (
                "a root's own session",
                launch(None),
                SESSION,
                args(&[&base[..], &[SESSION], &pi[..]].concat()),
            ),
            (
                "the session of the parent's block",
                launch(None),
                BLOCK,
                args(&[&base[..], &[BLOCK], &pi[..]].concat()),
            ),
            (
                "a model",
                launch(Some("anthropic/claude-opus:high")),
                SESSION,
                args(
                    &[
                        &base[..],
                        &[SESSION],
                        &pi[..],
                        &["--model", "anthropic/claude-opus:high"],
                    ]
                    .concat(),
                ),
            ),
        ];

        for (case, launch, session, expected) in cases {
            assert_eq!((case, run_args(&launch, session)), (case, expected));
        }
    }

    #[test]
    fn a_launch_names_its_pane_by_the_block_rex_made() {
        let made = format!(r#"{{"block_ids":["{BLOCK}"],"window_id":"{WINDOW}"}}"#);

        let cases = [
            (
                "a new block",
                made.into_bytes(),
                Ok(pane(&format!("rex:{BLOCK}"))),
            ),
            ("no block", br#"{"block_ids":[]}"#.to_vec(), Err(())),
            ("not json", b"Error: no session".to_vec(), Err(())),
        ];

        for (case, stdout, expected) in cases {
            assert_eq!((case, launched(&stdout).map_err(|_| ())), (case, expected));
        }
    }

    #[test]
    fn a_new_session_is_labelled_with_the_actors_name() {
        let name = "goblin".parse().expect("no whitespace");

        assert_eq!(
            create_args(&name),
            args(&["api", "call", "session.create", r#"{"label":"goblin"}"#])
        );
    }

    #[test]
    fn a_new_session_is_named_by_the_id_rex_made() {
        let made = format!(r#"{{"session_id":"{SESSION}"}}"#);

        let cases = [
            ("a new session", made.into_bytes(), Ok(SESSION.to_owned())),
            ("not json", b"Error: too many sessions".to_vec(), Err(())),
        ];

        for (case, stdout, expected) in cases {
            assert_eq!((case, created(&stdout).map_err(|_| ())), (case, expected));
        }
    }

    #[test]
    fn a_block_sits_in_the_window_and_session_rex_inspects() {
        let placed = format!(
            r#"{{"session_id":"{SESSION}","block":{{"block_id":"{BLOCK}","label":"goblin","placement":"placed","window_id":"{WINDOW}"}},"api":{{}}}}"#
        );
        let detached = format!(
            r#"{{"session_id":"{SESSION}","block":{{"block_id":"{BLOCK}","placement":"detached"}}}}"#
        );

        let cases = [
            (
                "placed",
                placed,
                Ok(Placed {
                    session: SESSION.to_owned(),
                    window: WINDOW.to_owned(),
                }),
            ),
            ("detached", detached, Err(())),
            ("not json", "Error: no such block".to_owned(), Err(())),
        ];

        for (case, stdout, expected) in cases {
            assert_eq!(
                (case, inspected(stdout.as_bytes()).map_err(|_| ())),
                (case, expected)
            );
        }
    }

    #[test]
    fn a_rehome_moves_the_window_from_its_session_to_the_new_one() {
        let from = Placed {
            session: SESSION.to_owned(),
            window: WINDOW.to_owned(),
        };

        assert_eq!(
            transfer_args(&from, OTHER_SESSION),
            args(&[
                "api",
                "call",
                "-s",
                SESSION,
                "session.transfer_window",
                &format!(r#"{{"to_session_id":"{OTHER_SESSION}","window_id":"{WINDOW}"}}"#),
            ])
        );
    }

    #[test]
    fn a_session_is_empty_without_windows() {
        let one = format!(r#"{{"session_id":"{SESSION}","windows":[{{"window_id":"{WINDOW}"}}]}}"#);
        let none = format!(r#"{{"session_id":"{SESSION}","windows":null}}"#);
        let no_list = format!(r#"{{"session_id":"{SESSION}","windows":[]}}"#);

        let cases = [
            ("a window", one, Ok(false)),
            ("null windows", none, Ok(true)),
            ("no windows", no_list, Ok(true)),
            ("not json", "Error: no such session".to_owned(), Err(())),
        ];

        for (case, stdout, expected) in cases {
            assert_eq!(
                (case, windowless(stdout.as_bytes()).map_err(|_| ())),
                (case, expected)
            );
        }
    }

    #[test]
    fn a_pane_is_alive_while_its_program_runs() {
        let runs = r#"{"last_exit":null,"child":{"pid":34109,"name":"login"},"foreground":{"pid":34162,"name":"node","argv0":"pi"}}"#;
        let exited = r#"{"last_exit":{"code":0},"child":null,"foreground":null}"#;

        let cases = [
            ("running", runs, Ok(true)),
            ("exited", exited, Ok(false)),
            ("not json", "Error: no such block", Err(())),
        ];

        for (case, stdout, expected) in cases {
            assert_eq!(
                (case, running(stdout.as_bytes()).map_err(|_| ())),
                (case, expected)
            );
        }
    }

    #[test]
    fn only_a_block_rex_cannot_find_is_gone() {
        let cases = [
            (
                "a closed block",
                format!(
                    r#"Error: block target "{BLOCK}" not found: session scope: no open block has ID "{BLOCK}""#
                ),
                true,
            ),
            (
                "a block of a killed session",
                format!(
                    r#"Error: block target "{BLOCK}" not found: session scope: session "{SESSION}" not found"#
                ),
                true,
            ),
            (
                "a missing session",
                format!(r#"Error: session target "{SESSION}" not found"#),
                false,
            ),
            (
                "no server",
                "Error: dial unix /tmp/rex.sock: connect: connection refused".to_owned(),
                false,
            ),
        ];

        for (case, said, expected) in cases {
            assert_eq!((case, gone(&said)), (case, expected));
        }
    }

    #[test]
    fn the_rex_adapter_refuses_another_adapters_pane() {
        let cases = [
            ("its own", pane(&format!("rex:{BLOCK}")), Ok(BLOCK)),
            ("nvim's", pane("nvim:/run/orc.pipe"), Err(())),
        ];

        for (case, pane, expected) in cases {
            assert_eq!(
                (case, block(&pane).map_err(|_: HostError| ())),
                (case, expected)
            );
        }
    }
}
