//! Text analysis over every file of a vault: files per type, plus the counts
//! and frequency tables the single-document analysis shows.

use crate::file_types::{detect_file_type_with_content, FileType};
use crate::{freq_table, MetricsSection, EXCLUDED_DIRS};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use tiktoken_rs::CoreBPE;
use to_markdown_mcp::pipeline::LARGE_FILE_BYTES;

/// Rows per frequency table: a vault has far more distinct words than a
/// window can usefully show.
const MAX_ROWS: usize = 1000;

/// Bumped to cancel a running analysis (a newer one started, or it was closed).
static RUN: AtomicU64 = AtomicU64::new(0);

pub fn cancel() -> u64 {
    RUN.fetch_add(1, Ordering::SeqCst) + 1
}

struct VaultFile {
    path: PathBuf,
    size: u64,
}

/// The files the sidebar lists. Linked folders are not followed (loops).
fn vault_files(dir: &Path, files: &mut Vec<VaultFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || EXCLUDED_DIRS.contains(&name.as_str()) {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            vault_files(&path, files);
        } else if let Some(meta) = std::fs::metadata(&path).ok().filter(|m| m.is_file()) {
            files.push(VaultFile { path, size: meta.len() });
        }
    }
}

#[derive(Default)]
struct Tally {
    text_files: usize,
    not_text: usize,
    too_large: usize,
    failed: usize,
    words: usize,
    chars: usize,
    openai_tokens: usize,
    claude_tokens: usize,
    word_freq: HashMap<String, usize>,
    char_freq: HashMap<char, usize>,
    token_freq: HashMap<u32, usize>,
}

fn add_counts<K: std::hash::Hash + Eq>(into: &mut HashMap<K, usize>, from: HashMap<K, usize>) {
    for (k, n) in from {
        *into.entry(k).or_default() += n;
    }
}

impl Tally {
    fn add_file(&mut self, file: &VaultFile, openai: &CoreBPE, claude: &CoreBPE) {
        match detect_file_type_with_content(&file.path) {
            Ok(FileType::Markdown | FileType::Code { .. }) => {}
            Ok(_) => return self.not_text += 1,
            Err(_) => return self.failed += 1,
        }
        if file.size > LARGE_FILE_BYTES {
            return self.too_large += 1;
        }
        let Ok((text, _)) = crate::read_text_lossless(&file.path) else {
            return self.failed += 1;
        };
        // The tokenizer panics on some extreme input; skip only that file.
        let encoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (openai.encode_with_special_tokens(&text), claude.encode_with_special_tokens(&text).len())
        }));
        let Ok((tokens, claude_tokens)) = encoded else {
            return self.failed += 1;
        };
        self.text_files += 1;
        self.openai_tokens += tokens.len();
        self.claude_tokens += claude_tokens;
        for t in tokens {
            *self.token_freq.entry(t).or_default() += 1;
        }
        // Same word rules as to_markdown_mcp::textmetrics.
        for raw in text.split_whitespace() {
            self.words += 1;
            let word = raw.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            if !word.is_empty() {
                *self.word_freq.entry(word).or_default() += 1;
            }
        }
        for c in text.chars() {
            self.chars += 1;
            *self.char_freq.entry(c).or_default() += 1;
        }
    }

    fn merge(&mut self, other: Tally) {
        self.text_files += other.text_files;
        self.not_text += other.not_text;
        self.too_large += other.too_large;
        self.failed += other.failed;
        self.words += other.words;
        self.chars += other.chars;
        self.openai_tokens += other.openai_tokens;
        self.claude_tokens += other.claude_tokens;
        add_counts(&mut self.word_freq, other.word_freq);
        add_counts(&mut self.char_freq, other.char_freq);
        add_counts(&mut self.token_freq, other.token_freq);
    }
}

/// Whitespace and control characters made visible in a table.
pub fn visible(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            ' ' => "␣".to_string(),
            c if c.is_control() => c.escape_default().to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn format_size(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1024.0 => format!("{bytes} B"),
        b if b < 1048576.0 => format!("{:.1} KB", b / 1024.0),
        b if b < 1073741824.0 => format!("{:.1} MB", b / 1048576.0),
        b => format!("{:.1} GB", b / 1073741824.0),
    }
}

fn files_section(files: &[VaultFile]) -> MetricsSection {
    let mut types: HashMap<String, (usize, u64)> = HashMap::new();
    for f in files {
        let kind = match f.path.extension() {
            Some(e) => format!(".{}", e.to_string_lossy().to_lowercase()),
            None => "(no extension)".to_string(),
        };
        let entry = types.entry(kind).or_default();
        entry.0 += 1;
        entry.1 += f.size;
    }
    let mut rows: Vec<_> = types.into_iter().collect();
    rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    let total_size = files.iter().map(|f| f.size).sum();
    let mut md = format!(
        "**Total: {} files** of {} types, {}\n\n| Type | Files | Share | Size |\n| --- | --- | --- | --- |\n",
        files.len(),
        rows.len(),
        format_size(total_size)
    );
    for (kind, (count, size)) in &rows {
        md.push_str(&format!(
            "| `{}` | {} | {:.1}% | {} |\n",
            kind.replace('|', "\\|").replace('`', "'"),
            count,
            *count as f64 * 100.0 / files.len() as f64,
            format_size(*size)
        ));
    }
    md.push_str(&format!("| **Total** | **{}** | | **{}** |\n", files.len(), format_size(total_size)));
    MetricsSection { label: format!("Files ({})", files.len()), markdown: md }
}

fn freq_section(label: &str, map: HashMap<String, usize>, total: usize) -> MetricsSection {
    let distinct = map.len();
    let mut rows: Vec<_> = map.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(MAX_ROWS);
    let mut markdown = String::new();
    if distinct > MAX_ROWS {
        markdown = format!("The {MAX_ROWS} most frequent of {distinct}:\n\n");
    }
    markdown.push_str(&freq_table(&rows, total));
    MetricsSection { label: format!("{label} ({distinct})"), markdown }
}

/// Call `work` for 0..`total` on several threads, each adding to a result of
/// its own. Stops with the error "cancelled" once `run` is not the latest.
pub fn in_parallel<T: Default + Send>(
    total: usize,
    run: u64,
    progress: impl Fn(usize, usize) + Sync,
    work: impl Fn(usize, &mut T) + Sync,
) -> Result<Vec<T>, String> {
    let next = AtomicUsize::new(0);
    // Leave cores free: the window should stay responsive.
    let workers = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 8);
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = T::default();
                    while RUN.load(Ordering::SeqCst) == run {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= total {
                            break;
                        }
                        work(i, &mut local);
                        if i % 100 == 0 {
                            progress(i, total);
                        }
                    }
                    local
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    if RUN.load(Ordering::SeqCst) != run {
        return Err("cancelled".to_string());
    }
    Ok(results)
}

/// Analyze the vault; `progress(done, total)` is called now and then.
/// `run` is the id returned by `cancel`; a later `cancel` stops this run.
pub fn analyze(root: &Path, run: u64, progress: impl Fn(usize, usize) + Sync) -> Result<Vec<MetricsSection>, String> {
    if !root.is_dir() {
        return Err(format!("Not a directory: {}", root.display()));
    }
    let mut files = Vec::new();
    vault_files(root, &mut files);
    let openai = tiktoken_rs::o200k_base_singleton();
    let claude = tiktoken_rs::cl100k_base_singleton();
    let parts = in_parallel(files.len(), run, progress, |i, local: &mut Tally| local.add_file(&files[i], openai, claude))?;
    let mut tally = Tally::default();
    for part in parts {
        tally.merge(part);
    }

    let mut summary = String::from("| Metric | Value |\n| --- | --- |\n");
    for (name, value) in [
        ("Files", files.len().to_string()),
        ("Text files analyzed", tally.text_files.to_string()),
        ("Binary files and images (not analyzed)", tally.not_text.to_string()),
        ("Text files over 10 MB (not analyzed)", tally.too_large.to_string()),
        ("Unreadable files", tally.failed.to_string()),
        ("Words", tally.words.to_string()),
        ("Distinct words", tally.word_freq.len().to_string()),
        ("Characters", tally.chars.to_string()),
        ("Spaces", tally.char_freq.get(&' ').copied().unwrap_or(0).to_string()),
        ("OpenAI tokens", tally.openai_tokens.to_string()),
        ("Anthropic/Claude tokens", format!("~{}", tally.claude_tokens)),
        ("Tokenization", "tiktoken o200k_base for gpt-4o (exact)".to_string()),
    ] {
        summary.push_str(&format!("| {name} | {value} |\n"));
    }

    let chars = tally.char_freq.into_iter().map(|(c, n)| (visible(&c.to_string()), n)).collect();
    // Different tokens can look the same (e.g. parts of a character).
    let mut tokens: HashMap<String, usize> = HashMap::new();
    for (id, n) in tally.token_freq {
        let text = openai.decode(&[id]).map_or_else(|_| format!("<{id}>"), |t| visible(&t));
        *tokens.entry(text).or_default() += n;
    }
    Ok(vec![
        files_section(&files),
        MetricsSection { label: "Summary".into(), markdown: summary },
        freq_section("Words", tally.word_freq, tally.words),
        freq_section("Characters", chars, tally.chars),
        freq_section("Tokens", tokens, tally.openai_tokens),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: runs share the cancel counter.
    #[test]
    fn analyzes_all_text_files_and_counts_every_type() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        write("a.md", b"alpha beta alpha\n");
        write("sub/B.MD", b"alpha gamma");
        write("run.sh", b"echo beta");
        write("LICENSE", b"free");
        write("blob.bin", b"\x00\x01\x02");
        write(".hidden/x.md", b"hidden");
        write("node_modules/y.js", b"skipped");

        let sections = analyze(dir.path(), cancel(), |_, _| {}).unwrap();
        let labels: Vec<_> = sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels[0], "Files (5)");
        assert_eq!(labels[2], "Words (5)");
        let files = &sections[0].markdown;
        assert!(files.contains("**Total: 5 files** of 4 types"), "{files}");
        assert!(files.contains("| `.md` | 2 | 40.0% |"), "{files}");
        assert!(files.contains("| `(no extension)` | 1 |"), "{files}");
        let summary = &sections[1].markdown;
        assert!(summary.contains("| Text files analyzed | 4 |"), "{summary}");
        assert!(summary.contains("| Words | 8 |"), "{summary}");
        assert!(sections[2].markdown.contains("| 1 | `alpha` | 3 |"));

        write("t1.md", b"zebra graph, zebra graph and zebra graph");
        write("t2.md", b"a zebra");
        let graph = crate::vault_graphs::tokens(dir.path(), cancel(), |_, _| {}).unwrap();
        let graph = serde_json::to_value(graph).unwrap();
        let node = graph["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "␣graph").unwrap();
        assert_eq!(node["count"], 3);
        let notes: Vec<_> = node["notes"].as_array().unwrap().iter().map(|i| &graph["notes"][i.as_u64().unwrap() as usize]).collect();
        assert_eq!(notes, ["t1.md"]);
        assert!(graph["links"].as_array().unwrap().iter().any(|l| l["target"] == node["id"] && l["weight"] == 2), "{graph}");
        assert!(!graph["nodes"].as_array().unwrap().iter().any(|n| n["label"] == "␣and"));

        let old = cancel();
        cancel();
        assert_eq!(analyze(dir.path(), old, |_, _| {}).err().unwrap(), "cancelled");
    }
}
