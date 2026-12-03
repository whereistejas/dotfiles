//! pi's session files: the one a new actor starts from, and a compact view of one's latest turns.
//!
//! [`Sessions`] writes a fresh session where pi files its own,
//! `<root>/--<cwd>--/<timestamp>_<id>.jsonl`, and moves a fork pi wrote to its new folder by
//! rewriting the cwd in its `Header`. `peek` walks a session's active branch from its leaf up
//! through each entry's `parentId` and renders the last `TURNS` user and assistant messages.

use std::collections::HashMap;
use std::fs;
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

    fn fresh(&self, cwd: &Path) -> Result<(ActorId, SessionFile), HostError> {
        let cwd = folder_of(cwd)?;
        let id = Uuid::now_v7();
        let timestamp = stamp(id);
        let dir = self.root.join(folder(&cwd));
        let path = dir.join(format!("{}_{id}.jsonl", timestamp.replace([':', '.'], "-")));
        let file = SessionFile::try_from(path)
            .map_err(|error| HostError(format!("can't file a session there: {error}")))?;

        let header = Header {
            version: VERSION,
            id: ActorId::from(id),
            timestamp,
            cwd,
            rest: Map::new(),
        };
        fs::create_dir_all(&dir).map_err(|error| HostError::io(&dir, error))?;
        write(&file, &header, "")?;

        Ok((header.id, file))
    }
}

/// The session format pi writes.
const VERSION: u32 = 3;

/// How many user and assistant messages [`peek`] shows.
const TURNS: usize = 6;

/// The most characters [`peek`] shows of a message's text.
const TEXT_CHARS: usize = 300;

/// The most characters [`peek`] shows of a tool call's arguments.
const ARGUMENT_CHARS: usize = 80;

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

fn fork(file: &SessionFile, cwd: &Path) -> Result<(ActorId, SessionFile), HostError> {
    let path = file.as_ref();
    let text = fs::read_to_string(path).map_err(|error| HostError::io(path, error))?;
    let (first, entries) = text.split_once('\n').unwrap_or((&text, ""));
    let mut header: Header = serde_json::from_str(first)
        .map_err(|error| HostError(format!("{} isn't a pi session: {error}", path.display())))?;

    header.cwd = folder_of(cwd)?;
    write(file, &header, entries)?;

    Ok((header.id, file.clone()))
}

/// Writes the header and the entries after it, whole or not at all, so pi never reads half a
/// session.
fn write(file: &SessionFile, header: &Header, entries: &str) -> Result<(), HostError> {
    let path = file.as_ref();
    let header = serde_json::to_string(header).expect("a header is plain JSON");
    let partial = path.with_extension("jsonl.partial");

    fs::write(&partial, format!("{header}\n{entries}"))
        .map_err(|error| HostError::io(&partial, error))?;
    fs::rename(&partial, path).map_err(|error| HostError::io(path, error))
}

/// The folder as pi records it: absolute, with links resolved.
fn folder_of(cwd: &Path) -> Result<PathBuf, HostError> {
    fs::canonicalize(cwd).map_err(|error| HostError::io(cwd, error))
}

/// The folder under the root that pi files a cwd's sessions in.
fn folder(cwd: &Path) -> String {
    let cwd = cwd.to_string_lossy();
    let cwd = cwd.strip_prefix(['/', '\\']).unwrap_or(&cwd);
    format!("--{}--", cwd.replace(['/', '\\', ':'], "-"))
}

/// The ISO 8601 time, to the millisecond, that a UUIDv7 was made at.
fn stamp(id: Uuid) -> String {
    let (secs, nanos) = id
        .get_timestamp()
        .expect("a UUIDv7 carries the time it was made")
        .to_unix();
    let (days, time) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil(days);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        time / 3600,
        time / 60 % 60,
        time % 60,
        nanos / 1_000_000
    )
}

/// The date `days` after 1970-01-01, by Howard Hinnant's `civil_from_days`, which counts in
/// 400-year eras of 146 097 days that start on 1 March.
fn civil(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;

    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    (year, month, day)
}

/// The last few user and assistant messages on the session's active branch, oldest first: their
/// text, and a line for each tool call.
pub(super) fn peek(file: &SessionFile) -> Result<String, HostError> {
    let path = file.as_ref();
    let text = fs::read_to_string(path).map_err(|error| HostError::io(path, error))?;
    let entries: Vec<Entry> = text
        .lines()
        .skip(1)
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let by_id: HashMap<&str, &Entry> = entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect();

    // pi continues a session from its last entry, so the active branch runs from there to a root.
    let mut turns = Vec::new();
    let mut next = entries.last();
    while let Some(entry) = next
        && turns.len() < TURNS
    {
        turns.extend(entry.message.as_ref().and_then(render));
        next = entry
            .parent
            .as_deref()
            .and_then(|parent| by_id.get(parent).copied());
    }

    if turns.is_empty() {
        return Ok("no messages yet".to_owned());
    }
    turns.reverse();
    Ok(turns.join("\n"))
}

/// What [`peek`] reads of an entry. Its message is parsed only when it's shown, so an entry whose
/// message this doesn't model still links the branch.
#[derive(Deserialize)]
struct Entry {
    id: String,
    #[serde(rename = "parentId")]
    parent: Option<String>,
    #[serde(default)]
    message: Option<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "role", rename_all = "camelCase")]
enum Message {
    User {
        content: Content,
    },
    Assistant {
        content: Content,
    },
    /// Tool results, bash executions, and roles pi may add.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Block {
    Text {
        text: String,
    },
    ToolCall {
        name: String,
        arguments: Value,
    },
    /// Thinking, images, and blocks pi may add.
    #[serde(other)]
    Other,
}

impl Content {
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Blocks(blocks) => blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Text { text } => Some(text.as_str()),
                    Block::ToolCall { .. } | Block::Other => None,
                })
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    fn tool_calls(&self) -> impl Iterator<Item = (&str, &Value)> {
        let blocks = match self {
            Self::Text(_) => &[][..],
            Self::Blocks(blocks) => blocks,
        };
        blocks.iter().filter_map(|block| match block {
            Block::ToolCall { name, arguments } => Some((name.as_str(), arguments)),
            Block::Text { .. } | Block::Other => None,
        })
    }
}

/// A message's lines in [`peek`], or `None` if it shows nothing.
fn render(message: &Value) -> Option<String> {
    let lines: Vec<String> = match Message::deserialize(message).ok()? {
        Message::User { content } => said("user", &content.text()).into_iter().collect(),
        Message::Assistant { content } => said("assistant", &content.text())
            .into_iter()
            .chain(content.tool_calls().map(|(name, arguments)| {
                format!(
                    "assistant → {name} {}",
                    shortened(&arguments.to_string(), ARGUMENT_CHARS)
                )
            }))
            .collect(),
        Message::Other => Vec::new(),
    };

    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn said(who: &str, text: &str) -> Option<String> {
    let text = shortened(text, TEXT_CHARS);
    (!text.is_empty()).then(|| format!("{who}: {text}"))
}

/// The text on one line, cut to at most `max` characters with an ellipsis.
fn shortened(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }

    let mut cut: String = line.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::slice;
    use std::time::SystemTime;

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
            (
                "/Users/x/dotfiles-dnd-host",
                "--Users-x-dotfiles-dnd-host--",
            ),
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
        assert_eq!(
            (forked.to_string(), file),
            (id.to_owned(), original.clone())
        );
        assert_eq!(
            lines(original.as_ref()),
            [expected_header, entries[0].clone(), entries[1].clone()]
        );
    }

    #[test]
    fn a_fork_that_is_not_a_pi_session_is_refused_and_left_alone() {
        let scratch = Scratch::new();
        let entry = json!({"type": "message", "id": "a1", "parentId": null});
        let file = write(&scratch.path().join("fork.jsonl"), slice::from_ref(&entry));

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
                message(
                    "u1",
                    None,
                    json!({"role": "user", "content": "run the tests"}),
                ),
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
    fn peek_shows_only_the_last_six_messages_shortened_or_says_there_are_none() {
        let ids: Vec<String> = (0..9).map(|n| format!("u{n}")).collect();
        let mut long_chain = vec![header()];
        for (n, id) in ids.iter().enumerate() {
            let parent = n.checked_sub(1).map(|previous| ids[previous].as_str());
            long_chain.push(message(
                id,
                parent,
                json!({"role": "user", "content": format!("message {n}")}),
            ));
        }
        let long_text = "word ".repeat(100);

        let cases = [
            (
                "more than six messages",
                long_chain,
                (3..9)
                    .map(|n| format!("user: message {n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            (
                "a long text",
                vec![
                    header(),
                    message("u1", None, json!({"role": "user", "content": long_text})),
                ],
                format!("user: {}…", &"word ".repeat(60)[..299]),
            ),
            ("no messages", vec![header()], "no messages yet".to_owned()),
        ];

        for (case, session, expected) in cases {
            let scratch = Scratch::new();
            let file = write(&scratch.path().join("s.jsonl"), &session);

            assert_eq!(
                (case, peek(&file).expect("the session reads")),
                (case, expected)
            );
        }
    }

    /// The newest session under `~/.pi/agent/sessions` that has a user message, read-only.
    fn newest_real_session() -> PathBuf {
        let root =
            PathBuf::from(env::var_os("HOME").expect("HOME is set")).join(".pi/agent/sessions");
        let mut files: Vec<(SystemTime, PathBuf)> = fs::read_dir(&root)
            .unwrap_or_else(|error| panic!("{} doesn't read: {error}", root.display()))
            .flatten()
            .filter_map(|folder| fs::read_dir(folder.path()).ok())
            .flatten()
            .flatten()
            .map(|file| file.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "jsonl")
            })
            .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
            .collect();
        files.sort_by(|a, b| b.cmp(a));

        files
            .into_iter()
            .map(|(_, path)| path)
            .find(|path| {
                fs::read_to_string(path).is_ok_and(|text| text.contains(r#""role":"user""#))
            })
            .expect("a session with a user message under ~/.pi/agent/sessions")
    }

    #[test]
    #[ignore = "contract test: reads the newest real pi session"]
    fn a_real_pi_session_forks_with_its_id_and_entries_kept_and_peeks_as_messages() {
        let scratch = Scratch::new();
        let real = newest_real_session();
        let copy = scratch
            .path()
            .join(real.file_name().expect("a session is a file"));
        fs::copy(&real, &copy).expect("the session copies");
        let cwd = scratch.path().join("repo-goblin");
        fs::create_dir(&cwd).expect("the scratch folder is writable");
        let file = SessionFile::try_from(copy.clone()).expect("an absolute .jsonl path");
        let text = fs::read_to_string(&copy).expect("the session reads");
        let (first, entries) = text.split_once('\n').expect("a session has a header line");
        let header: Value = serde_json::from_str(first).expect("the header is JSON");

        let (id, forked) = Sessions::new(scratch.path().join("sessions"))
            .start(&Context::Fork(file.clone()), &cwd)
            .expect("a real session forks");

        let after = fs::read_to_string(forked.as_ref()).expect("the fork reads");
        let (new_first, new_entries) = after.split_once('\n').expect("a fork has a header line");
        let new_header: Value = serde_json::from_str(new_first).expect("the header is JSON");
        assert_eq!(
            (header["type"].clone(), header["version"].clone()),
            (json!("session"), json!(3))
        );
        assert_eq!(json!(id.to_string()), header["id"]);
        assert_eq!(new_header["cwd"], json!(cwd));
        assert_eq!(new_entries, entries);

        let peeked = peek(&file).expect("a real session peeks");
        let shown = ["user: ", "assistant: ", "assistant → "];
        let strays: Vec<&str> = peeked
            .lines()
            .filter(|line| !shown.iter().any(|start| line.starts_with(start)))
            .collect();
        assert_eq!(strays, Vec::<&str>::new(), "{peeked}");
        assert_ne!(peeked, "no messages yet");
    }
}
