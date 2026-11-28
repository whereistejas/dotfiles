//! [`Terminals`] in Rex blocks, through the `rex` CLI. A pane is `rex:<block id>`.
//!
//! A goblin opens in a new window of its parent's Rex session, without taking focus; a root opens
//! wherever Rex puts a new window. pi runs directly (`--shell=none`), so its pane closes when it
//! exits, and Rex's own session resume brings it back after Rex restarts.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::actor::Pane;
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
}

/// The arguments to `rex` that launch pi.
fn run_args(launch: &Launch) -> Vec<OsString> {
    todo!()
}

/// The pane `rex run --json` reports it made.
fn launched(stdout: &[u8]) -> Result<Pane, HostError> {
    todo!()
}

/// Whether `rex block call process` reports the program still running.
fn running(stdout: &[u8]) -> Result<bool, HostError> {
    todo!()
}

/// The block a pane names, if this adapter wrote it.
fn block(pane: &Pane) -> Result<&str, HostError> {
    todo!()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use uuid::Uuid;

    use crate::actor::{ActorId, Pane, SessionFile};
    use crate::host::{HostError, Launch};

    use super::{block, launched, run_args, running};

    const BLOCK: &str = "block:01a22267-84c1-7b62-a8a6-5354b73be333";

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
    fn a_launch_runs_pi_on_its_session_in_a_background_rex_window() {
        let base = [
            "run",
            "--json",
            "--shell=none",
            "--focus=false",
            "--label",
            "goblin",
            "-c",
            "/code/repo-goblin",
        ];
        let pi = ["--", "pi", "--session", "/sessions/g.jsonl"];

        let cases = [
            (
                "a root",
                launch(None, None),
                args(&[&base[..], &pi[..]].concat()),
            ),
            (
                "a model",
                launch(Some("anthropic/claude-opus:high"), None),
                args(
                    &[
                        &base[..],
                        &pi[..],
                        &["--model", "anthropic/claude-opus:high"],
                    ]
                    .concat(),
                ),
            ),
            (
                "near a rex pane",
                launch(None, Some(pane(&format!("rex:{BLOCK}")))),
                args(&[&base[..], &["-s", BLOCK], &pi[..]].concat()),
            ),
            (
                "near another adapter's pane",
                launch(None, Some(pane("nvim:/run/orc.pipe"))),
                args(&[&base[..], &pi[..]].concat()),
            ),
        ];

        for (case, launch, expected) in cases {
            assert_eq!((case, run_args(&launch)), (case, expected));
        }
    }

    #[test]
    fn a_launch_names_its_pane_by_the_block_rex_made() {
        let made = format!(
            r#"{{"block_ids":["{BLOCK}"],"window_id":"window:01a22267-84fc-7a44-a7e5-cc573a0f1ad2"}}"#
        );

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
