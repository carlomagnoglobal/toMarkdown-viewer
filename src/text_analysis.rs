//! Text analysis of one document, and the form in which an analysis is sent
//! to the window: sections with tables that can be sorted and clicked.

use crate::prose::{self, Format, Kind, Lang, Parts};
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use to_markdown_mcp::textmetrics::{analyze_text, TokenizerSpec};

const WORDS_PER_MINUTE: usize = 200;
/// A sentence of more words is hard to follow.
const LONG_SENTENCE: usize = 30;
const LONG_PARAGRAPH: usize = 150;
const LONG_SECTION: usize = 800;

/// One tab. `id` also tells the window which controls to add.
#[derive(Serialize, Debug)]
pub struct Section {
    pub id: &'static str,
    pub group: &'static str,
    pub label: String,
    /// Shown above the tables, one paragraph each.
    pub notes: Vec<String>,
    pub tables: Vec<Table>,
}

#[derive(Serialize, Debug, Default)]
pub struct Table {
    pub title: String,
    /// What to say without rows.
    pub none: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
}

#[derive(Serialize, Debug, Clone, Copy)]
pub struct Column { name: &'static str, kind: &'static str }

#[derive(Serialize, Debug)]
pub struct Row {
    pub cells: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
}

/// What a click on a row does.
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Open {
    /// Every place of a word or phrase.
    Word(String),
    /// A place in the open document.
    Line { line: usize, text: String },
    /// A note of the vault.
    Note { path: String, line: usize },
    /// The places of a text in several notes.
    Notes(Vec<(String, usize)>),
    /// Two notes side by side.
    Compare(String, String),
    /// Show only these rows of the next table.
    Filter(String),
    /// Analyze only this folder.
    Folder(String),
}

impl Section {
    pub fn new(id: &'static str, group: &'static str, label: impl Into<String>) -> Self { Section { id, group, label: label.into(), notes: Vec::new(), tables: Vec::new() } }
    pub fn note(mut self, text: impl Into<String>) -> Self { self.notes.push(text.into()); self }
    pub fn table(mut self, table: Table) -> Self { self.tables.push(table); self }
}

impl Table {
    /// `columns`: "Name:kind", the kind being number, percent, size, bar or (without) text.
    pub fn new(title: impl Into<String>, none: &str, columns: &[&'static str]) -> Self {
        let columns = columns.iter().map(|c| c.split_once(':').map_or(Column { name: c, kind: "text" }, |(name, kind)| Column { name, kind })).collect();
        Table { title: title.into(), none: none.into(), columns, rows: Vec::new() }
    }
    pub fn row(&mut self, cells: Vec<Value>, open: Option<Open>) {
        debug_assert_eq!(cells.len(), self.columns.len());
        self.rows.push(Row { cells, open });
    }
}

pub fn percent(part: usize, all: usize) -> Value { json!((part as f64 * 1000.0 / all.max(1) as f64).round() / 10.0) }
pub fn tenth(n: f64) -> Value { json!((n * 10.0).round() / 10.0) }

pub fn ranked<K: Ord>(counts: HashMap<K, usize>) -> Vec<(K, usize)> {
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// Item, count and share.
pub fn counts_table(rows: &[(String, usize)], total: usize) -> Table {
    let mut t = Table::new("", "Nothing to count.", &["Item:code", "Count:number", "Share:percent"]);
    for (item, n) in rows { t.row(vec![json!(item), json!(n), percent(*n, total)], None); }
    t
}

/// How often each word is in the prose, and in the whole text split at spaces.
/// `rows`: word, in the prose, everywhere.
pub fn words_table(mut rows: Vec<(String, usize, usize)>, prose_total: usize, max: usize) -> (Table, usize) {
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
    let all = rows.len();
    rows.truncate(max);
    let mut t = Table::new("", "No words.", &["Word:code", "In the text:number", "With code and links:number", "Share of the text:percent"]);
    for (word, prose, everywhere) in rows {
        t.row(vec![json!(word), json!(prose), json!(everywhere), percent(prose, prose_total)], Some(Open::Word(word)));
    }
    (t, all)
}

pub fn join_counts(prose: HashMap<String, usize>, everywhere: HashMap<String, usize>) -> Vec<(String, usize, usize)> {
    let mut all: HashMap<String, (usize, usize)> = everywhere.into_iter().map(|(w, n)| (w, (0, n))).collect();
    for (w, n) in prose { all.entry(w).or_default().0 = n; }
    // A word in the prose can be a part of what stands between two spaces.
    all.into_iter().map(|(w, (p, e))| (w, p, e.max(p))).collect()
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max { return text.to_string(); }
    text.chars().take(max).collect::<String>().trim_end().to_string() + "…"
}

fn minutes(words: usize) -> Value { tenth(words as f64 / WORDS_PER_MINUTE as f64) }

/// All sections but the key terms, which need the vault.
pub fn document(content: &str, path: &str) -> Result<Vec<Section>, String> {
    let format = Format::of(path);
    let parts = prose::read(content, format);
    let words = parts.all_words();
    let lang = Lang::detect(&words);
    let openai = analyze_text(content, &TokenizerSpec::OpenAi { model: "gpt-4o".into() }).map_err(|e| e.to_string())?;
    let claude = analyze_text(content, &TokenizerSpec::Anthropic).map_err(|e| e.to_string())?;

    let mut prose_counts: HashMap<String, usize> = HashMap::new();
    for w in &words { *prose_counts.entry(w.clone()).or_default() += 1; }
    let distinct = openai.word_freq.len();
    let (words_t, listed) = words_table(join_counts(prose_counts, openai.word_freq.into_iter().collect()), words.len(), usize::MAX);
    let names = names(&parts);
    let hints = hints(&parts, lang);
    let found: usize = hints.tables.iter().map(|t| t.rows.len()).sum();

    let mut summary = Table::new("", "", &["Measure", "Value"]);
    let mut add = |name: &str, value: Value| summary.row(vec![json!(name), value], None);
    add("Words", json!(openai.words));
    add("· in the text", json!(words.len()));
    add("· in code", json!(parts.code_words));
    add("· symbols, numbers, links and properties", json!(openai.words.saturating_sub(words.len() + parts.code_words)));
    add("Distinct words", json!(distinct));
    add("Characters", json!(openai.chars));
    add("Spaces", json!(openai.spaces));
    add("OpenAI tokens", if openai.exact { json!(openai.tokens) } else { json!(format!("{} (estimated)", openai.tokens)) });
    add("Anthropic/Claude tokens", json!(format!("~{}", claude.tokens)));
    add("Tokenization", json!(openai.method));
    add("Language", json!(lang.name()));
    let reading = prose::reading(&parts, lang);
    add("Sentences", json!(reading.sentences));
    add("Words per sentence", tenth(reading.average()));
    add("Reading ease", json!(ease_text(reading.ease, lang)));
    add("Reading time", json!(format!("{} min", minutes(words.len()))));

    Ok(vec![
        Section::new("summary", "Overview", "Summary").table(summary),
        structure(&parts),
        Section::new("words", "Content", format!("Words ({listed})")).table(words_t),
        Section::new("characters", "Content", format!("Characters ({})", openai.char_freq.len())).table(counts_table(&openai.char_freq, openai.chars)),
        Section::new("key-terms", "Content", "Key terms"),
        phrases(&parts, lang),
        names,
        { let label = format!("Writing hints ({found})"); Section { label, ..hints } },
        Section::new("tokens", "Tokens", format!("Tokens ({})", openai.token_freq.len())).table(counts_table(&openai.token_freq, openai.tokens)),
        ai_size(content, &parts, openai.tokens),
    ])
}

pub fn ease_text(ease: Option<f64>, lang: Lang) -> String {
    match ease {
        Some(e) => format!("{e:.1} · {} ({} formula)", prose::ease_name(e, lang), prose::formula(lang)),
        None => "Not available: only for English and Spanish text".into(),
    }
}

/// For the Document Statistics window.
pub fn statistics(content: &str, path: &str) -> Value {
    let parts = prose::read(content, Format::of(path));
    let words = parts.all_words();
    let lang = Lang::detect(&words);
    let r = prose::reading(&parts, lang);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for w in &words { *counts.entry(w).or_default() += 1; }
    let distinct = counts.len();
    counts.retain(|w, _| w.chars().count() > 2 && prose::common_in(w) & lang.bits() == 0);
    let top: Vec<Value> = ranked(counts).into_iter().take(15).map(|(w, n)| json!({ "word": w, "count": n })).collect();
    json!({
        "language": lang.name(), "ease": ease_text(r.ease, lang), "grade": r.grade, "words": words.len(), "distinct_words": distinct,
        "sentences": r.sentences, "avg_sentence_length": r.average(), "top_words": top,
    })
}

fn structure(parts: &Parts) -> Section {
    let total = parts.word_count();
    let mut s = Section::new("structure", "Overview", "Structure");
    let mut t = Table::new("", "No headings.", &["Heading", "Level:number", "Words:number", "Minutes:number", "Share:percent", "Note"]);
    let mut rows: Vec<(String, u8, usize, usize)> = Vec::new(); // title, level, line, words
    let mut intro = 0;
    for b in &parts.blocks {
        match b.kind {
            Kind::Heading(level) => rows.push((b.shown(), level, b.line, 0)),
            _ => match rows.last_mut() { Some(r) => r.3 += b.words().len(), None => intro += b.words().len() },
        }
    }
    if intro > 0 && !rows.is_empty() { t.row(vec![json!("(before the first heading)"), json!(0), json!(intro), minutes(intro), percent(intro, total), json!("")], None); }
    let (mut before, mut problems) = (0, 0);
    for (i, (title, level, line, words)) in rows.iter().enumerate() {
        let mut notes = Vec::new();
        if before > 0 && *level > before + 1 { notes.push(format!("Skips from level {before} to {level}")); }
        if *words > LONG_SECTION { notes.push("Very long: subheadings would help".to_string()); }
        if title.is_empty() { notes.push("Empty heading".into()); }
        // A heading with subheadings can go without text of its own.
        if *words == 0 && rows.get(i + 1).is_none_or(|next| next.1 <= *level) { notes.push("No text".into()); }
        problems += notes.len();
        before = *level;
        let shown = format!("{}{}", "\u{2003}".repeat(level.saturating_sub(1).into()), title);
        t.row(vec![json!(shown), json!(level), json!(words), minutes(*words), percent(*words, total), json!(notes.join(" · "))], Some(Open::Line { line: *line, text: title.clone() }));
    }
    if !rows.is_empty() {
        s = s.note(format!("{} headings, {} to look at. Words are those between a heading and the next one.", rows.len(), problems));
    }
    s.table(t)
}

fn phrases(parts: &Parts, lang: Lang) -> Section {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for sentence in parts.blocks.iter().flat_map(|b| b.sentences()) {
        let words: Vec<String> = prose::words(sentence).into_iter().map(prose::normal).collect();
        let common = |w: &String| prose::common_in(w) & lang.bits() != 0 || w.chars().count() < 2;
        for n in [2, 3] {
            for group in words.windows(n) {
                if !common(&group[0]) && !common(&group[n - 1]) { *counts.entry(group.join(" ")).or_default() += 1; }
            }
        }
    }
    counts.retain(|_, n| *n > 1);
    phrases_section(ranked(counts))
}

pub fn phrases_section(rows: Vec<(String, usize)>) -> Section {
    let mut t = Table::new("", "No group of words is repeated.", &["Phrase:code", "Words:number", "Count:number"]);
    let label = format!("Phrases ({})", rows.len());
    for (phrase, n) in rows { t.row(vec![json!(phrase), json!(phrase.split(' ').count()), json!(n)], Some(Open::Word(phrase))); }
    Section::new("phrases", "Content", label).note("Groups of two and three words used more than once.").table(t)
}

static DATES: Lazy<fancy_regex::Regex> = Lazy::new(|| {
    let months = "jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?|enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre";
    fancy_regex::Regex::new(&format!(r"(?i)\b(?:\d{{4}}-\d\d?-\d\d?|\d\d?[/.]\d\d?[/.](?:\d{{4}}|\d\d)|\d\d?(?:st|nd|rd|th)?\s+(?:de\s+|of\s+)?(?:{months})\.?(?:,?\s+(?:de\s+|del\s+)?\d{{4}})?|(?:{months})\.?\s+\d\d?(?:st|nd|rd|th)?(?:,?\s+\d{{4}})?|(?:{months})\s+(?:de\s+)?\d{{4}})\b")).unwrap()
});
static AMOUNTS: Lazy<fancy_regex::Regex> = Lazy::new(|| {
    fancy_regex::Regex::new(r"(?:(?:US|RD|MX|C|A)?[$€£¥]\s?\d[\d.,]*(?:\s?(?:million|billion|millones|[kKMB])\b)?|\b\d[\d.,]*\s?(?:€|£|%|(?:USD|EUR|GBP|DOP|MXN|dollars|euros|dólares|pesos)\b)|\b(?:USD|EUR|GBP|DOP|MXN)\s?\d[\d.,]*)").unwrap()
});
static MAILS: Lazy<fancy_regex::Regex> = Lazy::new(|| fancy_regex::Regex::new(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+").unwrap());

fn names(parts: &Parts) -> Section {
    let mut found: HashMap<(&str, String), usize> = HashMap::new();
    for block in &parts.blocks {
        let text = block.shown();
        for (kind, pattern) in [("Date", &DATES), ("Amount", &AMOUNTS), ("E-mail", &MAILS)] {
            for m in pattern.find_iter(&text).flatten() { *found.entry((kind, m.as_str().trim_end_matches(['.', ',']).to_string())).or_default() += 1; }
        }
        if matches!(block.kind, Kind::Heading(_)) { continue; } // often In Title Case
        for sentence in block.sentences() { for name in capitalized(&prose::shown(sentence)) { *found.entry(("Name", name)).or_default() += 1; } }
    }
    let mut t = Table::new("", "No names, dates or amounts found.", &["Found", "Kind", "Count:number"]);
    let rows = ranked(found);
    let label = format!("Names and dates ({})", rows.len());
    for ((kind, value), n) in rows { t.row(vec![json!(value), json!(kind), json!(n)], Some(Open::Word(value))); }
    Section::new("names", "Content", label)
        .note("Found with simple rules, so expect mistakes. A name is two or more words with capital letters: people, places and organizations are not told apart.").table(t)
}

/// "Ana María de la Cruz", but not the first word of a sentence alone.
fn capitalized(sentence: &str) -> Vec<String> {
    let (mut out, mut run, mut linked) = (Vec::new(), Vec::<&str>::new(), 0);
    let mut finish = |run: &mut Vec<&str>, linked: &mut usize| {
        run.truncate(run.len() - *linked);
        *linked = 0;
        // "The Red Cross" and "In Santo Domingo": the first word is only a common one.
        if run.first().is_some_and(|w| prose::common_in(&w.to_lowercase()) != 0) { run.remove(0); }
        if run.len() > 1 { out.push(run.join(" ")); }
        run.clear();
    };
    for raw in sentence.split_whitespace() {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
        if raw.starts_with(['(', '"', '“', '«']) { finish(&mut run, &mut linked); }
        let capital = word.starts_with(char::is_uppercase) && word.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’' | '.' | '&'));
        if capital { run.push(word); linked = 0; }
        else if !run.is_empty() && matches!(word, "de" | "la" | "del" | "los" | "las" | "of" | "van" | "von" | "da" | "di" | "y") { run.push(word); linked += 1; }
        else { finish(&mut run, &mut linked); }
        if raw.ends_with([',', ';', ':', ')', '"', '”', '»']) { finish(&mut run, &mut linked); }
    }
    finish(&mut run, &mut linked);
    out
}

fn hints(parts: &Parts, lang: Lang) -> Section {
    let mut long = Table::new(format!("Sentences over {LONG_SENTENCE} words"), "None.", &["Sentence", "Words:number"]);
    let mut paragraphs = Table::new(format!("Paragraphs over {LONG_PARAGRAPH} words"), "None.", &["Paragraph", "Words:number"]);
    let mut twice = Table::new("The same word twice in a row", "None.", &["Place", "Word:code"]);
    let mut often = Table::new("Words repeated within a paragraph", "None.", &["Paragraph", "Word:code", "Times:number"]);
    for b in parts.blocks.iter().filter(|b| b.kind == Kind::Text) {
        let at = |text: &str| Some(Open::Line { line: b.line, text: text.to_string() });
        let all = b.shown();
        let words: Vec<String> = b.words().into_iter().map(prose::normal).collect();
        if words.len() > LONG_PARAGRAPH { paragraphs.row(vec![json!(short(&all, 160)), json!(words.len())], at(&all)); }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for w in words.iter().filter(|w| w.chars().count() > 3 && prose::common_in(w) & lang.bits() == 0) { *counts.entry(w).or_default() += 1; }
        for (w, n) in ranked(counts).into_iter().filter(|(_, n)| *n > 3 && *n * 12 > words.len()) { often.row(vec![json!(short(&all, 120)), json!(w), json!(n)], at(&all)); }
        for sentence in b.sentences() {
            let count = prose::words(sentence).len();
            let shown = prose::shown(sentence);
            if count > LONG_SENTENCE { long.row(vec![json!(short(&shown, 200)), json!(count)], at(&shown)); }
            // Side by side: nothing but a space between them.
            let side: Vec<&str> = sentence.split_whitespace().collect();
            for pair in side.windows(2) {
                let (a, z) = (pair[0].to_lowercase(), pair[1].trim_end_matches(|c: char| c.is_ascii_punctuation()).to_lowercase());
                if a == z && a.chars().all(char::is_alphabetic) && !a.is_empty() && !matches!(a.as_str(), "that" | "had") { twice.row(vec![json!(short(&shown, 120)), json!(format!("{a} {z}"))], at(&shown)); }
            }
        }
    }
    long.rows.sort_by_key(|r| std::cmp::Reverse(r.cells[1].as_u64()));
    paragraphs.rows.sort_by_key(|r| std::cmp::Reverse(r.cells[1].as_u64()));
    Section { tables: vec![long, paragraphs, twice, often], ..Section::new("hints", "Writing", "Writing hints") }
        .note("Suggestions, not errors. Click one to go to its place.")
}

fn ai_size(content: &str, parts: &Parts, total: usize) -> Section {
    let mut t = Table::new("", "", &["Part", "Tokens:number", "Share of the document:percent"]);
    let starts: Vec<usize> = std::iter::once(0).chain(memchr::memchr_iter(b'\n', content.as_bytes()).map(|i| i + 1)).collect();
    let headings: Vec<_> = parts.blocks.iter().filter_map(|b| match b.kind { Kind::Heading(level) => Some((b.line, level, b.shown())), _ => None }).collect();
    let bpe = tiktoken_rs::o200k_base_singleton();
    // The tokenizer panics on some extreme input.
    let count = |text: &str| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bpe.encode_with_special_tokens(text).len())).unwrap_or(text.len() / 4);
    let first = headings.first().map_or(content.len(), |h| starts[h.0 - 1]);
    if first > 0 && !content[..first].trim().is_empty() {
        let n = if headings.is_empty() { total } else { count(&content[..first]) };
        t.row(vec![json!(if headings.is_empty() { "(whole document)" } else { "(before the first heading)" }), json!(n), percent(n, total)], None);
    }
    for (i, (line, level, title)) in headings.iter().enumerate() {
        let end = headings.get(i + 1).map_or(content.len(), |h| starts[h.0 - 1]);
        let n = count(&content[starts[line - 1]..end]);
        t.row(vec![json!(format!("{}{title}", "\u{2003}".repeat(level.saturating_sub(1).into()))), json!(n), percent(n, total)], Some(Open::Line { line: *line, text: title.clone() }));
    }
    Section::new("ai-size", "Tokens", "AI size").note("Tokens of each part, up to the next heading, with the gpt-4o tokenizer. Other models count differently.").table(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section<'a>(all: &'a [Section], id: &str) -> &'a Section { all.iter().find(|s| s.id == id).unwrap() }
    fn cell(s: &Section, table: usize, first: &str, column: usize) -> Value {
        let rows = &s.tables[table].rows;
        rows.iter().find(|r| r.cells[0].as_str().unwrap().trim() == first).unwrap_or_else(|| panic!("no {first} in {rows:?}")).cells[column].clone()
    }

    #[test]
    fn document_sections() {
        let md = "---\nx: 1\n---\n# Title\n\nThe open port is here. An open port is not good, and the the rest is `code a b`.\n\n### Deep\n\nOn 12 March 2026 Ana María de la Cruz paid $1,200.50 in Santo Domingo. Mail a@b.org.\n\n## Empty\n";
        let all = document(md, "a.md").unwrap();
        assert_eq!(all.iter().map(|s| s.id).collect::<Vec<_>>(), ["summary", "structure", "words", "characters", "key-terms", "phrases", "names", "hints", "tokens", "ai-size"]);
        let summary = section(&all, "summary");
        assert_eq!(cell(summary, 0, "Words", 1), md.split_whitespace().count());
        assert_eq!(cell(summary, 0, "· in code", 1), 3);
        assert_eq!(cell(summary, 0, "Sentences", 1), 4);
        let structure = section(&all, "structure");
        assert_eq!(cell(structure, 0, "Deep", 5), "Skips from level 1 to 3");
        assert_eq!(cell(structure, 0, "Empty", 5), "No text");
        assert_eq!(cell(section(&all, "words"), 0, "port", 1), 2);
        assert_eq!(cell(section(&all, "phrases"), 0, "open port", 2), 2);
        let names = section(&all, "names");
        for (what, kind) in [("12 March 2026", "Date"), ("$1,200.50", "Amount"), ("Ana María de la Cruz", "Name"), ("Santo Domingo", "Name"), ("a@b.org", "E-mail")] { assert_eq!(cell(names, 0, what, 1), kind); }
        assert_eq!(section(&all, "hints").tables[2].rows.len(), 1);
        let size = section(&all, "ai-size");
        let sum: u64 = size.tables[0].rows.iter().map(|r| r.cells[1].as_u64().unwrap()).sum();
        let total = cell(summary, 0, "OpenAI tokens", 1).as_u64().unwrap();
        assert!(sum.abs_diff(total) <= 4, "{sum} {total}");
        assert_eq!(size.tables[0].rows.len(), 4);
    }

    #[test]
    fn odd_documents() {
        for (text, path) in [("", "a.md"), ("\n\n", ""), ("fn main() {}", "a.rs"), ("# \n#\n", "a.md"), ("# A\r\n\r\ntext\r\n## B\r\n", "a.md"), ("a\n===\n\n> # q\n", "a.md"), ("<p>x", "a.html")] {
            assert_eq!(document(text, path).unwrap().len(), 10, "{text:?}");
            statistics(text, path);
        }
    }
}
