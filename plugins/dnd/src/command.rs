//! What the user and the actors ask the daemon to do.
//!
//! The actors form a forest. The user starts roots with [`UserCommand::Start`]; an Orc, a root or
//! a goblin with the `subagents` cap, adds a child under itself with [`ActorCommand::Spawn`] and
//! moves another actor under itself with [`ActorCommand::Adopt`]. [`ActorCommand::Free`] cuts the
//! edge above an actor. Nothing places an actor under someone other than the caller, and the user
//! never changes an edge. Both name existing actors by a [`Target`]. Closing keeps an actor in the
//! registry, closed, so it can be resumed; only the user drops dead actors from the registry, with
//! [`UserCommand::Forget`].
//!
//! A [`Spawn`] says what to start: a [`Context`] (a fork pi wrote, or nothing) in a [`Folder`]
//! (borrowed, or a new jj workspace). [`ActorCommand::Golem`] makes a golem under the caller,
//! which needs no cap, and nothing frees, adopts or resumes one. A [`Filter`] says which actors
//! `list` shows.

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize, Serializer};
use uuid::Uuid;

use crate::actor::{Actor, ActorId, Caps, Name, NameError, Place, SessionFile, Status};
use crate::golem::Timing;
use crate::message::Outgoing;

/// What the user asks, one command per connection.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserCommand {
    /// Starts a new root.
    Start(Spawn),
    /// Restarts a dead actor's terminal and pi in its folder, adding its workspace back first if
    /// closing removed it. Its parent stays as it was.
    Resume(Target),
    Send {
        to: Target,
        message: Outgoing,
    },
    Peek(Target),
    List(Filter),
    /// Closes the actor's goblins, bottom-up, then stops the actor and removes its workspace if it
    /// owns one. They stay registered, closed, until forgotten.
    Close(Target),
    /// Drops a dead or closed actor and its goblins, all dead too, from the registry. Their session files and
    /// folders stay. Only the user may.
    Forget(Target),
}

/// What an actor asks through its pi. The caller is the actor that said hello on the connection.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorCommand {
    /// Starts a goblin under the caller, under `caps`.
    Spawn {
        #[serde(flatten)]
        spawn: Spawn,
        caps: Caps,
    },
    /// Starts a golem under the caller, fresh, in the caller's folder, running `task` on every
    /// tick. It needs no cap.
    Golem {
        name: Name,
        task: String,
        /// Locked for the golem's life. The caller says it: the daemon doesn't know the caller's.
        model: Model,
        #[serde(flatten)]
        timing: Timing,
    },
    /// Moves a live actor, with its goblins, under the caller, under `caps` from its next tool
    /// call.
    Adopt {
        actor: Target,
        caps: Caps,
    },
    /// Cuts the edge above the actor and lifts its policy from its next tool call. Only its parent
    /// or the actor itself may.
    Free(Target),
    Resume(Target),
    Send {
        to: Target,
        message: Outgoing,
    },
    Peek(Target),
    List(Filter),
    /// An ancestor may, and so may any Orc for a goblin or golem outside its own line; nobody
    /// but the user closes a free actor.
    Close(Target),
}

/// An actor as a client names it: by its id when the text is a UUID, else by its name. The daemon
/// resolves it against the live actors.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Target {
    Id(ActorId),
    Name(Name),
}

impl FromStr for Target {
    type Err = NameError;

    fn from_str(target: &str) -> Result<Self, Self::Err> {
        match Uuid::parse_str(target) {
            Ok(id) => Ok(Self::Id(ActorId::from(id))),
            Err(_) => target.parse().map(Self::Name),
        }
    }
}

impl TryFrom<String> for Target {
    type Error = NameError;

    fn try_from(target: String) -> Result<Self, Self::Error> {
        target.parse()
    }
}

/// Which actors `list` shows: those every filter given admits.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// Actors whose folder, or whose workspace's source repo, is this folder or under it.
    pub cwd: Option<PathBuf>,
    pub name: Option<Glob>,
    pub status: Option<StatusFilter>,
    /// The actor and its goblins, all the way down. The daemon resolves it.
    pub under: Option<Target>,
}

impl Filter {
    /// Whether the actor passes the filters it answers on its own: `cwd`, `name` and `status`.
    pub fn admits(&self, actor: &Actor) -> bool {
        let in_cwd = |cwd: &PathBuf| match actor.place() {
            Place::Borrowed(dir) => dir.starts_with(cwd),
            Place::Owned(workspace) => {
                workspace.dir.starts_with(cwd) || workspace.source.starts_with(cwd)
            }
        };

        self.cwd.as_ref().is_none_or(in_cwd)
            && self
                .name
                .as_ref()
                .is_none_or(|glob| glob.matches(actor.name()))
            && self
                .status
                .is_none_or(|status| status.admits(actor.status()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    /// Not dead: starting, running or idle.
    Live,
    Running,
    Idle,
    /// Exited or closed.
    Dead,
}

impl StatusFilter {
    fn admits(self, status: &Status) -> bool {
        match self {
            Self::Live => !status.is_dead(),
            Self::Running => *status == Status::Running,
            Self::Idle => *status == Status::Idle,
            Self::Dead => status.is_dead(),
        }
    }
}

/// A pattern over names: `*` matches any run of characters, `?` any one, and every other
/// character itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub struct Glob(String);

impl Glob {
    pub fn matches(&self, name: &Name) -> bool {
        let pattern: Vec<char> = self.0.chars().collect();
        let name: Vec<char> = name.to_string().chars().collect();
        matches(&pattern, &name)
    }
}

impl From<String> for Glob {
    fn from(glob: String) -> Self {
        Self(glob)
    }
}

fn matches(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|skipped| matches(rest, &text[skipped..])),
        Some((&wanted, rest)) => text.split_first().is_some_and(|(&found, text)| {
            (wanted == '?' || wanted == found) && matches(rest, text)
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Spawn {
    pub name: Name,
    pub context: Context,
    pub folder: Folder,
    /// The caller's model when absent.
    pub model: Option<Model>,
    /// The first message, delivered once its pi connects.
    pub task: Outgoing,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    /// A fork of the caller's session that pi already wrote. The daemon rewrites its cwd.
    Fork(SessionFile),
    /// A new session that starts with only the task.
    Fresh,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Folder {
    /// Work in this folder without owning it: a read-only goblin.
    Borrow(PathBuf),
    /// Add a jj workspace from this one and own it.
    NewWorkspace { from: PathBuf },
}

/// `provider/id[:thinking]`, as pi's `--model` takes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Model {
    provider: String,
    id: String,
    thinking: Option<Thinking>,
}

impl FromStr for Model {
    type Err = ModelError;

    /// Model ids can contain `/` and `:` themselves, so only a suffix that names a thinking level
    /// is one.
    fn from_str(model: &str) -> Result<Self, Self::Err> {
        let (provider, rest) = model.split_once('/').ok_or(ModelError::NoProvider)?;
        let (id, thinking) = match rest.rsplit_once(':') {
            Some((id, level)) => match level.parse() {
                Ok(thinking) => (id, Some(thinking)),
                Err(UnknownThinking) => (rest, None),
            },
            None => (rest, None),
        };

        if provider.is_empty() {
            return Err(ModelError::NoProvider);
        }
        if id.is_empty() {
            return Err(ModelError::NoId);
        }

        Ok(Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
            thinking,
        })
    }
}

/// As pi's `--model` takes it: `provider/id[:thinking]`.
impl Display for Model {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.id)?;
        match self.thinking {
            Some(thinking) => write!(f, ":{thinking}"),
            None => Ok(()),
        }
    }
}

impl Serialize for Model {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl TryFrom<String> for Model {
    type Error = ModelError;

    fn try_from(model: String) -> Result<Self, Self::Error> {
        model.parse()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelError {
    NoProvider,
    NoId,
}

impl Display for ModelError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProvider => f.write_str("a model needs a provider: provider/id[:thinking]"),
            Self::NoId => f.write_str("a model needs an id: provider/id[:thinking]"),
        }
    }
}

impl Error for ModelError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thinking {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl FromStr for Thinking {
    type Err = UnknownThinking;

    fn from_str(level: &str) -> Result<Self, Self::Err> {
        match level {
            "off" => Ok(Self::Off),
            "minimal" => Ok(Self::Minimal),
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "xhigh" => Ok(Self::Xhigh),
            "max" => Ok(Self::Max),
            _ => Err(UnknownThinking),
        }
    }
}

impl Display for Thinking {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownThinking;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use std::path::PathBuf;

    use crate::actor::{ActorId, NameError};
    use crate::golem::{Span, Timing};

    use super::{
        ActorCommand, Filter, Glob, Model, ModelError, StatusFilter, Target, Thinking, UserCommand,
    };

    #[test]
    fn a_model_parses_into_provider_id_and_thinking() {
        let cases = [
            (
                "anthropic/claude-opus-4-5",
                Ok(("anthropic", "claude-opus-4-5", None)),
            ),
            (
                "anthropic/claude-opus-4-5:high",
                Ok(("anthropic", "claude-opus-4-5", Some(Thinking::High))),
            ),
            (
                "bedrock/anthropic.claude-v1:0",
                Ok(("bedrock", "anthropic.claude-v1:0", None)),
            ),
            (
                "openrouter/anthropic/claude:low",
                Ok(("openrouter", "anthropic/claude", Some(Thinking::Low))),
            ),
            ("claude-opus-4-5", Err(ModelError::NoProvider)),
            ("/claude", Err(ModelError::NoProvider)),
            ("anthropic/", Err(ModelError::NoId)),
        ];

        for (input, expected) in cases {
            let parsed = input.parse::<Model>();
            let observed = parsed
                .as_ref()
                .map(|model| (model.provider.as_str(), model.id.as_str(), model.thinking))
                .map_err(|error| *error);
            assert_eq!((input, observed), (input, expected));
        }
    }

    #[test]
    fn a_target_is_an_id_when_it_parses_as_a_uuid_else_a_name() {
        let uuid = "01a20d51-6ee6-715e-835b-c0883aedcaee";
        let cases = [
            (
                uuid,
                Ok(Target::Id(ActorId::from(
                    Uuid::parse_str(uuid).expect("a valid uuid"),
                ))),
            ),
            (
                "goblin-75",
                Ok(Target::Name("goblin-75".parse().expect("a valid name"))),
            ),
            ("two words", Err(NameError::Whitespace)),
            ("", Err(NameError::Empty)),
        ];

        for (input, expected) in cases {
            assert_eq!((input, input.parse::<Target>()), (input, expected));
        }
    }

    #[test]
    fn a_glob_matches_any_run_for_a_star_one_character_for_a_question_mark_and_itself_otherwise() {
        let cases = [
            ("shop-*", "shop-auth", true),
            ("shop-*", "shop-", true),
            ("shop-*", "shop", false),
            ("*-db", "shop-db", true),
            ("*-db", "shop-dbx", false),
            ("?cout", "scout", true),
            ("?cout", "cout", false),
            ("s*t*t", "scout-test", true),
            ("scout", "scout", true),
            ("scout", "scout-2", false),
            ("*", "anything", true),
        ];

        for (glob, name, matches) in cases {
            let observed = Glob::from(glob.to_owned()).matches(&name.parse().expect("a name"));
            assert_eq!((glob, name, observed), (glob, name, matches));
        }
    }

    #[test]
    fn list_takes_optional_filters_and_refuses_unknown_ones() {
        let all = Filter {
            cwd: Some(PathBuf::from("/code/repo")),
            name: Some(Glob::from("shop-*".to_owned())),
            status: Some(StatusFilter::Live),
            under: Some(Target::Name("orc".parse().expect("a name"))),
        };
        let cases = [
            (r#"{"list":{}}"#, Some(UserCommand::List(Filter::default()))),
            (
                r#"{"list":{"cwd":"/code/repo","name":"shop-*","status":"live","under":"orc"}}"#,
                Some(UserCommand::List(all)),
            ),
            (r#"{"list":{"status":"asleep"}}"#, None),
            (r#"{"list":{"colour":"red"}}"#, None),
        ];

        for (line, expected) in cases {
            assert_eq!(
                (line, serde_json::from_str::<UserCommand>(line).ok()),
                (line, expected)
            );
        }
    }

    #[test]
    fn a_golem_command_takes_its_timing_as_given_and_defaults_the_rest() {
        let golem = |timing| ActorCommand::Golem {
            name: "watch".parse().expect("a name"),
            task: "check the build".to_owned(),
            model: "anthropic/claude-haiku-5-5:low"
                .parse()
                .expect("a model with a provider"),
            timing,
        };
        let one_minute = Span::try_from("1m".to_owned()).expect("a span");
        let cases = [
            (
                "no timing",
                r#"{"golem":{"name":"watch","task":"check the build","model":"anthropic/claude-haiku-5-5:low"}}"#,
                Some(golem(Timing::default())),
            ),
            (
                "every set",
                r#"{"golem":{"name":"watch","task":"check the build","model":"anthropic/claude-haiku-5-5:low","every":"1m"}}"#,
                Some(golem(Timing {
                    every: one_minute,
                    ..Timing::default()
                })),
            ),
            (
                "no model",
                r#"{"golem":{"name":"watch","task":"check the build"}}"#,
                None,
            ),
            (
                "a span with no unit",
                r#"{"golem":{"name":"watch","task":"t","model":"a/b","every":"5"}}"#,
                None,
            ),
        ];

        for (case, line, expected) in cases {
            assert_eq!(
                (case, serde_json::from_str::<ActorCommand>(line).ok()),
                (case, expected)
            );
        }
    }
}
