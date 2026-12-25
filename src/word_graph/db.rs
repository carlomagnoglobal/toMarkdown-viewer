use anyhow::{anyhow, Result};
use rusqlite::Connection;
use std::path::Path;
use std::cell::UnsafeCell;

pub const DB_FILE_NAME: &str = ".tomarkdown_word_graph.db";
const SCHEMA_VERSION: i32 = 2;

pub struct WordGraphDb {
    conn: UnsafeCell<Connection>,
}

impl WordGraphDb {
    pub fn new(vault_path: &Path) -> Result<Self> {
        let db_path = vault_path.join(DB_FILE_NAME);
        let conn = Connection::open(&db_path)
            .map_err(|e| anyhow!("Failed to open word graph database: {}", e))?;

        // Enable WAL mode immediately after opening connection
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| anyhow!("Failed to enable WAL mode: {}", e))?;

        let db = Self { conn: UnsafeCell::new(conn) };
        db.initialize_schema()?;
        Ok(db)
    }

    pub fn initialize_schema(&self) -> Result<()> {
        // The database is only a cache of the vault: drop indexes written by
        // older versions so they are rebuilt instead of half-read.
        let version: i32 = self.conn()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|e| anyhow!("Failed to read schema version: {}", e))?;
        if version < SCHEMA_VERSION {
            self.conn().execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 DROP TABLE IF EXISTS word_notes;
                 DROP TABLE IF EXISTS notes;
                 DROP TABLE IF EXISTS co_occurrence;
                 DROP TABLE IF EXISTS words;
                 DROP TABLE IF EXISTS index_state;
                 PRAGMA user_version = {SCHEMA_VERSION};
                 COMMIT;"
            )).map_err(|e| anyhow!("Failed to reset outdated index: {}", e))?;
        }

        unsafe {
            (*self.conn.get()).execute_batch(
                r#"
            CREATE TABLE IF NOT EXISTS words (
                id INTEGER PRIMARY KEY,
                word TEXT UNIQUE NOT NULL,
                frequency INTEGER NOT NULL,
                last_updated TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS co_occurrence (
                word1_id INTEGER NOT NULL,
                word2_id INTEGER NOT NULL,
                count INTEGER NOT NULL,
                UNIQUE(word1_id, word2_id),
                FOREIGN KEY(word1_id) REFERENCES words(id),
                FOREIGN KEY(word2_id) REFERENCES words(id)
            );

            CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS word_notes (
                word_id INTEGER NOT NULL,
                note_id INTEGER NOT NULL,
                PRIMARY KEY(word_id, note_id),
                FOREIGN KEY(word_id) REFERENCES words(id),
                FOREIGN KEY(note_id) REFERENCES notes(id)
            ) WITHOUT ROWID;

            CREATE TABLE IF NOT EXISTS index_state (
                vault_path TEXT PRIMARY KEY,
                last_full_index TIMESTAMP,
                changed_files_since TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_words_frequency ON words(frequency);
            CREATE INDEX IF NOT EXISTS idx_index_state_vault ON index_state(vault_path);

            PRAGMA journal_mode=WAL;
            "#
            )
        }.map_err(|e| anyhow!("Failed to initialize schema: {}", e))?;

        Ok(())
    }

    pub fn conn(&self) -> &Connection {
        unsafe { &*self.conn.get() }
    }

    pub fn conn_mut(&self) -> &mut Connection {
        unsafe { &mut *self.conn.get() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_database_creation() {
        let temp_dir = std::env::temp_dir().join("word_graph_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let db = WordGraphDb::new(&temp_dir).unwrap();

        // Verify tables exist
        let mut stmt = db.conn()
            .prepare("SELECT name FROM sqlite_master WHERE type='table'")
            .unwrap();
        let table_names: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();

        assert!(table_names.contains(&"words".to_string()));
        assert!(table_names.contains(&"co_occurrence".to_string()));
        assert!(table_names.contains(&"index_state".to_string()));

        fs::remove_dir_all(&temp_dir).ok();
    }
}
