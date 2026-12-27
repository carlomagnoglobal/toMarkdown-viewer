//! Text analysis over every file of a vault: files per type, plus the counts
//! and frequency tables the single-document analysis shows.

use crate::file_types::{detect_file_type_with_content, FileType};
use crate::corpus::{self, Corpus};
use crate::prose::{self, Format};
use crate::text_analysis::{counts_table, join_counts, percent, ranked, words_table, Open, Section, Table};
use crate::EXCLUDED_DIRS;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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

pub struct VaultFile {
    pub path: PathBuf,
    pub size: u64,
}

/// What to analyze; by default, all files.
#[derive(Deserialize, Default, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Scope {
    /// Relative to the vault, with what is inside.
    folder: Option<String>,
    /// With the tags inside it. Only notes have tags.
    tag: Option<String>,
    notes_only: bool,
}

impl Scope {
    fn is_everything(&self) -> bool { self.folder.is_none() && self.tag.is_none() && !self.notes_only }

    /// Whether a file, by its path in the vault, is part of it.
    pub fn chooser(&self, root: &Path) -> Result<impl Fn(&str) -> bool, String> {
        let folder = self.folder.as_deref().map(|f| f.trim_matches('/')).filter(|f| !f.is_empty()).map(|f| format!("{f}/"));
        let tagged: Option<BTreeSet<String>> = match self.tag.as_deref().map(|t| t.trim_start_matches('#').to_lowercase()).filter(|t| !t.is_empty()) {
            None => None,
            Some(tag) => {
                let index = to_markdown_mcp::obsidian::vault::get_index(root).map_err(|e| e.to_string())?;
                let inside = format!("{tag}/");
                Some(index.tags.iter().filter(|(t, _)| { let t = t.trim_start_matches('#').to_lowercase(); t == tag || t.starts_with(&inside) }).flat_map(|(_, notes)| notes.iter().cloned()).collect())
            }
        };
        let notes_only = self.notes_only;
        Ok(move |path: &str| folder.as_ref().is_none_or(|f| path.starts_with(f)) && tagged.as_ref().is_none_or(|t| t.contains(path)) && (!notes_only || is_note(path)))
    }
}

fn is_note(path: &str) -> bool { Format::of(path) == Format::Markdown }

/// The files the sidebar lists. Linked folders are not followed (loops).
pub fn vault_files(root: &Path) -> Vec<VaultFile> {
    let mut files = Vec::new();
    add_files(root, &mut files);
    files
}

fn add_files(dir: &Path, files: &mut Vec<VaultFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || EXCLUDED_DIRS.contains(&name.as_str()) {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            add_files(&path, files);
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
    prose: usize,
    code: usize,
    /// Position, words in the text and tokens of each text file.
    files: Vec<(usize, usize, usize)>,
    chars: usize,
    openai_tokens: usize,
    claude_tokens: usize,
    word_freq: HashMap<String, usize>,
    prose_freq: HashMap<String, usize>,
    char_freq: HashMap<char, usize>,
    token_freq: HashMap<u32, usize>,
}

fn add_counts<K: std::hash::Hash + Eq>(into: &mut HashMap<K, usize>, from: HashMap<K, usize>) {
    for (k, n) in from {
        *into.entry(k).or_default() += n;
    }
}

impl Tally {
    fn add_file(&mut self, i: usize, file: &VaultFile, openai: &CoreBPE, claude: &CoreBPE) {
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
        let parts = prose::read(&text, Format::of(&file.path.to_string_lossy()));
        let words = parts.all_words();
        self.prose += words.len();
        self.code += parts.code_words;
        self.files.push((i, words.len(), tokens.len()));
        for w in words {
            *self.prose_freq.entry(w).or_default() += 1;
        }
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
        self.prose += other.prose;
        self.code += other.code;
        self.files.extend(other.files);
        add_counts(&mut self.prose_freq, other.prose_freq);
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

fn files_section(files: &[&VaultFile]) -> Section {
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
    let mut t = Table::new("", "No files.", &["Type:code", "Files:number", "Share:percent", "Size:size"]);
    let count = rows.len();
    for (kind, (n, size)) in rows {
        t.row(vec![json!(kind), json!(n), percent(n, files.len()), json!(size)], None);
    }
    t.row(vec![json!("Total"), json!(files.len()), percent(files.len(), files.len()), json!(files.iter().map(|f| f.size).sum::<u64>())], None);
    Section::new("files", "Overview", format!("Files ({})", files.len())).note(format!("{} files of {count} types.", files.len())).table(t)
}

/// At most `MAX_ROWS` of the counts, and how many there are.
fn counts_section(id: &'static str, group: &'static str, label: &str, counts: HashMap<String, usize>, total: usize) -> Section {
    let mut rows = ranked(counts);
    let all = rows.len();
    rows.truncate(MAX_ROWS);
    let mut s = Section::new(id, group, format!("{label} ({all})"));
    if all > MAX_ROWS { s = s.note(format!("The {MAX_ROWS} most frequent of {all}.")); }
    s.table(counts_table(&rows, total))
}

/// What each folder has, with the folders inside it, and the longest and shortest notes.
fn folders_section(files: &[(String, u64)], measured: &[(usize, usize, usize)]) -> Section {
    #[derive(Default)]
    struct Sum { files: usize, notes: usize, words: usize, tokens: usize, size: u64 }
    let of: HashMap<usize, (usize, usize)> = measured.iter().map(|(i, w, t)| (*i, (*w, *t))).collect();
    let mut folders: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut notes = Vec::new();
    for (i, (path, size)) in files.iter().enumerate() {
        let (words, tokens) = of.get(&i).copied().unwrap_or_default();
        let note = is_note(path) && of.contains_key(&i);
        if note { notes.push((words, tokens, path)); }
        for end in std::iter::once(0).chain(path.match_indices('/').map(|(i, _)| i)) {
            let s = folders.entry(&path[..end]).or_default();
            s.files += 1;
            s.notes += usize::from(note);
            s.words += words;
            s.tokens += tokens;
            s.size += size;
        }
    }
    let mut t = Table::new("Folders", "No folders.", &["Folder", "Files:number", "Notes:number", "Words:number", "Tokens:number", "Size:size"]);
    for (name, s) in &folders {
        let (label, open) = if name.is_empty() { ("(everything)", None) } else { (*name, Some(Open::Folder(name.to_string()))) };
        t.row(vec![json!(label), json!(s.files), json!(s.notes), json!(s.words), json!(s.tokens), json!(s.size)], open);
    }
    let list = |title: &str, rows: &[(usize, usize, &String)]| {
        let mut t = Table::new(title, "No notes.", &["Note", "Words:number", "Tokens:number"]);
        for (words, tokens, path) in rows { t.row(vec![json!(path), json!(words), json!(tokens)], Some(Open::Note { path: path.to_string(), line: 1 })); }
        t
    };
    notes.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(b.2)));
    let shortest = list("Shortest notes", &notes[..notes.len().min(50)]);
    notes.reverse();
    let longest = list("Longest notes", &notes[..notes.len().min(50)]);
    Section::new("folders", "Overview", format!("Folders ({})", folders.len().saturating_sub(1)))
        .note("Each folder with what is inside its folders. Click one to analyze only that folder.").table(t).table(longest).table(shortest)
}

/// The totals of a day.
#[derive(Serialize, Deserialize, Clone, Copy)]
struct Day { files: usize, notes: usize, words: usize, tokens: usize }

fn week(date: chrono::NaiveDate) -> String { date.format("%G-W%V").to_string() }

/// Add today's totals to the history in `file`, and show it by week.
fn changes_section(file: Option<&Path>, today: Option<Day>, c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Section {
    let mut days: BTreeMap<chrono::NaiveDate, Day> = file.and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if let (Some(file), Some(today)) = (file, today) {
        days.insert(chrono::Local::now().date_naive(), today);
        // Not being able to keep it is no reason to fail.
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, serde_json::to_vec(&days).unwrap_or_default());
    }
    let mut weeks: BTreeMap<String, Day> = BTreeMap::new();
    for (date, day) in days { weeks.insert(week(date), day); } // the last one of each week
    let mut t = Table::new("Size of the vault by week", "Nothing kept yet.", &["Week", "Notes:number", "Change:change", "Words:number", "Change:change", "Tokens:number", "Files:number"]);
    let mut before: Option<Day> = None;
    for (name, d) in weeks {
        let change = |now: usize, old: fn(&Day) -> usize| before.as_ref().map_or(json!(null), |b| json!(now as i64 - old(b) as i64));
        t.row(vec![json!(name), json!(d.notes), change(d.notes, |b| b.notes), json!(d.words), change(d.words, |b| b.words), json!(d.tokens), json!(d.files)], None);
        before = Some(d);
    }
    t.rows.reverse();
    let mut changed: BTreeMap<String, usize> = BTreeMap::new();
    for n in c.notes.iter().filter(|n| chosen(&n.path)) { *changed.entry(week(chrono::DateTime::<chrono::Local>::from(n.modified).date_naive())).or_default() += 1; }
    let most = changed.values().copied().max().unwrap_or(1);
    let mut m = Table::new("Notes by the week of their last change", "No notes.", &["Week", "Notes:number", ":bar"]);
    for (name, n) in changed.into_iter().rev().take(104) { m.row(vec![json!(name), json!(n), percent(n, most)], None); }
    Section::new("changes", "Overview", "Changes")
        .note("The size of the whole vault is kept each day you analyze all of it, on this computer, so this list starts with your first analysis. The second table comes from the dates of the files.").table(t).table(m)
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
/// `history`: the file with the totals of earlier days.
pub fn analyze(root: &Path, scope: &Scope, history: Option<&Path>, run: u64, progress: impl Fn(usize, usize) + Sync) -> Result<Vec<Section>, String> {
    if !root.is_dir() {
        return Err(format!("Not a directory: {}", root.display()));
    }
    let chosen = scope.chooser(root)?;
    let all = vault_files(root);
    let files: Vec<&VaultFile> = all.iter().filter(|f| chosen(&corpus::relative(root, &f.path))).collect();
    if files.is_empty() && !scope.is_everything() { return Err("No files in this part of the vault".into()); }
    let openai = tiktoken_rs::o200k_base_singleton();
    let claude = tiktoken_rs::cl100k_base_singleton();
    let running = || if RUN.load(Ordering::SeqCst) == run { Ok(()) } else { Err("cancelled".to_string()) };
    // What needs the words of all notes is made while the files are counted.
    let (tally, about) = std::thread::scope(|scope| {
        let about = scope.spawn(|| {
            let words = corpus::get(root);
            running()?;
            let similar = corpus::similar(root, &words, &chosen);
            running()?;
            let made = (corpus::problems(root, &words, &chosen)?, similar, corpus::vault_key_terms(&words, &chosen), corpus::vault_phrases(&words, &chosen));
            Ok::<_, String>((words, made))
        });
        let tally = in_parallel(files.len(), run, progress, |i, local: &mut Tally| local.add_file(i, files[i], openai, claude)).map(|parts| {
            let mut tally = Tally::default();
            for part in parts {
                tally.merge(part);
            }
            tally
        });
        (tally, about.join().unwrap_or_else(|_| Err("The notes could not be compared".into())))
    });
    let tally = tally?;
    let (words, (problems, similar, key_terms, phrases)) = about?;

    let mut summary = Table::new("", "", &["Measure", "Value"]);
    for (name, value) in [
        ("Files", json!(files.len())),
        ("Text files analyzed", json!(tally.text_files)),
        ("Binary files and images (not analyzed)", json!(tally.not_text)),
        ("Text files over 10 MB (not analyzed)", json!(tally.too_large)),
        ("Unreadable files", json!(tally.failed)),
        ("Words", json!(tally.words)),
        ("· in the text", json!(tally.prose)),
        ("· in code", json!(tally.code)),
        ("· symbols, numbers, links and properties", json!(tally.words.saturating_sub(tally.prose + tally.code))),
        ("Distinct words", json!(tally.word_freq.len())),
        ("Characters", json!(tally.chars)),
        ("Spaces", json!(tally.char_freq.get(&' ').copied().unwrap_or(0))),
        ("OpenAI tokens", json!(tally.openai_tokens)),
        ("Anthropic/Claude tokens", json!(format!("~{}", tally.claude_tokens))),
        ("Tokenization", json!("tiktoken o200k_base for gpt-4o (exact)")),
    ] {
        summary.row(vec![json!(name), value], None);
    }

    let chars = tally.char_freq.into_iter().map(|(c, n)| (visible(&c.to_string()), n)).collect();
    // Different tokens can look the same (e.g. parts of a character).
    let mut tokens: HashMap<String, usize> = HashMap::new();
    for (id, n) in tally.token_freq {
        let text = openai.decode(&[id]).map_or_else(|_| format!("<{id}>"), |t| visible(&t));
        *tokens.entry(text).or_default() += n;
    }
    let (words_t, listed) = words_table(join_counts(tally.prose_freq, tally.word_freq), tally.prose, MAX_ROWS);
    let mut words_s = Section::new("words", "Content", format!("Words ({listed})"));
    if listed > MAX_ROWS { words_s = words_s.note(format!("The {MAX_ROWS} most frequent of {listed}. Click one to search for it.")); }
    let today = scope.is_everything().then(|| Day { files: files.len(), notes: words.notes.len(), words: tally.prose, tokens: tally.openai_tokens });
    let list: Vec<(String, u64)> = files.iter().map(|f| (corpus::relative(root, &f.path), f.size)).collect();
    Ok(vec![
        Section::new("summary", "Overview", "Summary").table(summary),
        files_section(&files),
        folders_section(&list, &tally.files),
        corpus::languages(&words, &chosen),
        changes_section(history, today, &words, &chosen),
        problems,
        similar,
        words_s.table(words_t),
        counts_section("characters", "Content", "Characters", chars, tally.chars),
        key_terms,
        phrases,
        Section::new("compare", "Content", "Compare"),
        counts_section("tokens", "Tokens", "Tokens", tokens, tally.openai_tokens),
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

        let kept = dir.path().join(".history/h.json");
        let run = |scope: Scope| analyze(dir.path(), &scope, Some(&kept), cancel(), |_, _| {}).unwrap();
        let sections = run(Scope::default());
        let ids: Vec<_> = sections.iter().map(|s| s.id).collect();
        assert_eq!(ids, ["summary", "files", "folders", "languages", "changes", "problems", "similar", "words", "characters", "key-terms", "phrases", "compare", "tokens"]);
        let cells = |s: &[Section], section: usize, table: usize, first: &str| s[section].tables[table].rows.iter().find(|r| r.cells[0] == first).unwrap_or_else(|| panic!("no {first}")).cells.clone();
        assert_eq!(sections[1].label, "Files (5)");
        assert_eq!(cells(&sections, 1, 0, ".md")[1..3], [json!(2), json!(40.0)]);
        assert_eq!(cells(&sections, 1, 0, "(no extension)")[1], 1);
        assert_eq!(cells(&sections, 0, 0, "Text files analyzed")[1], 4);
        assert_eq!(cells(&sections, 0, 0, "Words")[1], 8);
        assert_eq!(cells(&sections, 0, 0, "· in code")[1], 2);
        assert_eq!(sections[7].label, "Words (5)");
        assert_eq!(cells(&sections, 7, 0, "alpha")[1..3], [json!(3), json!(3)]);
        assert_eq!(cells(&sections, 7, 0, "beta")[1..3], [json!(1), json!(2)]);
        assert_eq!(cells(&sections, 2, 0, "sub")[1..4], [json!(1), json!(1), json!(2)]);
        assert_eq!(sections[4].tables[0].rows.len(), 1);

        write("tagged.md", b"#Plan/x alpha");
        for (scope, files) in [
            (Scope { notes_only: true, ..Scope::default() }, 3),
            (Scope { folder: Some("sub/".into()), ..Scope::default() }, 1),
            (Scope { tag: Some("#plan".into()), ..Scope::default() }, 1),
        ] {
            to_markdown_mcp::obsidian::vault::invalidate(dir.path());
            assert_eq!(run(scope)[0].tables[0].rows[0].cells[1], files);
        }
        assert!(analyze(dir.path(), &Scope { folder: Some("none".into()), ..Scope::default() }, None, cancel(), |_, _| {}).is_err());
        std::fs::remove_file(dir.path().join("tagged.md")).unwrap();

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
        assert_eq!(analyze(dir.path(), &Scope::default(), None, old, |_, _| {}).err().unwrap(), "cancelled");
    }
}
