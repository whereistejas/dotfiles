//! A [`Store`] in one SQLite file. Each save rewrites both tables in one transaction: the daemon
//! tracks tens of actors and hundreds of messages, so that stays cheap, and no change can be half
//! saved.

use std::path::Path;

use rusqlite::Connection;

use crate::daemon::State;

use super::{Store, StoreError};

pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    /// Opens the file, creating it and its tables if they don't exist yet.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        todo!()
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, StoreError> {
        todo!()
    }
}

impl Store for SqliteStore {
    fn load(&self) -> Result<State, StoreError> {
        todo!()
    }

    fn save(&mut self, state: &State) -> Result<(), StoreError> {
        todo!()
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
}
