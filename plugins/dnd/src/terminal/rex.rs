//! [`Terminals`] in Rex blocks, through the `rex` CLI. A pane is `rex:<block id>`.
//!
//! Every actor's window sits in its root's Rex session. A root opens in a new session labelled
//! with its name; a goblin opens as a new window in its parent's session, without taking focus.
//! An adopt or a free moves the window to its new root's session with [`Terminals::rehome`].
//! A window's tab is labelled with the actor's name, marked `⚫` for a root and `🔴` for a goblin:
//! at launch, on rehome, and through [`Terminals::label`] for a pi dnd didn't launch.
//! Rex keeps a session that has lost its last window, so stopping or moving a window ends the
//! session it leaves empty.
//!
//! ```text
//!   session "orc" ─┬─ tab "⚫ orc": orc's pi
//!                  ├─ tab "🔴 goblin": goblin's pi
//!                  └─ tab "🔴 grandgoblin": goblin's goblin's pi
//!   session "root" ── tab "⚫ root": root's pi
//! ```
//!
//! pi runs directly (`--shell=none`), so its pane closes when it exits, and Rex's own session
//! resume brings it back after Rex restarts. Rex has no flag for the environment and gives a pane
//! the Rex server's own, so pi runs under `env` with the variables the daemon passes on: its socket,
//! so pi connects to the daemon that launched it, and the settings pi needs to reach its API. Commands name a block's session by the block's full
//! id (`-s <block>`), so they reach blocks in any session.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use crate::actor::{Name, Pane};
use crate::host::{HostError, Launch};

use super::Terminals;

const ADAPTER: &str = "rex";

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
        if let Some(near) = launch.near.as_ref().and_then(|near| block(near).ok()) {
            return launched(&self.rex(run_args(launch, near, &self.env))?);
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
        let block = block(pane)?;
        let stdout = match self.rex(["block", "inspect", "-s", block, block, "--json"]) {
            Ok(stdout) => stdout,
            Err(Failure::Said(said)) if gone(&said) => return Ok(()),
            Err(failure) => return Err(failure.into()),
        };
        let placed = inspected(&stdout)?;

        self.rex(["block", "close", "-s", block, block])?;
        self.end_if_empty(&placed.session)
    }

    fn alive(&self, pane: &Pane) -> Result<bool, HostError> {
        let block = block(pane)?;
        match self.rex(["block", "call", "-s", block, "-b", block, "process"]) {
            Ok(stdout) => running(&stdout),
            Err(Failure::Said(said)) if gone(&said) => Ok(false),
            Err(failure) => Err(failure.into()),
        }
    }

    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        // Where a window sits is cosmetic, so a pane outside Rex just stays where it is.
        let Ok(moving) = block(pane) else {
            return Ok(());
        };
        let from = self.placed(moving)?;
        let to = match near.and_then(|near| block(near).ok()) {
            Some(near) => self.placed(near)?.session,
            None => self.new_session(name)?,
        };
        if to != from.session {
            let moved = self.rex(transfer_args(&from, &to));
            self.end_if_empty(&from.session)?;
            self.end_if_empty(&to)?;
            moved?;
        }

        let placed = Placed {
            session: to,
            window: from.window,
        };
        self.relabel(&placed, name, near)
    }

    fn label(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        // A label is cosmetic, so a pane outside Rex just keeps its own.
        let Ok(block) = block(pane) else {
            return Ok(());
        };
        let placed = self.placed(block)?;
        self.relabel(&placed, name, near)
    }
}

impl RexTerminals {
    /// Runs `rex` and returns what it printed.
    fn rex<S: Into<OsString>>(
        &self,
        args: impl IntoIterator<Item = S>,
    ) -> Result<Vec<u8>, Failure> {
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

    fn placed(&self, block: &str) -> Result<Placed, HostError> {
        inspected(&self.rex(["block", "inspect", "-s", block, block, "--json"])?)
    }

    fn relabel(&self, placed: &Placed, name: &Name, near: Option<&Pane>) -> Result<(), HostError> {
        self.rex(label_args(placed, &tab_label(name, near)))?;
        Ok(())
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
/// names too, with the window labelled for the actor's role.
fn run_args(launch: &Launch, session: &str, env: &[(OsString, OsString)]) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["window", "new"].map(OsString::from).into();
    args.push(OsString::from(tab_label(
        &launch.name,
        launch.near.as_ref(),
    )));
    args.extend(["--json", "--shell=none", "--focus=false"].map(OsString::from));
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

/// The label of an actor's tab: its name, marked ⚫ for a root and 🔴 for a goblin of the parent
/// whose pane is `near`.
fn tab_label(name: &Name, near: Option<&Pane>) -> String {
    match near {
        None => format!("⚫ {name}"),
        Some(_) => format!("🔴 {name}"),
    }
}

/// The arguments to `rex` that label the window a block sits in.
fn label_args(placed: &Placed, label: &str) -> Vec<OsString> {
    let label = json!({ "window_id": placed.window, "label": label }).to_string();
    [
        "api",
        "call",
        "-s",
        &placed.session,
        "session.set_window_label",
        &label,
    ]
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

    format!("{ADAPTER}:{block}")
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
        Placed, block, create_args, created, gone, inspected, label_args, launched, run_args,
        running, tab_label, transfer_args, windowless,
    };

    const BLOCK: &str = "block:01a22267-84c1-7b62-a8a6-5354b73be333";
    const WINDOW: &str = "window:01a22267-84fc-7a44-a7e5-cc573a0f1ad2";
    const SESSION: &str = "session:01a22312-76e4-7d79-a391-835bd7e7a7fa";
    const OTHER_SESSION: &str = "session:01a22314-f618-7839-93c9-892dbf4cfcef";

    fn pane(text: &str) -> Pane {
        text.parse()
            .expect("test panes name an adapter and a handle")
    }

    fn launch(model: Option<&str>, near: Option<Pane>) -> Launch {
        Launch {
            actor: ActorId::from(Uuid::from_u128(1)),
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
    fn a_launch_runs_pi_on_its_session_and_environment_in_a_background_labelled_window() {
        let window = |label: &str| {
            [
                "window",
                "new",
                label,
                "--json",
                "--shell=none",
                "--focus=false",
                "-c",
                "/code/repo-goblin",
                "-s",
            ]
            .map(str::to_owned)
        };
        let socket = [("DND_SOCKET", "/state/dnd.sock")];
        let certificates = [
            ("DND_SOCKET", "/state/dnd.sock"),
            ("NODE_EXTRA_CA_CERTS", "/ca.pem"),
        ];
        let pi = ["pi", "--session", "/sessions/g.jsonl"];
        let near = || Some(pane(&format!("rex:{BLOCK}")));
        let line = |window: [String; 9], session: &str, env: &[&str], tail: &[&str]| {
            let window: Vec<&str> = window.iter().map(String::as_str).collect();
            args(&[&window[..], &[session, "--", "env"], env, &pi[..], tail].concat())
        };

        let cases = [
            (
                "a root in its own session",
                launch(None, None),
                SESSION,
                &socket[..],
                line(
                    window("⚫ goblin"),
                    SESSION,
                    &["DND_SOCKET=/state/dnd.sock"],
                    &[],
                ),
            ),
            (
                "a goblin in the session of its parent's block",
                launch(None, near()),
                BLOCK,
                &socket[..],
                line(
                    window("🔴 goblin"),
                    BLOCK,
                    &["DND_SOCKET=/state/dnd.sock"],
                    &[],
                ),
            ),
            (
                "a model",
                launch(Some("anthropic/claude-opus:high"), None),
                SESSION,
                &socket[..],
                line(
                    window("⚫ goblin"),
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
                    window("⚫ goblin"),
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
    fn a_tab_is_marked_black_for_a_root_and_red_for_a_goblin() {
        let name = "orc".parse().expect("no whitespace");
        let parent = pane(&format!("rex:{BLOCK}"));

        let cases = [
            ("a root", None, "⚫ orc"),
            ("a goblin", Some(&parent), "🔴 orc"),
        ];

        for (case, near, expected) in cases {
            assert_eq!((case, tab_label(&name, near).as_str()), (case, expected));
        }
    }

    #[test]
    fn a_label_goes_on_the_window_its_block_sits_in() {
        let placed = Placed {
            session: SESSION.to_owned(),
            window: WINDOW.to_owned(),
        };

        assert_eq!(
            label_args(&placed, "🔴 goblin"),
            args(&[
                "api",
                "call",
                "-s",
                SESSION,
                "session.set_window_label",
                &format!(r#"{{"label":"🔴 goblin","window_id":"{WINDOW}"}}"#),
            ])
        );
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
