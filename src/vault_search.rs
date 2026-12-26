//! Vault search with Obsidian's search terms and operators:
//! https://obsidian.md/help/plugins/search

use crate::EXCLUDED_DIRS;
use fancy_regex::Regex;
use once_cell::sync::Lazy;
use pulldown_cmark::{Event, Options as MdOptions, Parser as MdParser, Tag, TagEnd};
use serde::Serialize;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_DEPTH: usize = 40;
/// Matches counted per word and file, and kept per file.
const MAX_MATCHES: usize = 1000;
const MAX_MARKS: usize = 200;
/// Rows sent per file and in total, and files.
const MAX_ROWS: usize = 50;
const MAX_ALL_ROWS: usize = 10_000;
const MAX_FILES: usize = 2000;

// ---- Search terms ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op { File, Path, Content, MatchCase, IgnoreCase, Tag, Line, Block, Section, Task(Option<bool>) }

const OPERATORS: &[(&str, Op, &str)] = &[
    ("file", Op::File, "File name matches:"),
    ("path", Op::Path, "File path matches:"),
    ("content", Op::Content, "File content matches:"),
    ("match-case", Op::MatchCase, "With the same capitalization:"),
    ("ignore-case", Op::IgnoreCase, "With any capitalization:"),
    ("tag", Op::Tag, "Has the tag:"),
    ("line", Op::Line, "Has a line that matches:"),
    ("block", Op::Block, "Has a block that matches:"),
    ("section", Op::Section, "Has a section that matches:"),
    ("task", Op::Task(None), "Has a task that matches:"),
    ("task-todo", Op::Task(Some(false)), "Has an uncompleted task that matches:"),
    ("task-done", Op::Task(Some(true)), "Has a completed task that matches:"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind { Word, Phrase, Regex }

#[derive(Debug)]
struct Pattern { raw: String, kind: Kind, case: bool, re: Regex }

#[derive(Debug)]
enum Node {
    /// `""`: anything, for example `task:""`.
    Anything,
    Text(Pattern),
    And(Vec<Node>),
    Or(Vec<Node>),
    Not(Box<Node>),
    Op(Op, Box<Node>),
    Property(Box<Node>, Option<Box<Node>>),
    /// `null` as a property's value.
    Null,
    /// `<5` as a property's value: less, or equal, than.
    Compare { less: bool, equal: bool, than: String },
}

impl Pattern {
    fn new(raw: String, kind: Kind, case: bool) -> Result<Self, String> {
        let source = if kind == Kind::Regex { from_javascript(&raw) } else { fancy_regex::escape(&raw).into_owned() };
        let flags = if case { "(?m)" } else { "(?mi)" };
        let re = Regex::new(&format!("{flags}{source}")).map_err(|e| format!("/{raw}/ is not a valid regular expression: {e}"))?;
        Ok(Pattern { raw, kind, case, re })
    }
    fn found_in(&self, text: &str) -> bool {
        self.re.is_match(text).unwrap_or(false)
    }
    /// The whole of `text`, unless it is a regular expression.
    fn is(&self, text: &str) -> bool {
        match self.kind {
            Kind::Regex => self.found_in(text),
            _ if self.case => self.raw == text,
            _ => self.raw.to_lowercase() == text.to_lowercase(),
        }
    }
}

/// A JavaScript regular expression in this library's notation.
fn from_javascript(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    let mut class = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('/') => out.push('/'),
                Some('d') => out.push_str(if class { "0-9" } else { "[0-9]" }),
                Some('w') => out.push_str(if class { "A-Za-z0-9_" } else { "[A-Za-z0-9_]" }),
                Some('u') => {
                    let rest: String = chars.clone().take(4).collect();
                    if rest.len() == 4 && rest.chars().all(|c| c.is_ascii_hexdigit()) {
                        out.push_str(&format!("\\x{{{rest}}}"));
                        chars.nth(3);
                    } else if chars.peek() == Some(&'{') {
                        out.push_str("\\x");
                    } else {
                        out.push('u');
                    }
                }
                // Characters without a meaning may be escaped.
                Some(c) if !c.is_ascii_alphanumeric() && !"\\.+*?()|[]{}^$-#&~".contains(c) => out.push(c),
                Some(c) => out.extend(['\\', c]),
                None => out.push_str("\\\\"),
            },
            '[' if class => out.push_str("\\["),
            '&' | '~' if class => out.extend(['\\', c]),
            '[' => {
                if chars.clone().take(2).eq(['^', ']']) {
                    chars.nth(1);
                    out.push_str("(?s:.)");
                } else {
                    class = true;
                    out.push('[');
                }
            }
            ']' => {
                class = false;
                out.push(']');
            }
            c => out.push(c),
        }
    }
    out
}

struct Terms { chars: Vec<char>, at: usize, case: bool, depth: usize, property: bool }

impl Terms {
    fn peek(&self) -> Option<char> { self.chars.get(self.at).copied() }
    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) { self.at += 1; }
    }
    fn at_end(&self, ends: &str) -> bool { self.peek().is_none_or(|c| ends.contains(c)) }

    /// Alternatives up to one of `ends`, which stays. Nothing: no terms.
    fn alternatives(&mut self, ends: &str) -> Result<Option<Node>, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH { return Err("This search term has too many levels".into()); }
        let (mut any, mut all) = (Vec::new(), Vec::new());
        loop {
            self.skip_spaces();
            if self.at_end(ends) { break; }
            if self.peek() == Some(')') { self.at += 1; continue; } // no "(" before it
            let after = self.chars.get(self.at + 2).copied();
            if self.chars[self.at..].starts_with(&['O', 'R']) && after.is_none_or(|c| c.is_whitespace() || c == '(' || ends.contains(c)) {
                self.at += 2;
                any.push(std::mem::take(&mut all));
                continue;
            }
            let Some(node) = self.term(ends)? else { continue };
            // The words of a property's name or value belong together.
            match (all.last_mut(), node) {
                (Some(Node::Text(a)), Node::Text(b)) if self.property && a.kind == Kind::Word && b.kind == Kind::Word => {
                    *a = Pattern::new(format!("{} {}", a.raw, b.raw), Kind::Word, a.case)?;
                }
                (_, node) => all.push(node),
            }
        }
        self.depth -= 1;
        any.push(all);
        let one = |mut nodes: Vec<Node>, join: fn(Vec<Node>) -> Node| if nodes.len() < 2 { nodes.pop() } else { Some(join(nodes)) };
        Ok(one(any.into_iter().filter_map(|all| one(all, Node::And)).collect(), Node::Or))
    }

    /// One term. Nothing: it is not complete yet, such as `file:`.
    fn term(&mut self, ends: &str) -> Result<Option<Node>, String> {
        let next = self.chars.get(self.at + 1).copied();
        match self.chars[self.at] {
            '-' if next.is_some_and(|c| !c.is_whitespace() && !ends.contains(c)) => {
                self.at += 1;
                self.depth += 1;
                if self.depth > MAX_DEPTH { return Err("This search term has too many levels".into()); }
                let node = self.term(ends)?;
                self.depth -= 1;
                Ok(node.map(|n| Node::Not(Box::new(n))))
            }
            '(' => {
                self.at += 1;
                let node = self.alternatives(")")?;
                self.at += 1;
                Ok(node)
            }
            '[' if !self.property && next != Some('[') => {
                self.at += 1;
                self.property = true;
                let name = self.alternatives(":]")?;
                let mut value = None;
                if self.peek() == Some(':') {
                    self.at += 1;
                    value = self.alternatives("]")?;
                }
                self.at += 1;
                self.property = false;
                Ok(name.map(|n| Node::Property(Box::new(n), value.map(Box::new))))
            }
            '"' => {
                self.at += 1;
                let mut text = String::new();
                while let Some(c) = self.peek() {
                    self.at += 1;
                    match c {
                        '"' => break,
                        '\\' if matches!(self.peek(), Some('"' | '\\')) => {
                            text.push(self.chars[self.at]);
                            self.at += 1;
                        }
                        c => text.push(c),
                    }
                }
                if self.property && text.starts_with(['<', '>']) { return Ok(comparison(&text)); }
                if text.is_empty() { return Ok(Some(Node::Anything)); }
                Pattern::new(text, Kind::Phrase, self.case).map(|p| Some(Node::Text(p)))
            }
            '/' if self.regex_end().is_some() => {
                let end = self.regex_end().unwrap();
                let source = self.chars[self.at + 1..end].iter().collect();
                self.at = end + 1;
                Pattern::new(source, Kind::Regex, self.case).map(|p| Some(Node::Text(p)))
            }
            _ => self.word(ends),
        }
    }

    fn regex_end(&self) -> Option<usize> {
        let mut i = self.at + 1;
        while i < self.chars.len() {
            match self.chars[i] {
                '\\' => i += 1,
                '/' => return (i > self.at + 1).then_some(i),
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn word(&mut self, ends: &str) -> Result<Option<Node>, String> {
        let start = self.at;
        while !self.at_end(ends) && !self.peek().is_some_and(|c| c.is_whitespace() || "()\"".contains(c)) {
            if self.peek() == Some(':') && !self.property {
                let name: String = self.chars[start..self.at].iter().collect();
                if let Some((_, op, _)) = OPERATORS.iter().find(|(n, ..)| n.eq_ignore_ascii_case(&name)) {
                    self.at += 1;
                    return self.operand(*op, ends);
                }
            }
            self.at += 1;
        }
        let word: String = self.chars[start..self.at].iter().collect();
        if self.property && word == "null" { return Ok(Some(Node::Null)); }
        if self.property && word.starts_with(['<', '>']) {
            // `[duration:< 5]`
            if word.trim_start_matches(['<', '>', '=']).is_empty() {
                self.skip_spaces();
                let from = self.at;
                while !self.at_end(ends) && !self.peek().is_some_and(char::is_whitespace) { self.at += 1; }
                return Ok(comparison(&(word + &self.chars[from..self.at].iter().collect::<String>())));
            }
            return Ok(comparison(&word));
        }
        Pattern::new(word, Kind::Word, self.case).map(|p| Some(Node::Text(p)))
    }

    fn operand(&mut self, op: Op, ends: &str) -> Result<Option<Node>, String> {
        self.skip_spaces();
        if self.at_end(ends) || self.peek() == Some(')') { return Ok(None); }
        let case = self.case;
        match op {
            Op::MatchCase => self.case = true,
            Op::IgnoreCase => self.case = false,
            _ => {}
        }
        self.depth += 1;
        if self.depth > MAX_DEPTH { return Err("This search term has too many levels".into()); }
        let node = self.term(ends)?;
        self.depth -= 1;
        self.case = case;
        Ok(node.map(|n| Node::Op(op, Box::new(n))))
    }
}

fn comparison(text: &str) -> Option<Node> {
    let less = text.starts_with('<');
    let rest = &text[1..];
    let than = rest.strip_prefix('=').unwrap_or(rest).trim();
    (!than.is_empty()).then(|| Node::Compare { less, equal: rest.starts_with('='), than: than.into() })
}

fn parse(query: &str, case: bool) -> Result<Option<Node>, String> {
    Terms { chars: query.chars().collect(), at: 0, case, depth: 0, property: false }.alternatives("")
}

/// The terms in plain words, as (level, text).
fn explain(node: &Node, level: usize, out: &mut Vec<(usize, String)>) {
    let mut say = |text: String| out.push((level, text));
    match node {
        Node::Anything => say("Anything".into()),
        Node::Null => say("Is empty".into()),
        Node::Text(p) => say(match p.kind {
            Kind::Word => format!("Text: {}", p.raw),
            Kind::Phrase => format!("Exact text: “{}”", p.raw),
            Kind::Regex => format!("Regular expression: /{}/", p.raw),
        } + if p.case { " (match case)" } else { "" }),
        Node::Compare { less, equal, than } => say(format!("Is {} than {}{}", if *less { "less" } else { "greater" }, than, if *equal { ", or equal" } else { "" })),
        Node::And(nodes) | Node::Or(nodes) => {
            say(if matches!(node, Node::And(_)) { "All of these:" } else { "Any of these:" }.into());
            for n in nodes { explain(n, level + 1, out); }
        }
        Node::Not(n) => {
            say("Not this:".into());
            explain(n, level + 1, out);
        }
        Node::Op(op, n) => {
            say(OPERATORS.iter().find(|o| o.1 == *op).map_or("", |o| o.2).into());
            explain(n, level + 1, out);
        }
        Node::Property(name, value) => {
            say("Has the property:".into());
            explain(name, level + 1, out);
            if let Some(value) = value {
                say2(out, level, "With the value:");
                explain(value, level + 1, out);
            }
        }
    }
    fn say2(out: &mut Vec<(usize, String)>, level: usize, text: &str) { out.push((level, text.into())); }
}

// ---- Notes ----

struct Doc { text: String, parts: OnceLock<Parts> }

#[derive(Default)]
struct Parts {
    code: Vec<Range<usize>>,
    properties: Vec<(String, serde_yaml::Value, Range<usize>)>,
    blocks: Vec<Range<usize>>,
    sections: Vec<Range<usize>>,
    /// The text after the check box, and whether it is checked.
    tasks: Vec<(Range<usize>, bool)>,
    tags: Vec<(String, Range<usize>)>,
}

impl Doc {
    fn new(text: String) -> Self { Doc { text, parts: OnceLock::new() } }
    fn parts(&self) -> &Parts { self.parts.get_or_init(|| read_parts(&self.text)) }
}

static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?<![^\s(\[{,;>*_~])#([\p{L}\p{M}\p{N}\p{So}_/\-]+)").unwrap());
static TASK: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[\s>]*(?:[-*+]|[0-9]+[.)])\s+\[(.)\]\s").unwrap());
static NEW_ITEM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[\s>]*(?:[-*+]\s|[0-9]+[.)]\s|#{1,6}\s|```|~~~|$)").unwrap());

/// Lines with their position, without the line break.
fn lines(text: &str, within: Range<usize>) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut at = within.start;
    text[within].split_inclusive('\n').map(move |l| {
        let start = at;
        at += l.len();
        start..start + l.trim_end_matches(['\n', '\r']).len()
    })
}

/// Where a note has code: blocks and `inline`.
pub fn code_ranges(text: &str) -> Vec<Range<usize>> { read_parts(text).code }

/// The tags of a note, from its text and properties, without `#`.
pub fn note_tags(text: &str) -> Vec<String> { read_parts(text).tags.into_iter().map(|(tag, _)| tag).collect() }

/// The properties of a note with their values; nested ones have none.
pub fn note_properties(text: &str) -> Vec<(String, Vec<String>)> {
    use serde_yaml::Value::{Mapping, Sequence};
    let plain = |v: &serde_yaml::Value| if matches!(v, Mapping(_) | Sequence(_)) { None } else { scalar(v) };
    let all = |v| match v {
        Sequence(list) => list.iter().filter_map(plain).collect(),
        one => plain(&one).into_iter().collect(),
    };
    read_parts(text).properties.into_iter().map(|(name, value, _)| (name, all(value))).collect()
}

fn read_parts(text: &str) -> Parts {
    let mut parts = Parts::default();
    let mut body = 0;
    if lines(text, 0..text.len()).next().is_some_and(|l| text[l].trim_end() == "---") {
        let first = text.find('\n').map_or(text.len(), |i| i + 1);
        if let Some(end) = lines(text, first..text.len()).find(|l| matches!(text[l.clone()].trim_end(), "---" | "...")) {
            body = text[end.end..].find('\n').map_or(text.len(), |i| end.end + i + 1);
            read_properties(text, first..end.start, &mut parts);
        }
    }

    let options = MdOptions::ENABLE_TABLES | MdOptions::ENABLE_TASKLISTS | MdOptions::ENABLE_STRIKETHROUGH | MdOptions::ENABLE_FOOTNOTES;
    let (mut code, mut headings) = (Vec::new(), Vec::new());
    let mut quotes = 0;
    let mut items: Vec<usize> = Vec::new(); // the blocks of the open list items
    for (event, range) in MdParser::new_ext(&text[body..], options).into_offset_iter() {
        let range = range.start + body..range.end + body;
        match &event {
            Event::Code(_) => code.push(range.clone()),
            Event::Start(Tag::CodeBlock(_)) => code.push(range.clone()),
            Event::Start(Tag::Heading { .. }) => headings.push(range.start),
            _ => {}
        }
        match event {
            Event::Start(Tag::BlockQuote(_)) => {
                if quotes == 0 && items.is_empty() { parts.blocks.push(range); }
                quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::Item) if quotes == 0 => {
                items.push(parts.blocks.len());
                parts.blocks.push(range);
            }
            Event::End(TagEnd::Item) if quotes == 0 => { items.pop(); }
            // An item ends where the list inside it starts.
            Event::Start(Tag::List(_)) if quotes == 0 => if let Some(&i) = items.last() {
                let end = &mut parts.blocks[i].end;
                *end = (*end).min(range.start);
            },
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::Table(_) | Tag::HtmlBlock | Tag::FootnoteDefinition(_))
                if quotes == 0 && items.is_empty() => parts.blocks.push(range),
            _ => {}
        }
    }

    let mut start = body;
    for at in headings.into_iter().chain([text.len()]) {
        if at > start { parts.sections.push(start..at); }
        start = at;
    }

    let in_code = |at: usize| {
        let i = code.partition_point(|r| r.start <= at);
        i > 0 && code[i - 1].end > at
    };
    let mut open: Option<(Range<usize>, bool)> = None;
    for line in lines(text, body..text.len()) {
        let content = &text[line.clone()];
        let task = if in_code(line.start + content.len() - content.trim_start().len()) { None } else { TASK.captures(content).ok().flatten() };
        if let Some(task) = task {
            parts.tasks.extend(open.take());
            open = Some((line.start + task.get(0).unwrap().end()..line.end, &task[1] != " "));
        } else if NEW_ITEM.is_match(content).unwrap_or(true) {
            parts.tasks.extend(open.take());
        } else if let Some((range, _)) = &mut open {
            range.end = line.end;
        }
    }
    parts.tasks.extend(open);

    for tag in TAG.captures_iter(&text[body..]).flatten() {
        let (all, name) = (tag.get(0).unwrap(), tag[1].trim_end_matches('/'));
        if name.chars().all(|c| c.is_numeric()) || in_code(body + all.start()) { continue; }
        parts.tags.push((name.to_string(), body + all.start()..body + all.end()));
    }
    parts.code = code;
    parts
}

fn read_properties(text: &str, range: Range<usize>, parts: &mut Parts) {
    let Ok(serde_yaml::Value::Mapping(map)) = serde_yaml::from_str(&text[range.clone()]) else { return };
    let rows: Vec<Range<usize>> = lines(text, range).collect();
    for (name, value) in map {
        let Some(name) = scalar(&name) else { continue };
        let at = rows.iter().position(|r| {
            let line = &text[r.clone()];
            line.split_once(':').is_some_and(|(key, _)| key.trim_end().trim_matches(['"', '\'']) == name)
        });
        let row = at.map_or(0..0, |i| rows[i].clone());
        if matches!(name.to_lowercase().as_str(), "tags" | "tag") {
            for tag in values(&value).into_iter().flatten() {
                for tag in tag.split([',', ' ']).map(|t| t.trim_start_matches('#')).filter(|t| !t.is_empty()) {
                    // On its own line in a list, else in the property's line.
                    let place = rows[at.unwrap_or(0)..].iter().find_map(|r| text[r.clone()].find(tag).map(|i| r.start + i..r.start + i + tag.len()));
                    parts.tags.push((tag.to_string(), place.unwrap_or(row.clone())));
                }
            }
        }
        parts.properties.push((name, value, row));
    }
}

fn scalar(value: &serde_yaml::Value) -> Option<String> {
    use serde_yaml::Value::*;
    Some(match value {
        String(s) => s.clone(),
        Number(n) => n.to_string(),
        Bool(b) => b.to_string(),
        Null => return None,
        other => serde_json::to_string(other).unwrap_or_default(),
    })
}
/// A property's value, or the values of a list. `None`: it is empty.
fn values(value: &serde_yaml::Value) -> Vec<Option<String>> {
    match value {
        serde_yaml::Value::Sequence(list) => list.iter().map(scalar).collect(),
        one => vec![scalar(one)],
    }
}

/// The text on the cards of a canvas.
fn canvas_text(json: &str) -> String {
    let Ok(canvas) = serde_json::from_str::<serde_json::Value>(json) else { return String::new() };
    let texts = ["nodes", "edges"].iter().flat_map(|k| canvas[k].as_array().into_iter().flatten())
        .flat_map(|n| ["text", "label", "file", "url"].iter().filter_map(|k| n[k].as_str()));
    texts.collect::<Vec<_>>().join("\n\n")
}

// ---- Matching ----

#[derive(Default)]
struct Hits { text: Vec<Range<usize>>, path: Vec<Range<usize>> }

struct File<'a> { rel: &'a str, name_at: usize, doc: Option<&'a Doc> }

#[derive(Clone)]
enum Scope<'a> {
    /// File path and content.
    Any,
    Content(Range<usize>),
    /// The path from this position.
    Path(usize),
    Tag(&'a str),
    Property(Option<&'a str>),
}

impl File<'_> {
    fn matches(&self, node: &Node, scope: &Scope, hits: &mut Hits) -> bool {
        let before = (hits.text.len(), hits.path.len());
        let undo = |hits: &mut Hits| {
            hits.text.truncate(before.0);
            hits.path.truncate(before.1);
        };
        match node {
            Node::Anything => !matches!(scope, Scope::Property(None)) && (self.doc.is_some() || !matches!(scope, Scope::Any | Scope::Content(_))),
            Node::Text(p) => self.finds(p, scope, hits),
            Node::And(nodes) => {
                let all = nodes.iter().all(|n| self.matches(n, scope, hits));
                if !all { undo(hits); }
                all
            }
            // All of them, for their matches.
            Node::Or(nodes) => nodes.iter().fold(false, |any, n| self.matches(n, scope, hits) || any),
            Node::Not(n) => {
                let found = self.matches(n, scope, hits);
                undo(hits);
                !found
            }
            Node::Null => matches!(scope, Scope::Property(None)),
            Node::Compare { less, equal, than } => match scope {
                Scope::Property(Some(value)) => compare(value, than).is_some_and(|o| if o.is_eq() { *equal } else { o.is_lt() == *less }),
                _ => false,
            },
            Node::Op(op, n) => self.operator(*op, n, scope, hits),
            Node::Property(name, value) => {
                let Some(doc) = self.doc else { return false };
                let mut any = false;
                for (key, found, row) in &doc.parts().properties {
                    if self.matches(name, &Scope::Property(Some(key)), hits)
                        && value.as_ref().is_none_or(|v| values(found).iter().any(|f| self.matches(v, &Scope::Property(f.as_deref()), hits)))
                    {
                        hits.text.push(row.clone());
                        any = true;
                    }
                }
                any
            }
        }
    }

    fn finds(&self, p: &Pattern, scope: &Scope, hits: &mut Hits) -> bool {
        let find = |text: &str, offset: usize, out: &mut Vec<Range<usize>>| {
            let mut found = false;
            for m in p.re.find_iter(text).map_while(Result::ok).take(MAX_MATCHES) {
                found = true;
                if m.end() > m.start() { out.push(offset + m.start()..offset + m.end()); }
            }
            found
        };
        match scope {
            Scope::Any => {
                let Some(doc) = self.doc else { return false };
                // Not the ".md" that every note has.
                let shown = self.rel.rfind('.').filter(|i| *i > self.name_at).unwrap_or(self.rel.len());
                find(&self.rel[..shown], 0, &mut hits.path) | find(&doc.text, 0, &mut hits.text)
            }
            Scope::Content(range) => self.doc.is_some_and(|d| find(&d.text[range.clone()], range.start, &mut hits.text)),
            Scope::Path(from) => find(&self.rel[*from..], *from, &mut hits.path),
            Scope::Tag(tag) => {
                if p.kind == Kind::Regex { return p.found_in(&format!("#{tag}")); }
                let fold = |s: &str| if p.case { s.to_string() } else { s.to_lowercase() };
                let (wanted, tag) = (fold(p.raw.trim_start_matches('#').trim_end_matches('/')), fold(tag));
                tag.strip_prefix(&wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }
            Scope::Property(value) => value.is_some_and(|v| p.is(v)),
        }
    }

    fn operator(&self, op: Op, node: &Node, scope: &Scope, hits: &mut Hits) -> bool {
        match op {
            Op::MatchCase | Op::IgnoreCase => return self.matches(node, scope, hits),
            Op::File => return self.matches(node, &Scope::Path(self.name_at), hits),
            Op::Path => return self.matches(node, &Scope::Path(0), hits),
            _ => {}
        }
        let Some(doc) = self.doc else { return false };
        if op == Op::Tag {
            let mut any = false;
            for (tag, place) in &doc.parts().tags {
                if self.matches(node, &Scope::Tag(tag), hits) {
                    hits.text.push(place.clone());
                    any = true;
                }
            }
            return any;
        }
        let within = match scope {
            Scope::Content(range) => range.clone(),
            Scope::Any => 0..doc.text.len(),
            _ => return false,
        };
        if op == Op::Content { return self.matches(node, &Scope::Content(within), hits); }
        let inside = |r: &&Range<usize>| r.start >= within.start && r.end <= within.end;
        let places: Vec<Range<usize>> = match op {
            Op::Line => lines(&doc.text, within.clone()).collect(),
            Op::Block => doc.parts().blocks.iter().filter(inside).cloned().collect(),
            Op::Section => doc.parts().sections.iter().filter(inside).cloned().collect(),
            Op::Task(done) => doc.parts().tasks.iter().filter(|t| done.is_none_or(|d| d == t.1)).map(|t| &t.0).filter(inside).cloned().collect(),
            _ => return false,
        };
        let mut any = false;
        for place in places {
            let before = hits.text.len();
            if self.matches(node, &Scope::Content(place.clone()), hits) {
                any = true;
                // Show the place even if no text in it is marked.
                if hits.text.len() == before { hits.text.push(place.start..place.start); }
            }
        }
        any
    }
}

fn compare(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    if let (Ok(a), Ok(b)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) { return a.partial_cmp(&b); }
    // Dates and times: 2026-01-31T10:00
    let date = |s: &str| s.len() >= 7 && s.as_bytes()[4] == b'-' && s.as_bytes()[..4].iter().all(u8::is_ascii_digit);
    (date(a) && date(b)).then(|| a.cmp(b))
}

// ---- Results ----

/// Text, and whether it matches.
type Pieces = Vec<(String, bool)>;

#[derive(Serialize, Debug)]
pub struct Row {
    /// From 1, and the position in the line as JavaScript counts it.
    line: usize,
    column: usize,
    hit: String,
    pieces: Pieces,
}

#[derive(Serialize, Debug)]
pub struct FileResult {
    path: String,
    /// Relative to the vault.
    rel: String,
    folder: Pieces,
    name: Pieces,
    count: usize,
    rows: Vec<Row>,
}

#[derive(Serialize, Debug, Default)]
pub struct Results {
    /// The first ones, and how many there are.
    files: Vec<FileResult>,
    found: usize,
    matches: usize,
    explained: Vec<(usize, String)>,
    /// A newer search was started, so this one has no results.
    stopped: bool,
}

fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start < last.end || (r.start == last.end && (r.start == r.end || last.start == last.end)) => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

fn pieces(text: &str, within: Range<usize>, marks: &[Range<usize>]) -> Pieces {
    let mut out = Vec::new();
    let mut at = within.start;
    for m in marks {
        let (start, end) = (m.start.clamp(at, within.end), m.end.clamp(at, within.end));
        if start > at { out.push((text[at..start].to_string(), false)); }
        if end > start { out.push((text[start..end].to_string(), true)); }
        at = end;
    }
    if at < within.end { out.push((text[at..within.end].to_string(), false)); }
    out
}

fn back(text: &str, at: usize, chars: usize) -> usize {
    text[..at].char_indices().rev().take(chars).last().map_or(at, |(i, _)| i)
}
fn forward(text: &str, at: usize, chars: usize) -> usize {
    text[at..].char_indices().nth(chars).map_or(text.len(), |(i, _)| at + i)
}

/// The matches with the text around them; those near each other share a row.
fn rows(text: &str, marks: &[Range<usize>], more: bool, limit: usize) -> Vec<Row> {
    let (mut out, mut i) = (Vec::new(), 0);
    let (mut line, mut counted) = (1, 0);
    while i < marks.len() && out.len() < limit {
        let first = &marks[i];
        let line_start = text[..first.start].rfind('\n').map_or(0, |n| n + 1);
        line += text[counted..line_start].matches('\n').count();
        counted = line_start;
        let line_end = |at: usize| text[at..].find('\n').map_or(text.len(), |n| at + n);
        let (mut from, mut to) = (line_start, line_end(first.start));
        if more {
            // The lines before and after it too.
            for _ in 0..2 {
                from = text[..from.saturating_sub(1)].rfind('\n').map_or(0, |n| n + 1);
                to = line_end((to + 1).min(text.len()));
            }
        }
        let (before, after) = if more { (200, 400) } else { (30, 120) };
        let start = from.max(back(text, first.start, before));
        let end = to.min(forward(text, first.end.min(to), after));
        let shown = text[start..end].trim();
        let start = if shown.is_empty() { start } else { start + (text[start..end].len() - text[start..end].trim_start().len()) };
        let start = start.min(first.start);
        let end = (start + text[start..end].trim_end().len()).max(first.end.min(end));
        let count = marks[i..].iter().take_while(|m| m.start < end.max(first.start + 1)).count().max(1);
        let mut pieces = pieces(text, start..end, &marks[i..i + count]);
        if start > from { pieces.insert(0, ("…".into(), false)); }
        if end < to && !text[end..to].trim().is_empty() { pieces.push(("…".into(), false)); }
        out.push(Row {
            line,
            column: text[line_start..first.start].encode_utf16().count(),
            hit: text[first.start..forward(text, first.start, 200).min(first.end)].to_string(),
            pieces,
        });
        i += count;
    }
    out
}

fn relevance(file: &File, path: &[Range<usize>], text: &[Range<usize>]) -> f64 {
    let stem = file.rel.rfind('.').filter(|i| *i > file.name_at).unwrap_or(file.rel.len());
    let in_name: usize = path.iter().map(|r| r.end.min(stem).saturating_sub(r.start.max(file.name_at))).sum();
    let mut score = 200.0 * in_name as f64 / (stem - file.name_at).max(1) as f64;
    if in_name > 0 { score += 50.0; }
    if path.iter().any(|r| r.start < file.name_at) { score += 5.0; }
    if let Some(doc) = file.doc {
        let headings = text.iter().take(100).filter(|r| doc.text[..r.start].rsplit('\n').next().is_some_and(|l| l.starts_with('#'))).count();
        score += 8.0 * headings.min(5) as f64;
    }
    score + 10.0 * (1.0 + text.len() as f64).ln()
}

// ---- The vault ----

struct Entry { path: PathBuf, rel: String, modified: SystemTime, created: SystemTime, size: u64 }

fn is_note(rel: &str) -> bool {
    rel.rsplit_once('.').is_some_and(|(_, e)| ["md", "markdown", "canvas"].iter().any(|n| n.eq_ignore_ascii_case(e)))
}

/// Obsidian's "Excluded files": folders, or /regular expressions/.
enum Excluded { Start(String), Regex(Regex) }

fn excluded_files(root: &Path) -> Vec<Excluded> {
    let settings = std::fs::read_to_string(root.join(".obsidian/app.json")).unwrap_or_default();
    let settings: serde_json::Value = serde_json::from_str(&settings).unwrap_or_default();
    settings["userIgnoreFilters"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).filter_map(|f| {
        match f.strip_prefix('/').and_then(|f| f.strip_suffix('/')) {
            Some(re) => Regex::new(&from_javascript(re)).ok().map(Excluded::Regex),
            None => (!f.is_empty()).then(|| Excluded::Start(f.to_string())),
        }
    }).collect()
}

fn list_files(root: &Path) -> Vec<Entry> {
    let excluded = excluded_files(root);
    let hidden = |e: &walkdir::DirEntry| {
        let name = e.file_name().to_string_lossy();
        e.depth() > 0 && (name.starts_with('.') || EXCLUDED_DIRS.contains(&name.as_ref()))
    };
    walkdir::WalkDir::new(root).max_depth(13).into_iter().filter_entry(|e| !hidden(e)).flatten().filter_map(|e| {
        let meta = std::fs::metadata(e.path()).ok()?;
        if !meta.is_file() { return None; }
        let rel = e.path().strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
        if excluded.iter().any(|x| match x { Excluded::Start(s) => rel.starts_with(s), Excluded::Regex(r) => r.is_match(&rel).unwrap_or(false) }) { return None; }
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        Some(Entry { rel, modified, created: meta.created().unwrap_or(modified), size: meta.len(), path: e.into_path() })
    }).collect()
}

/// The notes of the last vault, so typing does not read them again.
type Notes = HashMap<PathBuf, (SystemTime, u64, Arc<Doc>)>;
static NOTES: Lazy<Mutex<(PathBuf, Notes)>> = Lazy::new(Default::default);
/// The number of the newest search in the search box.
static NEWEST: AtomicU64 = AtomicU64::new(0);

fn read_note(entry: &Entry) -> Option<Arc<Doc>> {
    if let Some((modified, size, doc)) = NOTES.lock().unwrap().1.get(&entry.path) {
        if *modified == entry.modified && *size == entry.size { return Some(doc.clone()); }
    }
    let bytes = std::fs::read(&entry.path).ok()?;
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).into_owned();
    let canvas = entry.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("canvas"));
    let doc = Arc::new(Doc::new(if canvas { canvas_text(&text) } else { text }));
    NOTES.lock().unwrap().1.insert(entry.path.clone(), (entry.modified, entry.size, doc.clone()));
    Some(doc)
}

struct Found<'a> { entry: &'a Entry, doc: Option<Arc<Doc>>, path: Vec<Range<usize>>, text: Vec<Range<usize>>, count: usize, score: f64 }

fn search_file<'a>(entry: &'a Entry, node: &Node) -> Option<Found<'a>> {
    let doc = if is_note(&entry.rel) { Some(read_note(entry)?) } else { None };
    let file = File { rel: &entry.rel, name_at: name_at(&entry.rel), doc: doc.as_deref() };
    let mut hits = Hits::default();
    // Other files are found only by `file:` and `path:`.
    if !file.matches(node, &Scope::Any, &mut hits) || (doc.is_none() && hits.path.is_empty()) { return None; }
    let (path, mut text) = (merged(hits.path), merged(hits.text));
    let (score, count) = (relevance(&file, &path, &text), text.len());
    text.truncate(MAX_MARKS);
    text.shrink_to_fit();
    Some(Found { entry, doc, path, text, count, score })
}

fn name_at(rel: &str) -> usize { rel.rfind('/').map_or(0, |i| i + 1) }

fn sort_files(files: &mut [Found], order: &str) {
    let name = |f: &Found| f.entry.rel[name_at(&f.entry.rel)..].to_lowercase();
    files.sort_by(|a, b| a.entry.rel.cmp(&b.entry.rel));
    match order {
        "name" => files.sort_by_cached_key(name),
        "name-desc" => files.sort_by_cached_key(|f| std::cmp::Reverse(name(f))),
        "modified" => files.sort_by_key(|f| std::cmp::Reverse(f.entry.modified)),
        "modified-asc" => files.sort_by_key(|f| f.entry.modified),
        "created" => files.sort_by_key(|f| std::cmp::Reverse(f.entry.created)),
        "created-asc" => files.sort_by_key(|f| f.entry.created),
        _ => files.sort_by(|a, b| b.score.total_cmp(&a.score)),
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    match_case: bool,
    more_context: bool,
    /// See `sort_files`; relevance if empty.
    sort: String,
    /// Stop when a search with a higher number starts.
    number: Option<u64>,
}

pub fn search(root: &Path, query: &str, options: &Options) -> Result<Results, String> {
    let number = options.number;
    if let Some(n) = number { NEWEST.fetch_max(n, Ordering::SeqCst); }
    let stopped = || number.is_some_and(|n| NEWEST.load(Ordering::Relaxed) > n);
    let Some(node) = parse(query, options.match_case)? else { return Ok(Results::default()) };
    let mut results = Results::default();
    explain(&node, 0, &mut results.explained);

    let entries = list_files(root);
    {
        let mut notes = NOTES.lock().unwrap();
        if notes.0 != root { *notes = (root.to_path_buf(), HashMap::new()); }
        if notes.1.len() > entries.len() {
            let now: std::collections::HashSet<&PathBuf> = entries.iter().map(|e| &e.path).collect();
            notes.1.retain(|path, _| now.contains(path));
        }
    }
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let mut files = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads).map(|_| s.spawn(|| {
            let mut found = Vec::new();
            while !stopped() {
                let Some(entry) = entries.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                found.extend(search_file(entry, &node));
            }
            found
        })).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect::<Vec<_>>()
    });
    if stopped() { return Ok(Results { stopped: true, ..Default::default() }); }
    sort_files(&mut files, &options.sort);
    results.found = files.len();
    results.matches = files.iter().map(|f| f.count.max(1)).sum();
    let mut left = MAX_ALL_ROWS;
    results.files = files.into_iter().take(MAX_FILES).map(|f| {
        let (rel, name_at) = (&f.entry.rel, name_at(&f.entry.rel));
        let rows = f.doc.map_or_else(Vec::new, |d| rows(&d.text, &f.text, options.more_context, left.min(MAX_ROWS)));
        left -= rows.len();
        FileResult {
            path: f.entry.path.to_string_lossy().into_owned(),
            folder: pieces(rel, 0..name_at.saturating_sub(1), &f.path),
            name: pieces(rel, name_at..rel.len(), &f.path),
            rel: rel.clone(),
            count: f.count,
            rows,
        }
    }).collect();
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }
    fn run(dir: &tempfile::TempDir, query: &str) -> Results { search(dir.path(), query, &Options::default()).unwrap() }
    /// The names of the notes found, without ".md".
    fn found(dir: &tempfile::TempDir, query: &str) -> String {
        let mut names: Vec<String> = run(dir, query).files.into_iter().map(|f| f.rel.trim_end_matches(".md").to_string()).collect();
        names.sort();
        names.join(" ")
    }

    #[test]
    fn words_alternatives_groups_and_exclusions() {
        let v = vault(&[
            ("a.md", "Meeting about work"), ("b.md", "a meetup, personal"), ("c.md", "meeting with personal meetup"),
            ("d.md", "they said \"hello\" to each other in star wars"), ("e.md", "wars of a star, meeting"),
        ]);
        for (query, names) in [
            ("meeting work", "a"), ("meeting OR work", "a c e"), ("meeting work OR meetup personal", "a b c"),
            ("meeting (work OR meetup) personal", "c"), ("meeting -work", "c e"), ("meeting -work -meetup", "e"),
            ("meeting -(work about)", "c e"), ("meeting -(personal work)", "a c e"), ("star wars", "d e"), ("\"star wars\"", "d"),
            ("\"they said \\\"hello\\\" to each other\"", "d"), ("  ", ""), ("file:", ""), ("()", ""), ("(meeting work", "a"), ("meeting) work", "a"),
            ("OR work", "a"), ("ORwork", ""), ("\"star wa", "d"),
        ] { assert_eq!(found(&v, query), names, "{query}"); }
    }

    #[test]
    fn files_paths_and_case() {
        let v = vault(&[
            ("Daily notes/2022-07-01.md", "ikea HappyCat"), ("Daily notes/x.md", "IKEA happycat"), ("pic/202209.jpg", "ikea"),
            ("cat.md", "a dog"), ("board.canvas", r#"{"nodes":[{"type":"text","text":"canvas ikea"}],"edges":[]}"#), ("note.txt", "ikea"), (".hidden/h.md", "ikea"),
        ]);
        for (query, names) in [
            ("file:.jpg", "pic/202209.jpg"), ("file:202209", "pic/202209.jpg"), ("202209", ""), ("path:\"Daily notes/2022-07\"", "Daily notes/2022-07-01"),
            ("path:/\\d{4}-\\d{2}-\\d{2}/", "Daily notes/2022-07-01"), ("file:daily", ""), ("daily", "Daily notes/2022-07-01 Daily notes/x"),
            ("match-case:HappyCat", "Daily notes/2022-07-01"), ("ignore-case:ikea", "Daily notes/2022-07-01 Daily notes/x board.canvas"),
            ("content:cat", "Daily notes/2022-07-01 Daily notes/x"), ("cat", "Daily notes/2022-07-01 Daily notes/x cat"), ("md", ""),
            ("-ikea", "cat"), ("file:.jpg OR dog", "cat pic/202209.jpg"), ("-file:x", "Daily notes/2022-07-01 board.canvas cat"), ("path:pic -dog", "pic/202209.jpg"),
        ] { assert_eq!(found(&v, query), names, "{query}"); }
        let case = |q| search(v.path(), q, &Options { match_case: true, ..Default::default() }).unwrap().files.len();
        assert_eq!((case("IKEA"), case("ignore-case:IKEA"), case("happyCat")), (1, 3, 0));
    }

    #[test]
    fn tags_lines_blocks_sections_and_tasks() {
        let v = vault(&[
            ("a.md", "mix the flour #work/urgent\n\ndog\ncat\n\n# One\nbird\n\nfish\n# Two\nhorse\n"),
            ("b.md", "---\ntags: [work, home]\n---\nmix\nflour\n\ndog\n\ncat\n"),
            ("c.md", "#myjob/work `#work` #workshop #123\n```\n#work\n- [ ] call\n```\n"),
            ("d.md", "- [ ] call mum\n  tomorrow\n- [x] email bob\n- call nobody\n    - [ ] nested pay\n"),
            ("e.md", "- dog\n- cat\n  - pig\n"),
        ]);
        for (query, names) in [
            ("tag:#work", "a b"), ("tag:work", "a b"), ("tag:#work/urgent", "a"), ("tag:#workshop", "c"), ("tag:(#home OR #workshop)", "b c"), ("tag:#123", ""), ("#work", "a c"),
            ("line:(mix flour)", "a"), ("-line:mix", "c d e"), ("block:(dog cat)", "a"), ("block:(cat pig)", ""), ("section:(bird fish)", "a"), ("section:(fish horse)", ""), ("section:(two horse)", "a"),
            ("task:call", "d"), ("task:(call OR email)", "d"), ("task:tomorrow", "d"), ("task:nobody", ""), ("task-todo:email", ""), ("task-done:email", "d"), ("task-done:call", ""),
            ("task-todo:pay", "d"), ("task:\"\"", "d"), ("task:x", ""), ("line:/^cat$/", "a b"),
        ] { assert_eq!(found(&v, query), names, "{query}"); }
        assert_eq!(run(&v, "task:\"\"").files[0].rows.len(), 3);
    }

    #[test]
    fn properties() {
        let v = vault(&[
            ("a.md", "---\naliases: [Name, Star Wars]\nstatus: Draft\nduration: 4\n---\nmeeting"),
            ("b.md", "---\naliases:\nstatus: Published\nduration: 6.5\ndue: 2026-02-01\n---\nmeeting"),
            ("c.md", "---\naliases: []\nstatus: \"\"\nduration: 5\n---\nmeeting"), ("d.md", "aliases: Name\nstatus"),
        ]);
        for (query, names) in [
            ("[aliases]", "a b c"), ("[Aliases:name]", "a"), ("[aliases:Nam]", ""), ("[aliases:Star Wars]", "a"), ("[aliases:\"Star Wars\"]", "a"), ("[aliases:null]", "b"), ("[status:null]", ""),
            ("[status:Draft OR Published]", "a b"), ("[status:/^pub/]", "b"), ("[/^stat/:draft]", "a"), ("meeting [duration:<5]", "a"), ("meeting [duration:>5]", "b"), ("[duration:>=5]", "b c"),
            ("[\"duration\":\"<5\"]", "a"), ("[due:<2026-03-01]", "b"), ("[status:draft", "a"), ("-[aliases]", "d"), ("[aliases:null OR name]", "a b"), ("[]", ""),
        ] { assert_eq!(found(&v, query), names, "{query}"); }
    }

    #[test]
    fn regular_expressions() {
        let v = vault(&[("a.md", "on 2022-01-01 a/b [x] é"), ("b.md", "no date 22-1-1\nfoo bar")]);
        for (query, names) in [
            ("/\\d{4}-\\d{2}-\\d{2}/", "a"), ("/a\\/b/", "a"), ("/^foo/", "b"), ("/foo(?= bar)/", "b"), ("/[[x]+\\]/", "a"), ("/\\u00e9/", "a"), ("/(o)\\1/", "b"), ("/date[^]*foo/", "b"), ("/no", ""), ("-/foo/ date", ""),
            ("/no\\ date/", "b"), ("/\\\"/", ""),
        ] { assert_eq!(found(&v, query), names, "{query}"); }
        assert!(search(v.path(), "/(/", &Options::default()).unwrap_err().contains("not a valid"));
        // Neither stops the app: many levels, and an expression that would take forever.
        assert!(search(v.path(), &"(".repeat(5000), &Options::default()).is_err());
        assert!(search(v.path(), &"-".repeat(5000), &Options::default()).is_err());
        let slow = vault(&[("a.md", &format!("{}b", "a".repeat(3000)))]);
        assert_eq!(found(&slow, "/(?=(a+)+$)c/"), "");
    }

    #[test]
    fn rows_show_marked_text() {
        let long = format!("{} needle {}", "é".repeat(500), "ü".repeat(500));
        let v = vault(&[("Needle.md", &format!("one\r\ntwo needle, 😀 Needle\n\n{long}\n"))]);
        let r = run(&v, "needle");
        let f = &r.files[0];
        assert_eq!((f.count, f.rows.len(), r.matches), (3, 2, 3));
        assert_eq!((f.rows[0].line, f.rows[0].column, f.rows[1].line, f.rows[1].column), (2, 4, 4, 501));
        assert_eq!(f.rows[0].pieces.iter().map(|p| if p.1 { format!("<{}>", p.0) } else { p.0.clone() }).collect::<String>(), "two <needle>, 😀 <Needle>");
        assert!(f.rows[1].pieces[0].0 == "…" && f.rows[1].pieces.last().unwrap().0 == "…");
        assert_eq!(f.name, [("Needle".to_string(), true), (".md".to_string(), false)]);
        let more = search(v.path(), "needle", &Options { more_context: true, ..Default::default() }).unwrap();
        assert!(more.files[0].rows[0].pieces[0].0.starts_with("one"));
    }

    #[test]
    fn best_first_explained_excluded_and_stopped() {
        let v = vault(&[("cat.md", "x"), ("b.md", "a cat"), ("c.md", "cat cat cat"), ("old/d.md", "cat"), (".obsidian/app.json", r#"{"userIgnoreFilters":["old/","/^b/"]}"#)]);
        assert_eq!(run(&v, "cat").files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), ["cat.md", "c.md"]);
        let text: Vec<String> = run(&v, "cat -file:\"x y\" OR [a:<5]").explained.into_iter().map(|(l, t)| format!("{l} {t}")).collect();
        assert_eq!(text, ["0 Any of these:", "1 All of these:", "2 Text: cat", "2 Not this:", "3 File name matches:", "4 Exact text: “x y”", "1 Has the property:", "2 Text: a", "1 With the value:", "2 Is less than 5"]);
        NEWEST.store(10, Ordering::SeqCst);
        let numbered = |n| search(v.path(), "cat", &Options { number: Some(n), ..Default::default() }).unwrap().stopped;
        assert!(numbered(9) && !numbered(11));
        // Changed notes are read again.
        std::fs::write(v.path().join("c.md"), "nothing here").unwrap();
        assert_eq!(found(&v, "cat"), "cat");
    }

    #[test]
    fn sort_orders() {
        let v = vault(&[("b/A.md", "cat"), ("a/b.md", "cat cat"), ("C.md", "cat cat cat")]);
        for (name, days) in [("b/A.md", 2), ("a/b.md", 3), ("C.md", 1)] {
            let time = UNIX_EPOCH + std::time::Duration::from_secs(days * 86400);
            std::fs::File::options().write(true).open(v.path().join(name)).unwrap().set_modified(time).unwrap();
        }
        for (sort, names) in [("", "C.md a/b.md b/A.md"), ("name", "b/A.md a/b.md C.md"), ("name-desc", "C.md a/b.md b/A.md"), ("modified", "a/b.md b/A.md C.md"), ("modified-asc", "C.md b/A.md a/b.md")] {
            let r = search(v.path(), "cat", &Options { sort: sort.into(), ..Default::default() }).unwrap();
            assert_eq!(r.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>().join(" "), names, "{sort}");
        }
        assert!(["created", "created-asc"].iter().all(|s| search(v.path(), "cat", &Options { sort: s.to_string(), ..Default::default() }).unwrap().found == 3));
    }

    /// `SEARCH_VAULT=/some/vault cargo test time_a_vault -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn time_a_vault() {
        let root = PathBuf::from(std::env::var("SEARCH_VAULT").unwrap());
        for query in ["the", "e", "data format", "tag:#ai", "block:(data format)", "task-todo:\"\"", "/\\d{4}-\\d{2}-\\d{2}/", "[tags]", "file:.png", "-the"] {
            let start = std::time::Instant::now();
            let r = search(&root, query, &Options::default()).unwrap();
            println!("{query:24} {:5} ms, {} matches in {} files, {} kB", start.elapsed().as_millis(), r.matches, r.found, serde_json::to_string(&r).unwrap().len() / 1000);
        }
    }
}
