//! [`Terminals`] in Rex blocks, through the `rex` CLI. A [`Pane`] is the block pi runs in.
//!
//! Every actor's window sits in its root's Rex session. A root opens in a new session labelled
//! with its name; a goblin opens as a new window in its parent's session, without taking focus.
//! An adopt or a free moves the window to its new root's session with [`Terminals::rehome`].
//! A window has no label, so its tab shows the title pi sets.
//! Rex keeps a session that has lost its last window, so stopping or moving a window ends the
//! session it leaves empty.
//!
//! ```text
//!   session "orc" ─┬─ tab: orc's pi
//!                  ├─ tab: goblin's pi
//!                  └─ tab: goblin's goblin's pi
//!   session "root" ── tab: root's pi
//! ```
//!
//! pi runs directly (`--shell=none`), so its pane closes when it exits, and Rex's own session
//! resume brings it back after Rex restarts. Rex has no flag for the environment and gives a pane
//! the Rex server's own, so pi runs under `env` with the variables the daemon passes on: its socket,
//! so pi connects to the daemon that launched it, and the settings pi needs to reach its API. Commands name a block's session by the block's full
//! id (`-s <block>`), so they reach blocks in any session.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use crate::actor::{Name, Pane};
use crate::host::{Failure, HostError, Launch, output};

use super::Terminals;

pub struct RexTerminals {
    /// The `rex` binary.
    rex: PathBuf,
    /// The variables set for every pi it launches, in order.
    env: Vec<(OsString, OsString)>,
}

impl RexTerminals {
    pub fn new(rex: PathBuf, env: Vec<(OsString, OsString)>) -> Self {
        Self { rex, env }
    }
}

impl Terminals for RexTerminals {
    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError> {
        if let Some(near) = &launch.near {
            return launched(&self.rex(run_args(launch, near.block(), &self.env))?);
        }

        let session = self.new_session(&launch.name)?;
        let made = self
            .rex(run_args(launch, &session, &self.env))
            .map_err(HostError::from)
            .and_then(|stdout| launched(&stdout));
        if made.is_err() {
            self.end_if_empty(&session)?;
        }
        made
    }

    fn stop(&mut self, pane: &Pane) -> Result<(), HostError> {
        let block = pane.block();
        let stdout = match self.rex(["block", "inspect", "-s", block, block, "--json"]) {
            Ok(stdout) => stdout,
            Err(Failure::Said(_, said)) if gone(&said) => return Ok(()),
            Err(failure) => return Err(failure.into()),
        };
        let placed = inspected(&stdout)?;

        self.rex(["block", "close", "-s", block, block])?;
        self.end_if_empty(&placed.session)
    }

    fn alive(&self, pane: &Pane) -> Result<bool, HostError> {
        let block = pane.block();
        match self.rex(["block", "call", "-s", block, "-b", block, "process"]) {
            Ok(stdout) => running(&stdout),
            Err(Failure::Said(_, said)) if gone(&said) => Ok(false),
            Err(failure) => Err(failure.into()),
        }
    }

    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        let from = self.placed(pane.block())?;
        let to = match near {
            Some(near) => self.placed(near.block())?.session,
            None => self.new_session(name)?,
        };
        if to != from.session {
            let moved = self.rex(transfer_args(&from, &to));
            self.end_if_empty(&from.session)?;
            self.end_if_empty(&to)?;
            moved?;
        }
        Ok(())
    }
}

impl RexTerminals {
    /// Runs `rex` and returns what it printed.
    fn rex<S: Into<OsString>>(
        &self,
        args: impl IntoIterator<Item = S>,
    ) -> Result<Vec<u8>, Failure> {
        output(Command::new(&self.rex).args(args.into_iter().map(Into::into)))
    }

    fn placed(&self, block: &str) -> Result<Placed, HostError> {
        inspected(&self.rex(["block", "inspect", "-s", block, block, "--json"])?)
    }

    fn new_session(&self, name: &Name) -> Result<String, HostError> {
        created(&self.rex(create_args(name))?)
    }

    /// Ends the session if it has no windows left, since Rex keeps it.
    fn end_if_empty(&self, session: &str) -> Result<(), HostError> {
        if windowless(&self.rex(["session", "inspect", session, "--json"])?)? {
            self.rex(["kill", session])?;
        }
        Ok(())
    }
}

/// Where a block sits.
#[derive(Debug, PartialEq, Eq)]
struct Placed {
    session: String,
    window: String,
}

/// The arguments to `rex` that launch pi in a new, unlabelled window of `session`, which a block's
/// full id names too.
fn run_args(launch: &Launch, session: &str, env: &[(OsString, OsString)]) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["window", "new", "--json", "--shell=none", "--focus=false"]
        .map(OsString::from)
        .into();
    args.extend([OsString::from("-c"), launch.cwd.clone().into_os_string()]);
    args.extend(["-s", session].map(OsString::from));

    args.extend(["--", "env"].map(OsString::from));
    args.extend(env.iter().map(|(name, value)| {
        let mut variable = name.clone();
        variable.push("=");
        variable.push(value);
        variable
    }));
    args.extend(["pi", "--session"].map(OsString::from));
    args.push(PathBuf::from(launch.session.clone()).into_os_string());

    if let Some(model) = &launch.model {
        args.extend([OsString::from("--model"), OsString::from(model.to_string())]);
    }

    args
}

/// The arguments to `rex` that make an empty session labelled with an actor's name.
fn create_args(name: &Name) -> Vec<OsString> {
    let label = json!({ "label": name.to_string() }).to_string();
    ["api", "call", "session.create", &label]
        .map(OsString::from)
        .into()
}

/// The arguments to `rex` that move a window to another session.
fn transfer_args(from: &Placed, to: &str) -> Vec<OsString> {
    let transfer = json!({ "window_id": from.window, "to_session_id": to }).to_string();
    [
        "api",
        "call",
        "-s",
        &from.session,
        "session.transfer_window",
        &transfer,
    ]
    .map(OsString::from)
    .into()
}

#[derive(Deserialize)]
struct Made {
    block_ids: Vec<String>,
}

/// The pane `rex window new --json` reports it made.
fn launched(stdout: &[u8]) -> Result<Pane, HostError> {
    let made: Made = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex printed no blocks: {error}")))?;
    let block = made
        .block_ids
        .into_iter()
        .next()
        .ok_or_else(|| HostError("rex made no block".to_owned()))?;

    format!("rex:{block}")
        .parse()
        .map_err(|error| HostError(format!("rex made an unusable block {block:?}: {error}")))
}

#[derive(Deserialize)]
struct Created {
    session_id: String,
}

/// The session `session.create` reports it made.
fn created(stdout: &[u8]) -> Result<String, HostError> {
    let created: Created = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex made no session: {error}")))?;
    Ok(created.session_id)
}

#[derive(Deserialize)]
struct Inspected {
    session_id: String,
    block: InspectedBlock,
}

/// A detached block has no `window_id`.
#[derive(Deserialize)]
struct InspectedBlock {
    window_id: String,
}

/// Where `rex block inspect --json` reports the block sits.
fn inspected(stdout: &[u8]) -> Result<Placed, HostError> {
    let inspected: Inspected = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex placed the block in no window: {error}")))?;
    Ok(Placed {
        session: inspected.session_id,
        window: inspected.block.window_id,
    })
}

/// What `rex session inspect --json` reports; Rex writes `null` for no windows.
#[derive(Deserialize)]
struct View {
    windows: Option<Vec<IgnoredAny>>,
}

/// Whether `rex session inspect --json` reports a session without windows.
fn windowless(stdout: &[u8]) -> Result<bool, HostError> {
    let view: View = serde_json::from_slice(stdout)
        .map_err(|error| HostError(format!("rex reported no session: {error}")))?;
    Ok(view.windows.is_none_or(|windows| windows.is_empty()))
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
    said.starts_with("Error: block target ") && said.contains(" not found")
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::ffi::OsString;
    use std::path::PathBuf;

    use serde_json::Value;
    use uuid::Uuid;

    use crate::actor::{Pane, SessionFile};
    use crate::host::{Failure, Launch};
    use crate::terminal::Terminals;
    use crate::test_helpers::{id, pane};

    use super::{
        Placed, RexTerminals, create_args, created, gone, inspected, launched, run_args, running,
        transfer_args, windowless,
    };

    const BLOCK: &str = "block:01a22267-84c1-7b62-a8a6-5354b73be333";
    const WINDOW: &str = "window:01a22267-84fc-7a44-a7e5-cc573a0f1ad2";
    const SESSION: &str = "session:01a22312-76e4-7d79-a391-835bd7e7a7fa";
    const OTHER_SESSION: &str = "session:01a22314-f618-7839-93c9-892dbf4cfcef";

    fn launch(model: Option<&str>, near: Option<Pane>) -> Launch {
        Launch {
            actor: id(1),
            name: "goblin".parse().expect("no whitespace"),
            session: SessionFile::try_from(PathBuf::from("/sessions/g.jsonl"))
                .expect("an absolute .jsonl path"),
            cwd: PathBuf::from("/code/repo-goblin"),
            model: model.map(|model| model.parse().expect("a provider/id model")),
            near,
        }
    }

    fn args(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_launch_runs_pi_on_its_session_and_environment_in_a_background_unlabelled_window() {
        let window = [
            "window",
            "new",
            "--json",
            "--shell=none",
            "--focus=false",
            "-c",
            "/code/repo-goblin",
            "-s",
        ];
        let socket = [("DND_SOCKET", "/state/dnd.sock")];
        let certificates = [
            ("DND_SOCKET", "/state/dnd.sock"),
            ("NODE_EXTRA_CA_CERTS", "/ca.pem"),
        ];
        let pi = ["pi", "--session", "/sessions/g.jsonl"];
        let near = || Some(pane(&format!("rex:{BLOCK}")));
        let line = |session: &str, env: &[&str], tail: &[&str]| {
            args(&[&window[..], &[session, "--", "env"], env, &pi[..], tail].concat())
        };

        let cases = [
            (
                "a root in its own session",
                launch(None, None),
                SESSION,
                &socket[..],
                line(SESSION, &["DND_SOCKET=/state/dnd.sock"], &[]),
            ),
            (
                "a goblin in the session of its parent's block",
                launch(None, near()),
                BLOCK,
                &socket[..],
                line(BLOCK, &["DND_SOCKET=/state/dnd.sock"], &[]),
            ),
            (
                "a model",
                launch(Some("anthropic/claude-opus:high"), None),
                SESSION,
                &socket[..],
                line(
                    SESSION,
                    &["DND_SOCKET=/state/dnd.sock"],
                    &["--model", "anthropic/claude-opus:high"],
                ),
            ),
            (
                "variables passed on, in order",
                launch(None, None),
                SESSION,
                &certificates[..],
                line(
                    SESSION,
                    &["DND_SOCKET=/state/dnd.sock", "NODE_EXTRA_CA_CERTS=/ca.pem"],
                    &[],
                ),
            ),
        ];

        for (case, launch, session, env, expected) in cases {
            let env: Vec<(OsString, OsString)> = env
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                .collect();
            assert_eq!((case, run_args(&launch, session, &env)), (case, expected));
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

    /// Rex as the daemon runs it: `$DND_REX`, else `rex` on `PATH`.
    fn real_rex() -> RexTerminals {
        let rex = env::var_os("DND_REX").map_or_else(|| PathBuf::from("rex"), PathBuf::from);
        RexTerminals::new(rex, Vec::new())
    }

    fn real_json(rex: &RexTerminals, args: &[&str]) -> Value {
        let stdout = match rex.rex(args.iter().copied()) {
            Ok(stdout) => stdout,
            Err(Failure::Spawn(program, error)) => {
                panic!("{program} isn't on PATH, set DND_REX: {error}")
            }
            Err(Failure::Said(_, said)) => panic!("rex {args:?} failed: {said}"),
        };
        serde_json::from_slice(&stdout).expect("rex prints JSON")
    }

    #[test]
    #[ignore = "contract test: reads the running Rex server"]
    fn the_real_rex_reports_each_session_and_block_as_the_parsers_read_them() {
        let rex = real_rex();
        let listed = real_json(&rex, &["session", "ls", "--json"]);
        let sessions = listed["sessions"].as_array().expect("rex lists sessions");

        let mut blocks = 0;
        for session in sessions {
            let session = session["session_id"].as_str().expect("a session has an id");
            let stdout = rex
                .rex(["session", "inspect", session, "--json"])
                .unwrap_or_else(|_| panic!("rex inspects the session it lists"));
            let view: Value = serde_json::from_slice(&stdout).expect("rex prints JSON");
            let windows = view["windows"].as_array().map_or(&[][..], Vec::as_slice);
            assert_eq!(
                (session, windowless(&stdout).ok()),
                (session, Some(windows.is_empty()))
            );

            let Some(window) = windows.first() else {
                continue;
            };
            let block = window["layers"][0]["blocks"][0]["block_id"]
                .as_str()
                .expect("a window shows a block");
            let placed = rex.placed(block).expect("rex inspects a block it lists");
            assert_eq!(
                (placed.session.as_str(), placed.window.as_str()),
                (
                    session,
                    window["window_id"].as_str().expect("a window has an id")
                )
            );
            assert!(rex.alive(&pane(&format!("rex:{block}"))).is_ok());
            blocks += 1;
        }
        assert_ne!(blocks, 0, "no Rex session has a block to inspect");
    }

    #[test]
    #[ignore = "contract test: reads the running Rex server"]
    fn the_real_rex_says_a_block_it_has_not_got_is_gone_and_a_session_is_not() {
        let mut rex = real_rex();
        let block = format!("block:{}", Uuid::now_v7());
        let session = format!("session:{}", Uuid::now_v7());
        let said = |args: &[&str]| match rex.rex(args.iter().copied()) {
            Err(Failure::Said(_, said)) => said,
            Err(Failure::Spawn(program, error)) => {
                panic!("{program} isn't on PATH, set DND_REX: {error}")
            }
            Ok(stdout) => panic!("rex {args:?} printed {}", String::from_utf8_lossy(&stdout)),
        };
        let cases = [
            (
                "a block",
                said(&["block", "inspect", "-s", &block, &block, "--json"]),
                true,
            ),
            (
                "a block's process",
                said(&["block", "call", "-s", &block, "-b", &block, "process"]),
                true,
            ),
            (
                "a session",
                said(&["session", "inspect", &session, "--json"]),
                false,
            ),
        ];

        for (case, said, expected) in cases {
            assert_eq!((case, gone(&said)), (case, expected), "{said}");
        }

        let ghost = pane(&format!("rex:{block}"));
        assert_eq!(rex.alive(&ghost).map_err(|error| error.0), Ok(false));
        assert_eq!(rex.stop(&ghost).map_err(|error| error.0), Ok(()));
    }
}
