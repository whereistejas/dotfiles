//! A [`Store`] in one SQLite file. Each save rewrites both tables in one transaction: the daemon
//! tracks tens of actors and hundreds of messages, so that stays cheap, and no change can be half
//! saved.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::Path;
use std::time::SystemTime;

use rusqlite::Connection;
use serde::Deserialize;

use crate::actor::{Actor, ActorId, Name, Pane, Place, SessionFile, Status, Supervision};
use crate::daemon::State;
use crate::message::{Body, Envelope, MessageId, Sender, Tracked};

use super::{Store, StoreError};

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS actors (id TEXT PRIMARY KEY, actor TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS messages (seq INTEGER PRIMARY KEY, envelope TEXT NOT NULL, delivery TEXT NOT NULL);
";

pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    /// Opens the file, creating it and its tables if they don't exist yet.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::with(Connection::open(path).map_err(failed)?)
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, StoreError> {
        Self::with(Connection::open_in_memory().map_err(failed)?)
    }

    fn with(connection: Connection) -> Result<Self, StoreError> {
        connection.execute_batch(SCHEMA).map_err(failed)?;
        Ok(Self { connection })
    }
}

impl Store for SqliteStore {
    fn load(&self) -> Result<State, StoreError> {
        let mut actors = self
            .connection
            .prepare("SELECT actor FROM actors")
            .map_err(failed)?;
        let actors = actors
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(failed)?
            .map(|json| {
                Ok(serde_json::from_str::<ActorRow>(&json.map_err(failed)?)
                    .map_err(failed)?
                    .into_actor())
            })
            .collect::<Result<Vec<Actor>, StoreError>>()?;

        let mut messages = self
            .connection
            .prepare("SELECT envelope, delivery FROM messages ORDER BY seq")
            .map_err(failed)?;
        let messages = messages
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(failed)?
            .map(|row| {
                let (envelope, delivery) = row.map_err(failed)?;
                let envelope = serde_json::from_str::<EnvelopeRow>(&envelope)
                    .map_err(failed)?
                    .into_envelope();
                let delivery = serde_json::from_str(&delivery).map_err(failed)?;
                Ok(Tracked { envelope, delivery })
            })
            .collect::<Result<Vec<Tracked>, StoreError>>()?;

        Ok(State::new(actors, messages))
    }

    fn save(&mut self, state: &State) -> Result<(), StoreError> {
        let transaction = self.connection.transaction().map_err(failed)?;
        transaction
            .execute_batch("DELETE FROM actors; DELETE FROM messages;")
            .map_err(failed)?;

        for actor in state.actors() {
            let json = serde_json::to_string(actor).map_err(failed)?;
            transaction
                .execute(
                    "INSERT INTO actors (id, actor) VALUES (?1, ?2)",
                    (actor.id().to_string(), json),
                )
                .map_err(failed)?;
        }

        for Tracked { envelope, delivery } in state.messages() {
            let envelope = serde_json::to_string(envelope).map_err(failed)?;
            let delivery = serde_json::to_string(delivery).map_err(failed)?;
            transaction
                .execute(
                    "INSERT INTO messages (envelope, delivery) VALUES (?1, ?2)",
                    (envelope, delivery),
                )
                .map_err(failed)?;
        }

        transaction.commit().map_err(failed)
    }
}

fn failed(error: impl Display) -> StoreError {
    StoreError(error.to_string())
}

/// An [`Actor`] as it was serialized, rebuilt through its constructor and the transitions that
/// reach its status.
#[derive(Deserialize)]
struct ActorRow {
    id: ActorId,
    name: Name,
    session: SessionFile,
    place: Place,
    pane: Pane,
    supervision: Supervision,
    status: Status,
}

impl ActorRow {
    fn into_actor(self) -> Actor {
        let Self {
            id,
            name,
            session,
            place,
            pane,
            supervision,
            status,
        } = self;
        let mut actor = Actor::new(id, name, session, place, pane, supervision);

        match status {
            Status::Starting => {}
            Status::Idle => actor.connect(),
            Status::Running => {
                actor.connect();
                actor.run();
            }
            Status::Dead(exit) => actor.die(exit),
            Status::Closed => actor.close(),
        }

        actor
    }
}

/// An [`Envelope`] as it was serialized.
#[derive(Deserialize)]
struct EnvelopeRow {
    id: MessageId,
    from: Sender,
    to: ActorId,
    body: Body,
    at: SystemTime,
    /// Absent from a message saved before envelopes named actors.
    #[serde(default)]
    names: BTreeMap<ActorId, Name>,
}

impl EnvelopeRow {
    fn into_envelope(self) -> Envelope {
        let Self {
            id,
            from,
            to,
            body,
            at,
            names,
        } = self;
        Envelope::stored(id, from, to, body, at, names)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::process;

    use crate::store::Store;
    use crate::store::tests::every_kind;

    use super::SqliteStore;

    #[test]
    fn a_store_reopened_on_its_file_keeps_what_was_saved() {
        let dir = std::env::temp_dir().join(format!("dnd-store-{}", process::id()));
        fs::create_dir_all(&dir).expect("the temp folder is writable");
        let path: PathBuf = dir.join("dnd.sqlite");

        SqliteStore::open(&path)
            .expect("the file opens")
            .save(&every_kind())
            .expect("the save succeeds");
        let loaded = SqliteStore::open(&path)
            .expect("the file opens again")
            .load();

        fs::remove_dir_all(&dir).expect("the temp folder is removable");
        assert_eq!(loaded, Ok(every_kind()));
    }

    #[test]
    fn a_message_saved_before_envelopes_named_actors_loads_naming_none() {
        let store = SqliteStore::in_memory().expect("an in-memory database opens");
        let envelope = r#"{"id":"m1","from":"user","to":"00000000-0000-0000-0000-000000000002","body":{"input":{"text":"hi","when_busy":"steer"}},"at":{"secs_since_epoch":0,"nanos_since_epoch":0}}"#;
        store
            .connection
            .execute(
                "INSERT INTO messages (envelope, delivery) VALUES (?1, ?2)",
                (envelope, r#""queued""#),
            )
            .expect("the row goes in");

        let loaded = store.load().expect("the old row loads");

        let names: Vec<_> = loaded
            .messages()
            .iter()
            .map(|tracked| tracked.envelope.names().len())
            .collect();
        assert_eq!(names, [0]);
    }
}
