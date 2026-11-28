//! pi's session files: the one a new actor starts from, and a compact view of one's latest turns.
//!
//! [`Sessions`] writes a fresh session where pi files its own,
//! `<root>/--<cwd>--/<timestamp>_<id>.jsonl`, and moves a fork pi wrote to its new folder by
//! rewriting the cwd in its [`Header`]. [`peek`] renders the last few turns on a session's active
//! branch.
//!
//! ```text
//!   Context::Fresh ──▶ a new file holding only a Header
//!   Context::Fork  ──▶ the same file, its Header's cwd rewritten
//!   peek ──▶ leaf ──parentId──▶ … ──▶ root: the last TURNS user and assistant messages
//! ```

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::actor::{ActorId, SessionFile};
use crate::command::Context;

use super::HostError;

/// Where pi files sessions, `~/.pi/agent/sessions`.
pub struct Sessions {
    root: PathBuf,
}

impl Sessions {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Writes the session a new actor starts from, with `cwd` as its folder.
    pub(super) fn start(
        &self,
        context: &Context,
        cwd: &Path,
    ) -> Result<(ActorId, SessionFile), HostError> {
        match context {
            Context::Fresh => self.fresh(cwd),
            Context::Fork(file) => fork(file, cwd),
        }
    }

    fn fresh(&self, _cwd: &Path) -> Result<(ActorId, SessionFile), HostError> {
        todo!()
    }
}

/// A session file's first line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename = "session")]
struct Header {
    version: u32,
    id: ActorId,
    timestamp: String,
    cwd: PathBuf,
    /// What pi writes beyond these, like a fork's `parentSession`, kept as it was.
    #[serde(flatten)]
    rest: Map<String, Value>,
}

fn fork(_file: &SessionFile, _cwd: &Path) -> Result<(ActorId, SessionFile), HostError> {
    todo!()
}

/// The folder under the root that pi files a cwd's sessions in.
fn folder(_cwd: &Path) -> String {
    todo!()
}

/// The ISO 8601 time, to the millisecond, that a UUIDv7 was made at.
fn stamp(_id: Uuid) -> String {
    todo!()
}

/// The last few user and assistant messages on the session's active branch, oldest first: their
/// text, and a line for each tool call.
pub(super) fn peek(_file: &SessionFile) -> Result<String, HostError> {
    todo!()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use uuid::Uuid;

    use crate::actor::SessionFile;
    use crate::command::Context;
    use crate::host::tests::Scratch;

    use super::{Sessions, folder, peek, stamp};

    fn lines(file: &Path) -> Vec<Value> {
        fs::read_to_string(file)
            .expect("the session file reads")
            .lines()
            .map(|line| serde_json::from_str(line).expect("every line is JSON"))
            .collect()
    }

    fn write(file: &Path, lines: &[Value]) -> SessionFile {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(file, text).expect("the scratch folder is writable");
        SessionFile::try_from(file.to_owned()).expect("an absolute .jsonl path")
    }

    #[test]
    fn a_fresh_session_is_a_lone_header_filed_where_pi_files_its_cwd() {
        let scratch = Scratch::new();
        let root = scratch.path().join("sessions");
        let cwd = scratch.path().join("repo");
        fs::create_dir(&cwd).expect("the scratch folder is writable");

        let (id, file) = Sessions::new(root.clone())
            .start(&Context::Fresh, &cwd)
            .expect("a fresh session is written");

        let uuid = Uuid::parse_str(&id.to_string()).expect("an actor id is a uuid");
        let timestamp = stamp(uuid);
        let expected_file = root
            .join(folder(&cwd))
            .join(format!("{}_{id}.jsonl", timestamp.replace([':', '.'], "-")));
        assert_eq!(uuid.get_version_num(), 7);
        assert_eq!(PathBuf::from(file.clone()), expected_file);
        assert_eq!(
            lines(file.as_ref()),
            [json!({
                "type": "session",
                "version": 3,
                "id": id.to_string(),
                "timestamp": timestamp,
                "cwd": cwd,
            })]
        );
    }

    #[test]
    fn a_session_folder_is_its_cwd_with_separators_as_dashes() {
        let cases = [
            ("/Users/x/repo", "--Users-x-repo--"),
            ("/Users/x/dotfiles-dnd-host", "--Users-x-dotfiles-dnd-host--"),
            ("/a:b/c", "--a-b-c--"),
        ];

        for (cwd, expected) in cases {
            assert_eq!((cwd, folder(Path::new(cwd)).as_str()), (cwd, expected));
        }
    }

    #[test]
    fn a_session_is_stamped_with_the_time_its_id_was_made() {
        let cases = [
            (
                "00000000-0000-7000-8000-000000000000",
                "1970-01-01T00:00:00.000Z",
            ),
            (
                "018df74f-83ff-7000-8000-000000000000",
                "2024-02-29T23:59:59.999Z",
            ),
            (
                "01a22311-dc63-712e-b789-7c3666e29f55",
                "2026-11-28T16:51:42.819Z",
            ),
        ];

        for (id, expected) in cases {
            let uuid = Uuid::parse_str(id).expect("a valid uuid");
            assert_eq!((id, stamp(uuid).as_str()), (id, expected));
        }
    }

    #[test]
    fn a_fork_keeps_its_file_id_and_entries_and_takes_the_new_cwd() {
        let scratch = Scratch::new();
        let cwd = scratch.path().join("repo-goblin");
        fs::create_dir(&cwd).expect("the scratch folder is writable");
        let id = "01a22311-dc63-712e-b789-7c3666e29f55";
        let header = json!({
            "type": "session",
            "version": 3,
            "id": id,
            "timestamp": "2026-11-28T16:51:42.819Z",
            "cwd": "/repo",
            "parentSession": "/sessions/orc.jsonl",
        });
        let entries = [
            json!({"type": "message", "id": "a1", "parentId": null, "message": {"role": "user", "content": "hi"}}),
            json!({"type": "session_info", "id": "a2", "parentId": "a1", "name": "goblin"}),
        ];
        let original = write(
            &scratch.path().join("fork.jsonl"),
            &[header.clone(), entries[0].clone(), entries[1].clone()],
        );

        let (forked, file) = Sessions::new(scratch.path().join("sessions"))
            .start(&Context::Fork(original.clone()), &cwd)
            .expect("the fork is rewritten");

        let mut expected_header = header;
        expected_header["cwd"] = json!(cwd);
        assert_eq!((forked.to_string(), file), (id.to_owned(), original.clone()));
        assert_eq!(
            lines(original.as_ref()),
            [expected_header, entries[0].clone(), entries[1].clone()]
        );
    }

    #[test]
    fn a_fork_that_is_not_a_pi_session_is_refused_and_left_alone() {
        let scratch = Scratch::new();
        let entry = json!({"type": "message", "id": "a1", "parentId": null});
        let file = write(&scratch.path().join("fork.jsonl"), &[entry.clone()]);

        let forked = Sessions::new(scratch.path().join("sessions"))
            .start(&Context::Fork(file.clone()), scratch.path());

        assert!(forked.is_err());
        assert_eq!(lines(file.as_ref()), [entry]);
    }

    fn header() -> Value {
        json!({"type": "session", "version": 3, "id": "01a22311-dc63-712e-b789-7c3666e29f55", "timestamp": "2026-11-28T16:51:42.819Z", "cwd": "/repo"})
    }

    fn message(id: &str, parent: Option<&str>, message: Value) -> Value {
        json!({"type": "message", "id": id, "parentId": parent, "message": message})
    }

    #[test]
    fn peek_shows_the_messages_on_the_active_branch_and_a_line_per_tool_call() {
        let scratch = Scratch::new();
        let file = write(
            &scratch.path().join("s.jsonl"),
            &[
                header(),
                message("u1", None, json!({"role": "user", "content": "run the tests"})),
                message(
                    "a1",
                    Some("u1"),
                    json!({"role": "assistant", "content": [{"type": "text", "text": "abandoned"}]}),
                ),
                message(
                    "a2",
                    Some("u1"),
                    json!({"role": "assistant", "content": [
                        {"type": "thinking", "thinking": "hmm"},
                        {"type": "text", "text": "Running them."},
                        {"type": "toolCall", "id": "c1", "name": "bash", "arguments": {"command": "cargo test"}},
                    ]}),
                ),
                message(
                    "r1",
                    Some("a2"),
                    json!({"role": "toolResult", "toolCallId": "c1", "toolName": "bash", "content": [{"type": "text", "text": "ok"}]}),
                ),
                json!({"type": "model_change", "id": "m1", "parentId": "r1", "provider": "anthropic", "modelId": "claude"}),
                message(
                    "a3",
                    Some("m1"),
                    json!({"role": "assistant", "content": [{"type": "text", "text": "All\n  pass."}]}),
                ),
            ],
        );

        assert_eq!(
            peek(&file).expect("the session reads"),
            "user: run the tests\n\
             assistant: Running them.\n\
             assistant → bash {\"command\":\"cargo test\"}\n\
             assistant: All pass."
        );
    }

    #[test]
    fn peek_keeps_only_the_last_six_messages() {
        let scratch = Scratch::new();
        let ids: Vec<String> = (0..9).map(|n| format!("u{n}")).collect();
        let mut session = vec![header()];
        for (n, id) in ids.iter().enumerate() {
            let parent = n.checked_sub(1).map(|previous| ids[previous].as_str());
            session.push(message(
                id,
                parent,
                json!({"role": "user", "content": format!("message {n}")}),
            ));
        }
        let file = write(&scratch.path().join("s.jsonl"), &session);

        assert_eq!(
            peek(&file).expect("the session reads"),
            (3..9)
                .map(|n| format!("user: message {n}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn peek_shortens_long_texts() {
        let scratch = Scratch::new();
        let long = "word ".repeat(100);
        let file = write(
            &scratch.path().join("s.jsonl"),
            &[
                header(),
                message("u1", None, json!({"role": "user", "content": long})),
            ],
        );

        let peeked = peek(&file).expect("the session reads");
        let expected = format!("user: {}…", &"word ".repeat(60)[..299]);
        assert_eq!(peeked, expected);
    }

    #[test]
    fn peek_says_so_when_a_session_has_no_messages_yet() {
        let scratch = Scratch::new();
        let file = write(&scratch.path().join("s.jsonl"), &[header()]);

        assert_eq!(peek(&file).expect("the session reads"), "no messages yet");
    }
}
