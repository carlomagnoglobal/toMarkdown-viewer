use crate::word_graph::db::WordGraphDb;
use crate::word_graph::tokenizer::tokenize;
use anyhow::Result;
use rusqlite::params;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Only the most frequent words are stored. The graph shows at most 100, and
/// storing every pair of every note grows quadratically with note length
/// (gigabytes for large vaults).
const MAX_INDEXED_WORDS: usize = 200;

/// Rebuild the whole index. Everything happens in one transaction, so readers
/// keep seeing the previous index until the new one is complete.
pub fn index_vault_full(db: &WordGraphDb, vault_path: &Path) -> Result<()> {
    use log::info;

    let md_files = find_markdown_files(vault_path)?;
    info!("[WORD_GRAPH] Found {} markdown files to index", md_files.len());

    // Give each distinct word a number and count the notes containing it
    // (tokens are unique per note).
    let mut word_ids: HashMap<String, usize> = HashMap::new();
    let mut freq: Vec<i32> = Vec::new();
    let mut note_words: Vec<Vec<usize>> = Vec::with_capacity(md_files.len());
    for file in &md_files {
        // Unreadable or non-UTF-8 files count as empty.
        let content = std::fs::read_to_string(file).unwrap_or_else(|e| {
            info!("[WORD_GRAPH] Skipping {}: {}", file.display(), e);
            String::new()
        });
        let words = tokenize(&content).into_iter().map(|word| {
            let next = word_ids.len();
            let id = *word_ids.entry(word).or_insert(next);
            if id == next {
                freq.push(0);
            }
            freq[id] += 1;
            id
        });
        note_words.push(words.collect());
    }
    let mut ranked: Vec<(String, usize)> = word_ids.into_iter().collect();
    ranked.sort_by(|a, b| freq[b.1].cmp(&freq[a.1]).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(MAX_INDEXED_WORDS);

    // Count how often the top words appear together. From here on, words are
    // identified by their rank.
    let rank_of: HashMap<usize, usize> = ranked.iter().enumerate().map(|(rank, (_, id))| (*id, rank)).collect();
    let mut pair_counts: HashMap<(usize, usize), i32> = HashMap::new();
    for words in &mut note_words {
        *words = words.iter().filter_map(|id| rank_of.get(id).copied()).collect();
        words.sort_unstable();
        for (i, &a) in words.iter().enumerate() {
            for &b in &words[i + 1..] {
                *pair_counts.entry((a, b)).or_insert(0) += 1;
            }
        }
    }

    let tx = db.conn_mut().transaction()?;
    for table in ["word_notes", "notes", "co_occurrence", "words"] {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    {
        // Row ids are rank + 1 for words and position + 1 for notes.
        let mut stmt = tx.prepare("INSERT INTO words (id, word, frequency) VALUES (?1, ?2, ?3)")?;
        for (rank, (word, id)) in ranked.iter().enumerate() {
            stmt.execute(params![rank as i64 + 1, word, freq[*id]])?;
        }
        let mut stmt = tx.prepare("INSERT INTO co_occurrence (word1_id, word2_id, count) VALUES (?1, ?2, ?3)")?;
        for ((a, b), count) in &pair_counts {
            stmt.execute(params![*a as i64 + 1, *b as i64 + 1, count])?;
        }
        let mut note_stmt = tx.prepare("INSERT INTO notes (id, path) VALUES (?1, ?2)")?;
        let mut stmt = tx.prepare("INSERT INTO word_notes (word_id, note_id) VALUES (?1, ?2)")?;
        for (i, (file, words)) in md_files.iter().zip(&note_words).enumerate() {
            let rel_path = file.strip_prefix(vault_path).unwrap_or(file).to_string_lossy();
            note_stmt.execute(params![i as i64 + 1, rel_path])?;
            for rank in words {
                stmt.execute(params![*rank as i64 + 1, i as i64 + 1])?;
            }
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO index_state (vault_path, last_full_index, changed_files_since) VALUES (?1, CURRENT_TIMESTAMP, '[]')",
        [vault_path.to_string_lossy()],
    )?;
    tx.commit()?;

    info!("[WORD_GRAPH] Full index completed successfully");
    Ok(())
}

/// Update the index after some notes changed. Which words are linked depends
/// on the ranking across the whole vault, so this rebuilds the index.
pub fn index_vault_delta(db: &WordGraphDb, vault_path: &Path, changed_files: &[PathBuf]) -> Result<()> {
    if changed_files.is_empty() {
        return Ok(());
    }
    index_vault_full(db, vault_path)
}

/// Markdown files of the vault, skipping the folders the vault index skips.
/// Symlinked folders are not followed, since they may form loops.
pub fn find_markdown_files(vault_path: &Path) -> Result<Vec<PathBuf>> {
    fn walk_dir(dir: std::fs::ReadDir, files: &mut Vec<PathBuf>) {
        for entry in dir.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name.starts_with('.') || name == "target" || name == "node_modules" {
                    continue;
                }
                // One unreadable folder should not fail the whole index.
                match std::fs::read_dir(&path) {
                    Ok(sub) => walk_dir(sub, files),
                    Err(e) => log::warn!("[WORD_GRAPH] Skipping {}: {}", path.display(), e),
                }
            } else if path.extension().is_some_and(|e| e == "md") {
                files.push(path);
            }
        }
    }

    let mut md_files = Vec::new();
    walk_dir(std::fs::read_dir(vault_path)?, &mut md_files);
    md_files.sort();
    Ok(md_files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup_temp_vault() -> Result<std::path::PathBuf> {
        let temp_dir = std::env::temp_dir().join("word_graph_indexer_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir)?;

        // Create test notes
        fs::write(temp_dir.join("note1.md"), "markdown editor vault")?;
        fs::write(temp_dir.join("note2.md"), "markdown document tool")?;

        Ok(temp_dir)
    }

    #[test]
    fn test_index_vault_full() -> Result<()> {
        let temp_dir = setup_temp_vault()?;
        let db = crate::word_graph::db::WordGraphDb::new(&temp_dir)?;

        index_vault_full(&db, &temp_dir)?;

        // Verify words stored
        let count: i32 = db.conn().query_row(
            "SELECT COUNT(*) FROM words",
            [],
            |row| row.get(0)
        )?;
        assert!(count > 0);

        // Verify co-occurrence stored
        let co_count: i32 = db.conn().query_row(
            "SELECT COUNT(*) FROM co_occurrence",
            [],
            |row| row.get(0)
        )?;
        assert!(co_count > 0);

        fs::remove_dir_all(&temp_dir).ok();
        Ok(())
    }
}
