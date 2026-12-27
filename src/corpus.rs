//! The words of every note of a vault, kept in memory while no file changes:
//! key terms, phrases, similar notes, topics and comparisons need them.

use crate::prose::{self, Format, Kind, Lang};
use crate::text_analysis::{percent, phrases_section, tenth, Open, Section, Table};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use to_markdown_mcp::obsidian::vault as obsidian;
use to_markdown_mcp::pipeline::LARGE_FILE_BYTES;

/// Between two sentences in the words of a note.
const END: u32 = u32::MAX;
/// Words in a row that are compared to find similar notes.
const SHINGLE: usize = 5;

pub struct Note {
    /// Relative to the vault, with `/`.
    pub path: String,
    pub lang: Lang,
    pub words: usize,
    pub ease: Option<f64>,
    pub properties: bool,
    pub modified: SystemTime,
    ids: Vec<u32>,
    /// Hash, words and line of the paragraphs worth comparing.
    paragraphs: Vec<(u64, usize, usize)>,
    pub links: Vec<prose::Link>,
}

#[derive(Default)]
pub struct Corpus {
    pub notes: Vec<Note>,
    vocab: Vec<String>,
    id_of: HashMap<String, u32>,
    /// The languages in which each word is common.
    common: Vec<u8>,
    /// Notes with each word, and with each pair of words when over one.
    df: Vec<u32>,
    pair_df: HashMap<u64, u32>,
}

fn hash<T: Hash + ?Sized>(value: &T) -> u64 { let mut h = std::hash::DefaultHasher::new(); value.hash(&mut h); h.finish() }
fn pair(a: u32, b: u32) -> u64 { u64::from(a) << 32 | u64::from(b) }

/// One part of the reading, with word numbers of its own.
#[derive(Default)]
struct Partial { notes: Vec<Note>, vocab: Vec<String>, id_of: HashMap<String, u32> }

impl Partial {
    fn add(&mut self, root: &Path, path: &str) {
        let file = root.join(path);
        let Ok(meta) = std::fs::metadata(&file) else { return };
        if meta.len() > LARGE_FILE_BYTES { return; }
        let Ok((text, _)) = crate::read_text_lossless(&file) else { return };
        let parts = prose::read(&text, Format::Markdown);
        let words = parts.all_words();
        let lang = Lang::detect(&words);
        let mut note = Note {
            path: path.to_string(), lang, words: words.len(), ease: prose::reading(&parts, lang).ease, properties: parts.properties,
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), ids: Vec::with_capacity(words.len() + words.len() / 8), paragraphs: Vec::new(), links: Vec::new(),
        };
        for block in &parts.blocks {
            let from = note.ids.len();
            for sentence in block.sentences() {
                for word in prose::words(sentence) {
                    let word = prose::normal(word);
                    let id = match self.id_of.get(&word) {
                        Some(id) => *id,
                        None => { let id = self.vocab.len() as u32; self.vocab.push(word.clone()); self.id_of.insert(word, id); id }
                    };
                    note.ids.push(id);
                }
                note.ids.push(END);
            }
            let count = note.ids[from..].iter().filter(|i| **i != END).count();
            if block.kind == Kind::Text && count >= 30 { note.paragraphs.push((hash(&block.shown().to_lowercase()), count, block.line)); }
        }
        note.links = parts.links;
        self.notes.push(note);
    }
}

type Kept = Option<(u64, Arc<Corpus>)>;
static KEPT: Mutex<Kept> = Mutex::new(None);

/// The words of the vault, read again only if a note changed.
pub fn get(root: &Path) -> Arc<Corpus> {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let mut files: Vec<(String, u64, Option<SystemTime>)> = crate::vault_metrics::vault_files(root).into_iter()
        .filter(|f| matches!(f.path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(), Some("md" | "markdown")))
        .map(|f| (relative(root, &f.path), f.size, std::fs::metadata(&f.path).and_then(|m| m.modified()).ok()))
        .collect();
    files.sort_unstable();
    let state = hash(&(root, &files));
    if let Some((of, corpus)) = kept.as_ref() { if *of == state { return corpus.clone(); } }
    *kept = None; // free it before the new one is built
    let paths: Vec<String> = files.into_iter().map(|f| f.0).collect();
    let corpus = Arc::new(build(root, &paths));
    *kept = Some((state, corpus.clone()));
    corpus
}

pub fn relative(root: &Path, path: &Path) -> String { path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/") }

fn build(root: &Path, paths: &[String]) -> Corpus {
    let next = AtomicUsize::new(0);
    let workers = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 8);
    let parts: Vec<Partial> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(|| {
            let mut part = Partial::default();
            while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) { part.add(root, path); }
            part
        })).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let mut c = Corpus::default();
    // Numbered in order, so the results do not depend on which thread read what.
    c.vocab = parts.iter().flat_map(|p| p.vocab.iter().cloned()).collect();
    c.vocab.sort_unstable();
    c.vocab.dedup();
    c.id_of = c.vocab.iter().enumerate().map(|(i, w)| (w.clone(), i as u32)).collect();
    for part in parts {
        let ids: Vec<u32> = part.vocab.iter().map(|word| c.id_of[word]).collect();
        for mut note in part.notes {
            for id in &mut note.ids { if *id != END { *id = ids[*id as usize]; } }
            c.notes.push(note);
        }
    }
    c.notes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    c.common = c.vocab.iter().map(|w| prose::common_in(w)).collect();
    c.df = vec![0; c.vocab.len()];
    let (mut words, mut pairs) = (HashSet::new(), HashSet::new());
    for note in &c.notes {
        words.clear();
        pairs.clear();
        words.extend(note.ids.iter().copied().filter(|i| *i != END));
        for id in &words { c.df[*id as usize] += 1; }
        pairs.extend(note.ids.windows(2).filter(|w| w[0] != END && w[1] != END && !c.is_common(w[0], note.lang) && !c.is_common(w[1], note.lang)).map(|w| pair(w[0], w[1])));
        for p in &pairs { *c.pair_df.entry(*p).or_default() += 1; }
    }
    c.pair_df.retain(|_, n| *n > 1);
    c.pair_df.shrink_to_fit();
    c
}

/// A word, or two that go together.
type Term = (u32, Option<u32>);

impl Corpus {
    fn is_common(&self, id: u32, lang: Lang) -> bool { self.common.get(id as usize).is_some_and(|bits| bits & lang.bits() != 0) }
    fn rarity(&self, notes_with: u32) -> f64 { ((self.notes.len() as f64 + 1.0) / (f64::from(notes_with) + 1.0)).ln() + 0.05 }

    /// What a text is about: words used often in it and seldom in the vault,
    /// with their weight and count. `extra`: words the vault does not have,
    /// numbered after its own.
    fn key_terms(&self, ids: &[u32], lang: Lang, extra: &[String], max: usize) -> Vec<(Term, f64, usize)> {
        let word = |id: u32| self.vocab.get(id as usize).unwrap_or_else(|| &extra[id as usize - self.vocab.len()]);
        let common = |id: u32| match self.common.get(id as usize) { Some(bits) => *bits, None => prose::common_in(word(id)) };
        // "de la" in a Spanish name tells nothing about an English text.
        let common = |id: u32| common(id) & lang.bits() != 0 || (common(id) != 0 && word(id).chars().count() < 4);
        let useful = |id: u32| id != END && !common(id) && word(id).chars().count() > 1;
        let mut words: HashMap<u32, usize> = HashMap::new();
        let mut pairs: HashMap<(u32, u32), usize> = HashMap::new();
        for id in ids.iter().filter(|i| useful(**i)) { *words.entry(*id).or_default() += 1; }
        for w in ids.windows(2) { if useful(w[0]) && useful(w[1]) && w[0] != w[1] { *pairs.entry((w[0], w[1])).or_default() += 1; } }
        let least = if ids.len() > 150 { 2 } else { 1 };
        pairs.retain(|_, n| *n > 1);
        // In "open port", neither word needs a row if it is seldom alone.
        for ((a, b), n) in &pairs { for id in [a, b] { if words.get(id).is_some_and(|all| n * 10 >= all * 7) { words.remove(id); } } }
        let mut terms: Vec<(Term, f64, usize)> = words.into_iter().filter(|(_, n)| *n >= least)
            .map(|(id, n)| ((id, None), n as f64 * self.rarity(self.df.get(id as usize).copied().unwrap_or(0)), n))
            .chain(pairs.into_iter().map(|((a, b), n)| ((a, Some(b)), n as f64 * self.rarity(self.pair_df.get(&pair(a, b)).copied().unwrap_or(1)), n)))
            .collect();
        terms.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        terms.truncate(max);
        terms
    }

    fn term(&self, t: Term, extra: &[String]) -> String {
        let word = |id: u32| self.vocab.get(id as usize).unwrap_or_else(|| &extra[id as usize - self.vocab.len()]).as_str();
        match t.1 { Some(b) => format!("{} {}", word(t.0), word(b)), None => word(t.0).to_string() }
    }
    fn notes_with(&self, t: Term) -> u32 {
        match t.1 { Some(b) => self.pair_df.get(&pair(t.0, b)).copied().unwrap_or(1), None => self.df.get(t.0 as usize).copied().unwrap_or(0) }
    }

    /// The words of a text that need not be in the vault: its numbers, and the new words.
    fn number(&self, content: &str, format: Format) -> (Vec<u32>, Vec<String>, Lang) {
        let parts = prose::read(content, format);
        let lang = Lang::detect(&parts.all_words());
        let (mut extra, mut new) = (Vec::new(), HashMap::new());
        let mut ids = Vec::new();
        for sentence in parts.blocks.iter().flat_map(|b| b.sentences()) {
            for word in prose::words(sentence).into_iter().map(prose::normal) {
                ids.push(self.id_of.get(&word).copied().unwrap_or_else(|| *new.entry(word.clone()).or_insert_with(|| { extra.push(word); (self.vocab.len() + extra.len() - 1) as u32 })));
            }
            ids.push(END);
        }
        (ids, extra, lang)
    }

    #[cfg(test)]
    fn note(&self, path: &str) -> Option<&Note> { self.notes.binary_search_by(|n| n.path.as_str().cmp(path)).ok().map(|i| &self.notes[i]) }
}

/// The key terms of a document, compared with the vault if there is one.
pub fn document_key_terms(root: Option<&Path>, content: &str, path: &str) -> Section {
    let corpus = root.map_or_else(|| Arc::new(Corpus::default()), get);
    let (ids, extra, lang) = corpus.number(content, Format::of(path));
    let columns: &[&'static str] = if corpus.notes.is_empty() { &["Term:code", "Weight:bar", "Count:number"] } else { &["Term:code", "Weight:bar", "Count:number", "Notes with it:number"] };
    let mut t = Table::new("", "Too little text to tell.", columns);
    let terms = corpus.key_terms(&ids, lang, &extra, 60);
    let top = terms.first().map_or(1.0, |t| t.1);
    for (term, weight, n) in terms {
        let name = corpus.term(term, &extra);
        let mut cells = vec![json!(name), tenth(weight * 100.0 / top), json!(n)];
        if !corpus.notes.is_empty() { cells.push(json!(corpus.notes_with(term))); }
        t.row(cells, Some(Open::Word(name)));
    }
    let about = if corpus.notes.is_empty() { "The most used words, without common ones. With a vault open, they are compared with its notes.".to_string() }
        else { format!("Words and pairs of words used more here than in the {} notes of the vault.", corpus.notes.len()) };
    Section::new("key-terms", "Content", "Key terms").note(about).table(t)
}

/// `chosen`: whether a note is in the part of the vault being analyzed.
pub fn vault_key_terms(c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Section {
    let mut found: HashMap<Term, (usize, usize)> = HashMap::new(); // notes, uses
    for note in c.notes.iter().filter(|n| chosen(&n.path)) {
        for (term, _, n) in c.key_terms(&note.ids, note.lang, &[], 10) { let f = found.entry(term).or_default(); f.0 += 1; f.1 += n; }
    }
    let mut rows: Vec<_> = found.into_iter().filter(|(_, f)| f.0 > 1).collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(1000);
    let mut t = Table::new("", "No term is important in more than one note.", &["Term:code", "Key term of notes:number", "Uses there:number", "Notes with it:number"]);
    for (term, (notes, uses)) in rows {
        let name = c.term(term, &[]);
        t.row(vec![json!(name), json!(notes), json!(uses), json!(c.notes_with(term))], Some(Open::Word(name)));
    }
    Section::new("key-terms", "Content", "Key terms").note("What the notes are about: how many notes have a term among their ten most typical ones.").table(t)
}

pub fn vault_phrases(c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Section {
    const LEAST: usize = 3;
    let notes: Vec<&Note> = c.notes.iter().filter(|n| chosen(&n.path)).collect();
    let mut pairs: HashMap<u64, usize> = HashMap::new();
    for n in &notes { for w in n.ids.windows(2) { if w[0] != END && w[1] != END { *pairs.entry(pair(w[0], w[1])).or_default() += 1; } } }
    // Three words are not more frequent than two of them.
    pairs.retain(|_, n| *n >= LEAST);
    let (mut two, mut three): (HashMap<u64, usize>, HashMap<[u32; 3], usize>) = Default::default();
    for n in &notes {
        let common = |id: u32| c.is_common(id, n.lang) || c.vocab[id as usize].chars().count() < 2;
        for w in n.ids.windows(2) { if w[0] != END && w[1] != END && !common(w[0]) && !common(w[1]) && pairs.contains_key(&pair(w[0], w[1])) { *two.entry(pair(w[0], w[1])).or_default() += 1; } }
        for w in n.ids.windows(3) {
            if w.contains(&END) || !pairs.contains_key(&pair(w[0], w[1])) || !pairs.contains_key(&pair(w[1], w[2])) || common(w[0]) || common(w[2]) { continue; }
            *three.entry([w[0], w[1], w[2]]).or_default() += 1;
        }
    }
    let word = |id: u32| c.vocab[id as usize].as_str();
    let mut rows: Vec<(String, usize)> = two.into_iter().filter(|(_, n)| *n >= LEAST).map(|(p, n)| (format!("{} {}", word((p >> 32) as u32), word(p as u32)), n))
        .chain(three.into_iter().filter(|(_, n)| *n >= LEAST).map(|(w, n)| (w.map(word).join(" "), n))).collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(1000);
    let mut s = phrases_section(rows);
    s.notes = vec![format!("The most used groups of two and three words, from {LEAST} uses up, at most 1,000.")];
    s
}

pub fn languages(c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Section {
    let mut by: BTreeMap<Lang, (usize, usize)> = BTreeMap::new();
    let mut list = Table::new("Notes", "No notes.", &["Note", "Language", "Words:number", "Reading ease:number"]);
    for n in c.notes.iter().filter(|n| chosen(&n.path)) {
        let e = by.entry(n.lang).or_default();
        e.0 += 1;
        e.1 += n.words;
        list.row(vec![json!(n.path), json!(n.lang.name()), json!(n.words), n.ease.map_or(json!(null), tenth)], Some(Open::Note { path: n.path.clone(), line: 1 }));
    }
    let all = list.rows.len();
    let mut t = Table::new("", "No notes.", &["Language", "Notes:number", "Share:percent", "Words:number"]);
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1 .0));
    for (lang, (notes, words)) in rows { t.row(vec![json!(lang.name()), json!(notes), percent(notes, all), json!(words)], Some(Open::Filter(lang.name().into()))); }
    Section::new("languages", "Overview", "Languages").note("Not known: too short, mostly lists or names, or another language. Reading ease is for English and Spanish; higher is easier.").table(t).table(list)
}

// ---- Health ----

/// The notes and files that links go to, and the links that go nowhere.
pub fn problems(root: &Path, c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Result<Section, String> {
    let index = obsidian::get_index(root).map_err(|e| e.to_string())?;
    let at = |n: &Note, line| Some(Open::Note { path: n.path.clone(), line });
    let mut broken = Table::new("Links to what does not exist", "None.", &["Note", "Link:code", "Line:number"]);
    let mut unclear = Table::new("Links that fit several notes", "None.", &["Note", "Link:code", "Line:number", "Fits:number"]);
    let mut linked: HashSet<String> = HashSet::new();
    for n in &c.notes {
        let shown = chosen(&n.path);
        for link in &n.links {
            let target = link.target.split(['#', '?']).next().unwrap_or_default().trim();
            if target.is_empty() || target.starts_with("//") || has_scheme(target) { continue; }
            let to = if link.wiki {
                match obsidian::resolve_target(&index, target, Some(&n.path)) {
                    obsidian::Resolution::Resolved(to) => Some(to),
                    obsidian::Resolution::Ambiguous(all) => {
                        if shown { unclear.row(vec![json!(n.path), json!(link.target), json!(link.line), json!(all.len())], at(n, link.line)); }
                        for to in all { linked.insert(to); }
                        continue;
                    }
                    // Files of kinds or in folders the index leaves out.
                    obsidian::Resolution::Broken => existing(root, &n.path, target),
                }
            } else { existing(root, &n.path, &crate::percent_decode(target)) };
            match to {
                Some(to) if to != n.path => { linked.insert(to); linked.insert(n.path.clone()); }
                Some(_) => {}
                None if shown => broken.row(vec![json!(n.path), json!(crate::percent_decode(&link.target)), json!(link.line)], at(n, link.line)),
                None => {}
            }
        }
    }
    let mut alone = Table::new("Notes without links to or from others", "None.", &["Note", "Words:number"]);
    let mut brief = Table::new("Notes under 50 words", "None.", &["Note", "Words:number"]);
    let mut bare = Table::new("Notes without properties", "None.", &["Note", "Words:number"]);
    for n in c.notes.iter().filter(|n| chosen(&n.path)) {
        let row = || vec![json!(n.path), json!(n.words)];
        if !linked.contains(&n.path) { alone.row(row(), at(n, 1)); }
        if n.words < 50 { brief.row(row(), at(n, 1)); }
        if !n.properties { bare.row(row(), at(n, 1)); }
    }
    let tables = vec![broken, unclear, alone, brief, bare];
    let found: usize = tables[..4].iter().map(|t| t.rows.len()).sum();
    Ok(Section { tables, ..Section::new("problems", "Health", format!("Problems ({found})")) }.note("Click a row to open the note there. Notes without properties are not counted as problems. Nothing is changed or deleted."))
}

fn has_scheme(target: &str) -> bool {
    // One letter is a Windows drive.
    target.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
}

/// The path in the vault of a link relative to a note or to the vault.
fn existing(root: &Path, from: &str, target: &str) -> Option<String> {
    let folder = from.rsplit_once('/').map_or("", |(d, _)| d);
    let target_path = target.trim_start_matches('/');
    let bases = if target.starts_with('/') { vec![""] } else { vec![folder, ""] };
    for base in bases {
        let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
        let mut outside = 0;
        for part in target_path.split('/') {
            match part { "" | "." => {}, ".." => if parts.pop().is_none() { outside += 1 }, p => parts.push(p) }
        }
        let path = parts.join("/");
        let full = (0..outside).fold(root.to_path_buf(), |p, _| p.join("..")).join(&path);
        if full.exists() { return Some(path); }
        let note = format!("{path}.md");
        if outside == 0 && root.join(&note).exists() { return Some(note); }
    }
    None
}

// ---- Similar notes ----

/// In order, each once.
fn shingles(note: &Note) -> Vec<u64> {
    let words: Vec<u32> = note.ids.iter().copied().filter(|i| *i != END).collect();
    let mut all: Vec<u64> = words.windows(SHINGLE).map(hash).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Groups of notes with 70% or more of the same text, each with how much its
/// notes share with the first.
fn similar_groups(notes: &[&Note]) -> Vec<Vec<(usize, f64)>> {
    // A sample of the shingles finds the pairs; all of them measure those.
    let mut notes_of: HashMap<u64, Vec<u32>> = HashMap::new();
    for (i, n) in notes.iter().enumerate().filter(|(_, n)| n.words >= 20) {
        let all = shingles(n);
        let every = (all.len() as u64 / 60).max(1);
        // The same choice in notes of about the same size: powers of two.
        let every = every.next_power_of_two();
        for s in all.into_iter().filter(|s| s % every == 0) { notes_of.entry(s).or_default().push(i as u32); }
    }
    let mut shared: HashMap<(u32, u32), u32> = HashMap::new();
    for list in notes_of.values() {
        // Of a text in very many notes, each with the next ones is enough to join them.
        let next = if list.len() > 60 { 5 } else { 60 };
        for (i, a) in list.iter().enumerate() { for b in list[i + 1..].iter().take(next) { *shared.entry((*a, *b)).or_default() += 1; } }
    }
    drop(notes_of);
    let mut group: Vec<usize> = (0..notes.len()).collect();
    fn top(group: &mut [usize], mut i: usize) -> usize { while group[i] != i { group[i] = group[group[i]]; i = group[i]; } i }
    let mut kept: HashMap<u32, Vec<u64>> = HashMap::new();
    let mut pairs: Vec<_> = shared.into_iter().filter(|(_, n)| *n >= 5).map(|(p, _)| p).collect();
    pairs.sort_unstable();
    for (a, b) in pairs {
        let (x, y) = (notes[a as usize].words, notes[b as usize].words);
        if x.min(y) * 10 < x.max(y) * 7 { continue; }
        for i in [a, b] { kept.entry(i).or_insert_with(|| shingles(notes[i as usize])); }
        if alike(&kept[&a], &kept[&b]) >= 0.7 {
            let (a, b) = (top(&mut group, a as usize), top(&mut group, b as usize));
            group[a.max(b)] = a.min(b);
        }
    }
    let mut chains: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..notes.len() { let t = top(&mut group, i); chains.entry(t).or_default().push(i); }
    // A is like B and B like C, but C need not be like A: every note of a group is like its first.
    let mut groups = Vec::new();
    for chain in chains.into_values().filter(|c| c.len() > 1) {
        let mut own: Vec<(Vec<u64>, Vec<(usize, f64)>)> = Vec::new();
        for i in chain {
            let words = kept.remove(&(i as u32)).unwrap_or_else(|| shingles(notes[i]));
            match own.iter_mut().find_map(|(first, g)| Some(alike(first, &words)).filter(|a| *a >= 0.7).map(|a| (g, a))) {
                Some((g, a)) => g.push((i, a)),
                None => own.push((words, vec![(i, 1.0)])),
            }
        }
        groups.extend(own.into_iter().map(|(_, g)| g).filter(|g| g.len() > 1));
    }
    groups
}

/// The part of all their shingles, both in order, that two notes share.
fn alike(a: &[u64], b: &[u64]) -> f64 {
    // Too different in size to share so much.
    if a.len().min(b.len()) * 10 < a.len().max(b.len()) * 7 { return 0.0; }
    let (mut i, mut j, mut both) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) { std::cmp::Ordering::Less => i += 1, std::cmp::Ordering::Greater => j += 1, _ => { both += 1; i += 1; j += 1; } }
    }
    both as f64 / (a.len() + b.len() - both).max(1) as f64
}

pub fn similar(root: &Path, c: &Corpus, chosen: &dyn Fn(&str) -> bool) -> Section {
    let notes: Vec<&Note> = c.notes.iter().filter(|n| chosen(&n.path)).collect();
    let groups = similar_groups(&notes);
    let mut t = Table::new("Nearly equal notes", "None.", &["Group:number", "Note", "Words:number", "Same text as the first:percent"]);
    for (i, g) in groups.iter().enumerate() {
        for (n, share) in g {
            let note = notes[*n];
            let open = if *n == g[0].0 { Open::Note { path: note.path.clone(), line: 1 } } else { Open::Compare(notes[g[0].0].path.clone(), note.path.clone()) };
            t.row(vec![json!(i + 1), json!(note.path), json!(note.words), tenth(share * 100.0)], Some(open));
        }
    }
    let mut places: HashMap<u64, (usize, Vec<(&str, usize)>)> = HashMap::new();
    for n in &notes {
        for (h, words, line) in &n.paragraphs {
            let p = places.entry(*h).or_insert((*words, Vec::new()));
            if p.1.last().is_none_or(|(path, _)| *path != n.path) { p.1.push((&n.path, *line)); }
        }
    }
    let mut repeated: Vec<_> = places.into_values().filter(|(_, l)| l.len() > 1).collect();
    repeated.sort_unstable_by(|a, b| (b.0 * b.1.len()).cmp(&(a.0 * a.1.len())).then_with(|| a.1.cmp(&b.1)));
    let mut p = Table::new("Paragraphs of 30 words or more found in several notes", "None.", &["Paragraph", "Words:number", "Notes:number"]);
    for (words, list) in repeated.into_iter().take(1000) {
        let text = crate::read_text_lossless(&root.join(list[0].0)).ok().and_then(|(t, _)| t.lines().nth(list[0].1 - 1).map(|l| l.trim().chars().take(160).collect::<String>())).unwrap_or_default();
        p.row(vec![json!(text), json!(words), json!(list.len())], Some(Open::Notes(list.into_iter().map(|(p, l)| (p.to_string(), l)).collect())));
    }
    Section::new("similar", "Health", format!("Similar ({})", groups.len()))
        .note("Notes with 70% or more of the same text. Click the first of a group to open it, and another to see how it differs from the first. Nothing is changed or deleted.").table(t).table(p)
}

// ---- Comparison ----

/// The words typical of some notes, and those they lack, against others.
fn compare(c: &Corpus, ours: &[&Note], others: &[&Note], about: String) -> Section {
    let count = |notes: &[&Note]| {
        let mut all: HashMap<u32, (usize, usize)> = HashMap::new(); // uses, notes
        let mut seen = HashSet::new();
        for n in notes {
            seen.clear();
            for id in n.ids.iter().filter(|i| **i != END && !c.is_common(**i, n.lang) && c.vocab[**i as usize].chars().count() > 1) {
                let e = all.entry(*id).or_default();
                e.0 += 1;
                if seen.insert(*id) { e.1 += 1; }
            }
        }
        all
    };
    let (a, b) = (count(ours), count(others));
    let total = |m: &HashMap<u32, (usize, usize)>| m.values().map(|v| v.0).sum::<usize>().max(1) as f64;
    let (ta, tb) = (total(&a), total(&b));
    let mut scored: Vec<(f64, u32, usize, usize)> = a.keys().chain(b.keys().filter(|k| !a.contains_key(k))).map(|id| {
        let (x, y) = (a.get(id).map_or(0, |v| v.0), b.get(id).map_or(0, |v| v.0));
        // Log-likelihood: how surprising the difference is for texts of these sizes.
        let expected = (x + y) as f64 / (ta + tb);
        let part = |n: usize, t: f64| if n == 0 { 0.0 } else { n as f64 * (n as f64 / (t * expected)).ln() };
        let g = 2.0 * (part(x, ta) + part(y, tb));
        (if x as f64 / ta >= y as f64 / tb { g } else { -g }, *id, x, y)
    }).collect();
    scored.sort_unstable_by(|p, q| q.0.total_cmp(&p.0).then(p.1.cmp(&q.1)));
    let per = |n: usize, t: f64| tenth(n as f64 * 10_000.0 / t);
    let columns = &["Word:code", "Uses here:number", "Per 10,000 here:number", "Per 10,000 there:number"];
    let mut typical = Table::new("Typical here", "Nothing stands out.", columns);
    let mut missing = Table::new("Common there, missing or rare here", "Nothing is missing.", columns);
    let row = |(_, id, x, y): &(f64, u32, usize, usize)| (vec![json!(c.vocab[*id as usize]), json!(x), per(*x, ta), per(*y, tb)], Some(Open::Word(c.vocab[*id as usize].clone())));
    for s in scored.iter().filter(|s| s.0 > 3.84 && s.2 > 1).take(100) { let (cells, open) = row(s); typical.row(cells, open); }
    // A word of one other note says nothing about the rest.
    let several = |s: &&(f64, u32, usize, usize)| b.get(&s.1).is_some_and(|v| v.1 >= (others.len() / 10).clamp(2, 20));
    for s in scored.iter().rev().filter(|s| s.0 < 0.0).filter(several).take(100) { let (cells, open) = row(s); missing.row(cells, open); }
    Section::new("compared", "Content", "Compare").note(about).table(typical).table(missing)
}

/// A folder or a tag against the rest of the vault.
pub fn compare_part(c: &Corpus, name: &str, chosen: &dyn Fn(&str) -> bool) -> Result<Section, String> {
    let (ours, others): (Vec<&Note>, Vec<&Note>) = c.notes.iter().partition(|n| chosen(&n.path));
    if ours.is_empty() { return Err(format!("No notes in {name}")); }
    if others.is_empty() { return Err(format!("All notes are in {name}: nothing to compare with")); }
    let about = format!("{name}: {} notes, against the other {} of the vault.", ours.len(), others.len());
    Ok(compare(c, &ours, &others, about))
}

/// A note against the 30 notes most like it: against the whole vault, all it
/// does not deal with would be missing.
pub fn compare_note(c: &Corpus, path: &str) -> Result<Section, String> {
    let i = c.notes.binary_search_by(|n| n.path.as_str().cmp(path)).map_err(|_| "Not a note of this vault")?;
    let vectors = c.vectors(40);
    let mut near: Vec<(f64, usize)> = vectors.iter().enumerate().filter(|(j, _)| *j != i).map(|(j, v)| (dot(&vectors[i], v), j)).filter(|n| n.0 > 0.02).collect();
    near.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    near.truncate(30);
    if near.is_empty() { return Err("No other note is about the same".into()); }
    let others: Vec<&Note> = near.iter().map(|(_, j)| &c.notes[*j]).collect();
    let mut s = compare(c, &[&c.notes[i]], &others, format!("{path}, against the {} notes most like it.", others.len()));
    let mut t = Table::new("The notes most like it", "", &["Note", "Likeness:percent"]);
    for (like, j) in near { t.row(vec![json!(c.notes[j].path), tenth(like * 100.0)], Some(Open::Note { path: c.notes[j].path.clone(), line: 1 })); }
    s.tables.push(t);
    Ok(s)
}

// ---- Topics ----

fn dot(a: &[(u32, f32)], b: &[(u32, f32)]) -> f64 {
    let (mut i, mut j, mut sum) = (0, 0, 0.0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) { std::cmp::Ordering::Less => i += 1, std::cmp::Ordering::Greater => j += 1, _ => { sum += f64::from(a[i].1 * b[j].1); i += 1; j += 1; } }
    }
    sum
}

pub struct Topic { pub name: String, /** Positions in `Corpus::notes`. */ pub notes: Vec<usize>, /** Other topics, and how alike. */ pub near: Vec<(usize, f64)> }

impl Corpus {
    /// The weights of the most typical words of each note, by word and of length 1.
    fn vectors(&self, max: usize) -> Vec<Vec<(u32, f32)>> {
        // In a few notes, a subject can be in most of them.
        let often = if self.notes.len() < 40 { self.notes.len() } else { self.notes.len() / 3 } as u32;
        self.notes.iter().map(|n| {
            let mut counts: HashMap<u32, usize> = HashMap::new();
            for id in n.ids.iter().filter(|i| **i != END) { *counts.entry(*id).or_default() += 1; }
            let mut v: Vec<(u32, f32)> = counts.into_iter()
                // Words of one note join nothing; those of a third of all tell nothing.
                .filter(|(id, _)| { let df = self.df[*id as usize]; df > 1 && df <= often && !self.is_common(*id, n.lang) && self.vocab[*id as usize].chars().count() > 2 })
                .map(|(id, count)| (id, ((1.0 + (count as f64).ln()) * self.rarity(self.df[id as usize])) as f32)).collect();
            v.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            v.truncate(max);
            let length = v.iter().map(|x| x.1 * x.1).sum::<f32>().sqrt();
            for x in &mut v { x.1 /= length; }
            v.sort_unstable_by_key(|x| x.0);
            v
        }).collect()
    }

    /// Groups of notes about the same (spherical k-means), the largest first.
    pub fn topics(&self) -> Vec<Topic> {
        let vectors = self.vectors(30);
        let used: Vec<usize> = (0..vectors.len()).filter(|i| !vectors[*i].is_empty()).collect();
        if used.len() < 4 { return Vec::new(); }
        let k = ((used.len() as f64 / 2.0).sqrt().round() as usize).clamp(2, 40);
        let like = |center: &HashMap<u32, f32>, v: &[(u32, f32)]| v.iter().filter_map(|(id, w)| Some(center.get(id)? * w)).sum::<f32>();

        // Start from notes far from each other, always the same ones.
        let mut random = 0x9e37_79b9_7f4a_7c15u64;
        let mut centers: Vec<HashMap<u32, f32>> = vec![vectors[used[used.len() / 2]].iter().copied().collect()];
        let mut nearest = vec![0f32; used.len()];
        while centers.len() < k {
            let last = centers.last().unwrap();
            for (n, i) in nearest.iter_mut().zip(&used) { *n = n.max(like(last, &vectors[*i])); }
            let total: f64 = nearest.iter().map(|n| f64::from((1.0 - n).max(0.0)).powi(2)).sum();
            random ^= random << 13; random ^= random >> 7; random ^= random << 17;
            let mut left = (random >> 11) as f64 / (1u64 << 53) as f64 * total;
            let pick = nearest.iter().position(|n| { left -= f64::from((1.0 - n).max(0.0)).powi(2); left <= 0.0 }).unwrap_or(0);
            centers.push(vectors[used[pick]].iter().copied().collect());
        }
        let mut of = vec![usize::MAX; used.len()];
        for _ in 0..15 {
            let mut moved = 0;
            for (t, i) in of.iter_mut().zip(&used) {
                let best = (0..centers.len()).map(|c| (like(&centers[c], &vectors[*i]), std::cmp::Reverse(c))).max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))).unwrap();
                let best = if best.0 > 0.0 { best.1 .0 } else { usize::MAX };
                if best != *t { *t = best; moved += 1; }
            }
            for c in &mut centers { c.clear(); }
            for (t, i) in of.iter().zip(&used) { if *t != usize::MAX { for (id, w) in &vectors[*i] { *centers[*t].entry(*id).or_default() += w; } } }
            for c in &mut centers { let length = c.values().map(|w| w * w).sum::<f32>().sqrt().max(1e-9); for w in c.values_mut() { *w /= length; } }
            if moved * 200 < used.len() { break; }
        }
        let mut groups: Vec<(Vec<usize>, usize)> = (0..centers.len()).map(|c| (of.iter().zip(&used).filter(|(t, _)| **t == c).map(|(_, i)| *i).collect(), c)).filter(|(n, _): &(Vec<usize>, usize)| !n.is_empty()).collect();
        groups.sort_by_key(|g| (std::cmp::Reverse(g.0.len()), g.1));
        groups.iter().enumerate().map(|(g, (notes, c))| {
            let mut words: Vec<_> = centers[*c].iter().collect();
            words.sort_unstable_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
            let name = words.iter().take(3).map(|(id, _)| self.vocab[**id as usize].as_str()).collect::<Vec<_>>().join(" · ");
            let mut near: Vec<(usize, f64)> = groups.iter().enumerate().filter(|(h, _)| *h != g)
                .map(|(h, (_, d))| (h, centers[*c].iter().filter_map(|(id, w)| Some(f64::from(centers[*d].get(id)? * w))).sum())).filter(|n| n.1 > 0.08).collect();
            near.sort_unstable_by(|a: &(usize, f64), b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            near.truncate(2);
            Topic { name, notes: notes.clone(), near }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, String)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        dir
    }
    fn built(dir: &tempfile::TempDir) -> Corpus {
        let mut paths: Vec<String> = crate::vault_metrics::vault_files(dir.path()).iter().map(|f| relative(dir.path(), &f.path)).filter(|p| p.ends_with(".md")).collect();
        paths.sort();
        build(dir.path(), &paths)
    }
    fn first(t: &Table) -> Vec<String> { t.rows.iter().map(|r| r.cells[0].as_str().unwrap().to_string()).collect() }
    const ALL: &dyn Fn(&str) -> bool = &|_| true;

    #[test]
    fn key_terms_are_typical_of_the_text() {
        let mut files: Vec<(String, String)> = (0..20).map(|i| (format!("n{i}.md"), format!("The system has a user and the system is number{i} for the user."))).collect();
        files.push(("fire.md".into(), "The firewall of the system has an open port. An open port of the firewall is for the user. The open port is bad.".into()));
        let v = vault(&files.iter().map(|(n, t)| (n.as_str(), t.clone())).collect::<Vec<_>>());
        let c = built(&v);
        let n = c.note("fire.md").unwrap();
        let terms: Vec<String> = c.key_terms(&n.ids, n.lang, &[], 3).into_iter().map(|t| c.term(t.0, &[])).collect();
        assert_eq!(terms[..2], ["open port", "firewall"]);
        // Words the vault does not have.
        let s = document_key_terms(Some(v.path()), "The quasar and the user: a quasar is a user of the system, says the quasar.", "x.md");
        assert_eq!(first(&s.tables[0])[0], "quasar");
        let s = document_key_terms(None, "Quasar and quasar and pulsar.", "x.md");
        assert_eq!(first(&s.tables[0])[0], "quasar");
        assert_eq!(first(&vault_phrases(&c, ALL).tables[0]), ["open port"]);
    }

    #[test]
    fn links_and_health() {
        let v = vault(&[
            ("a.md", "---\nk: v\n---\n[[b]] [[gone]] [x](sub/c.md) [y](sub/none.md#t) [w](https://e.org/z.md) [m](mailto:a@b.c) ![[p.png]] `[[code]]` [s](#here) [t](<sub/d e.md>)".into()),
            ("b.md", "x".into()), ("sub/c.md", "[up](../a.md) [root](/b.md)".into()), ("sub/d e.md", "x".into()), ("alone.md", "x".into()), ("p.png", "x".into()),
        ]);
        let s = problems(v.path(), &built(&v), ALL).unwrap();
        let broken: Vec<_> = s.tables[0].rows.iter().map(|r| r.cells[1].as_str().unwrap()).collect();
        assert_eq!(broken, ["gone", "sub/none.md#t"]);
        assert_eq!(first(&s.tables[2]), ["alone.md"]);
        assert_eq!(s.tables[3].rows.len(), 5);
        assert_eq!(s.tables[4].rows.len(), 4);
    }

    #[test]
    fn similar_notes_and_paragraphs() {
        let text = |from: usize| (from..from + 120).map(|i| format!("word{}x", i * 7 % 1000)).collect::<Vec<_>>().join(" ");
        let v = vault(&[
            ("a.md", format!("{}.", text(0))), ("b.md", format!("{} and one more.", text(0))), ("c.md", format!("{}.", text(500))),
            ("d.md", format!("Other start.\n\n{}.", text(0))),
        ]);
        let c = built(&v);
        let s = similar(v.path(), &c, ALL);
        let notes: Vec<_> = s.tables[0].rows.iter().map(|r| r.cells[1].as_str().unwrap()).collect();
        assert_eq!(notes, ["a.md", "b.md", "d.md"]);
        assert_eq!(s.tables[1].rows.len(), 1);
        assert_eq!(s.tables[1].rows[0].cells[2], 2);
        assert!(matches!(&s.tables[1].rows[0].open, Some(Open::Notes(l)) if l[1] == ("d.md".to_string(), 3)));
    }

    #[test]
    fn topics_and_comparison() {
        let mut files = Vec::new();
        for i in 0..12 {
            files.push((format!("cook/r{i}.md"), format!("Bake the bread in the oven with flour and yeast. The dough rests, then the oven bakes the bread. Recipe{i}")));
            files.push((format!("net/r{i}.md"), format!("The router sends a packet to the network. The firewall of the network drops the packet from the router. Host{i}")));
        }
        files.push(("net/odd.md".into(), "The router and the network and the packet are here for all of you to see in the garden.".into()));
        let v = vault(&files.iter().map(|(n, t)| (n.as_str(), t.clone())).collect::<Vec<_>>());
        let c = built(&v);
        let topics = c.topics();
        assert!(topics.iter().all(|t| t.notes.iter().map(|n| c.notes[*n].path.split('/').next().unwrap()).collect::<HashSet<_>>().len() == 1), "{:?}", topics.iter().map(|t| &t.name).collect::<Vec<_>>());
        assert_eq!(topics.iter().map(|t| t.notes.len()).sum::<usize>(), 25);
        let s = compare_part(&c, "cook", &|p| p.starts_with("cook/")).unwrap();
        assert!(first(&s.tables[0]).contains(&"bread".to_string()) && !first(&s.tables[0]).contains(&"router".to_string()));
        assert!(first(&s.tables[1]).contains(&"router".to_string()));
        let s = compare_note(&c, "net/odd.md").unwrap();
        assert!(first(&s.tables[1]).contains(&"firewall".to_string()), "{:?}", first(&s.tables[1]));
        assert!(compare_part(&c, "x", &|_| false).is_err());
    }

    #[test]
    fn a_chain_of_changes_is_not_one_group() {
        // Each has 88 of the 100 words of the one before.
        let files: Vec<(String, String)> = (0..8).map(|n| (format!("n{n}.md"), (n * 12..n * 12 + 100).map(|i| format!("word{i}x")).collect::<Vec<_>>().join(" "))).collect();
        let v = vault(&files.iter().map(|(n, t)| (n.as_str(), t.clone())).collect::<Vec<_>>());
        let s = similar(v.path(), &built(&v), ALL);
        assert_eq!(s.label, "Similar (4)");
        assert!(s.tables[0].rows.iter().all(|r| r.cells[3].as_f64().unwrap() >= 70.0));
    }

    #[test]
    fn many_equal_notes_are_one_group() {
        let text = (0..80).map(|i| format!("word{i}x")).collect::<Vec<_>>().join(" ");
        let files: Vec<(String, String)> = (0..150).map(|i| (format!("n{i}.md"), format!("{text} number{i}."))).collect();
        let v = vault(&files.iter().map(|(n, t)| (n.as_str(), t.clone())).collect::<Vec<_>>());
        let (a, b) = (built(&v), built(&v));
        assert_eq!(a.vocab, b.vocab);
        let s = similar(v.path(), &a, ALL);
        assert_eq!(s.label, "Similar (1)");
        assert_eq!(s.tables[0].rows.len(), 150);
    }

    #[test]
    fn read_again_after_a_change() {
        let v = vault(&[("a.md", "one two".into())]);
        let a = get(v.path());
        assert!(Arc::ptr_eq(&a, &get(v.path())));
        std::fs::write(v.path().join("b.md"), "three").unwrap();
        assert_eq!(get(v.path()).notes.len(), 2);
    }
}
