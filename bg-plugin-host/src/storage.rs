use crate::bindings::tavern_trace::battlegrounds::storage::StorageError;
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::PathBuf, time::Duration};

const QUOTA: i64 = 1024 * 1024;
const CALL_LIMIT: u8 = 32;
type GuestResult<T> = std::result::Result<T, StorageError>;

pub struct Storage {
    file: Option<PathBuf>,
    identity: [u8; 32],
    connection: Option<Connection>,
    transaction: bool,
    calls_left: u8,
    unavailable: bool,
}

impl Storage {
    pub fn new(file: Option<PathBuf>, identity: [u8; 32]) -> Self {
        Self {
            file,
            identity,
            connection: None,
            transaction: false,
            calls_left: 0,
            unavailable: false,
        }
    }

    pub fn begin_callback(&mut self) {
        self.calls_left = CALL_LIMIT;
        self.unavailable = false;
    }

    pub fn finish_callback(&mut self, commit: bool) -> rusqlite::Result<()> {
        self.calls_left = 0;
        if !self.transaction {
            return Ok(());
        }
        self.transaction = false;
        let connection = self
            .connection
            .as_ref()
            .expect("transaction has a connection");
        let result = connection.execute_batch(if commit { "COMMIT" } else { "ROLLBACK" });
        if result.is_err() {
            // Closing the connection releases locks and rolls back an unfinished transaction.
            self.connection = None;
        }
        result
    }

    fn access(&mut self, key: &str) -> GuestResult<(&Connection, &[u8; 32])> {
        if self.calls_left == 0 {
            return Err(StorageError::CallLimit);
        }
        self.calls_left -= 1;
        if key.is_empty() || key.len() > 128 || key.chars().any(char::is_control) {
            return Err(StorageError::InvalidKey);
        }
        if self.unavailable {
            return Err(StorageError::Unavailable);
        }
        if self.connection.is_none() {
            self.connection = open(self.file.as_ref()).ok();
            if self.connection.is_none() {
                self.unavailable = true;
                return Err(StorageError::Unavailable);
            }
        }
        let connection = self.connection.as_ref().expect("storage is open");
        if !self.transaction {
            if connection.execute_batch("BEGIN IMMEDIATE").is_err() {
                self.unavailable = true;
                return Err(StorageError::Unavailable);
            }
            self.transaction = true;
        }
        Ok((connection, &self.identity))
    }

    pub fn get(&mut self, key: &str) -> GuestResult<Option<Vec<u8>>> {
        let (connection, identity) = self.access(key)?;
        connection
            .query_row(
                "SELECT value FROM plugin_values WHERE component = ?1 AND key = ?2",
                params![identity.as_slice(), key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| StorageError::Unavailable)
    }

    pub fn put(&mut self, key: &str, value: &[u8]) -> GuestResult<()> {
        let (connection, identity) = self.access(key)?;
        let bytes = key.len() as i64 + value.len() as i64;
        let used: i64 = connection
            .query_row(
                "SELECT COALESCE((SELECT bytes FROM plugin_totals WHERE component = ?1), 0)
                  - COALESCE((SELECT length(CAST(key AS BLOB)) + length(value)
                              FROM plugin_values WHERE component = ?1 AND key = ?2), 0)",
                params![identity.as_slice(), key],
                |row| row.get(0),
            )
            .map_err(|_| StorageError::Unavailable)?;
        if bytes > QUOTA.saturating_sub(used) {
            return Err(StorageError::QuotaExceeded);
        }
        connection
            .execute(
                "INSERT INTO plugin_values(component, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(component, key) DO UPDATE SET value = excluded.value",
                params![identity.as_slice(), key, value],
            )
            .map_err(|_| StorageError::Unavailable)?;
        Ok(())
    }

    pub fn remove(&mut self, key: &str) -> GuestResult<bool> {
        let (connection, identity) = self.access(key)?;
        connection
            .execute(
                "DELETE FROM plugin_values WHERE component = ?1 AND key = ?2",
                params![identity.as_slice(), key],
            )
            .map(|rows| rows != 0)
            .map_err(|_| StorageError::Unavailable)
    }
}

fn open(file: Option<&PathBuf>) -> std::result::Result<Connection, Box<dyn std::error::Error>> {
    let connection = if let Some(file) = file {
        if let Some(parent) = file
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        Connection::open(file)?
    } else {
        Connection::open_in_memory()?
    };
    connection.busy_timeout(Duration::from_millis(30))?;
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS plugin_values (
            component BLOB NOT NULL,
            key TEXT NOT NULL,
            value BLOB NOT NULL,
            PRIMARY KEY (component, key)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS plugin_totals (
            component BLOB PRIMARY KEY NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes BETWEEN 0 AND 1048576)
        ) WITHOUT ROWID;
        CREATE TRIGGER IF NOT EXISTS plugin_values_insert_size AFTER INSERT ON plugin_values BEGIN
            INSERT INTO plugin_totals(component, bytes)
            VALUES (new.component, length(CAST(new.key AS BLOB)) + length(new.value))
            ON CONFLICT(component) DO UPDATE SET bytes = bytes + excluded.bytes;
        END;
        CREATE TRIGGER IF NOT EXISTS plugin_values_update_size AFTER UPDATE OF value ON plugin_values BEGIN
            UPDATE plugin_totals SET bytes = bytes + length(new.value) - length(old.value)
            WHERE component = new.component;
        END;
        CREATE TRIGGER IF NOT EXISTS plugin_values_remove_size AFTER DELETE ON plugin_values BEGIN
            UPDATE plugin_totals SET bytes = bytes - length(CAST(old.key AS BLOB)) - length(old.value)
            WHERE component = old.component;
            DELETE FROM plugin_totals WHERE component = old.component AND bytes = 0;
        END;
    ",
    )?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_accounts_for_utf8_keys_overwrites_and_removals() {
        let mut store = Storage::new(None, [1; 32]);
        store.begin_callback();
        let value = vec![0; QUOTA as usize - "é".len()];
        store.put("é", &value).unwrap();
        assert!(matches!(
            store.put("b", b""),
            Err(StorageError::QuotaExceeded)
        ));
        store.put("é", b"a").unwrap();
        assert!(store.remove("é").unwrap());
        store.put("é", &value).unwrap();
        store.finish_callback(true).unwrap();
        store.begin_callback();
        assert_eq!(store.get("é").unwrap().unwrap().len(), value.len());
        assert!(matches!(store.get(""), Err(StorageError::InvalidKey)));
        for _ in 2..CALL_LIMIT {
            assert!(store.get("nonexistent").unwrap().is_none());
        }
        assert!(matches!(store.get("é"), Err(StorageError::CallLimit)));
        store.finish_callback(false).unwrap();
    }

    #[test]
    fn concurrent_callbacks_serialize_updates() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("storage.sqlite3");
        let mut first = Storage::new(Some(path.clone()), [1; 32]);
        let mut second = Storage::new(Some(path), [1; 32]);
        first.begin_callback();
        first.put("x", b"first").unwrap();
        second.begin_callback();
        assert!(matches!(
            second.put("x", b"second"),
            Err(StorageError::Unavailable)
        ));
        second.finish_callback(false).unwrap();
        first.finish_callback(true).unwrap();
        second.begin_callback();
        assert_eq!(second.get("x").unwrap(), Some(b"first".to_vec()));
        second.put("x", b"second").unwrap();
        second.finish_callback(true).unwrap();
        first.begin_callback();
        assert_eq!(first.get("x").unwrap(), Some(b"second".to_vec()));
        first.finish_callback(true).unwrap();
    }
}
