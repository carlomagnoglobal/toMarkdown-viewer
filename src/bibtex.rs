//! Bibliography databases (.bib).

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Entry { pub kind: String, pub key: String, pub line: usize, fields: Vec<(String, String)> }

impl Entry {
    pub fn get(&self, name: &str) -> Option<&str> { self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()) }
    pub fn sort_name(&self) -> String {
        let names = names(self.get("author").or(self.get("editor")).or(self.get("key")).unwrap_or_default());
        names.split(" and ").next().unwrap_or_default().split(", ").next().unwrap_or_default().rsplit(' ').next().unwrap_or_default().to_lowercase()
    }
}

/// "Lamport", "Doe and Roe" or "Doe et al.", as in the text.
pub fn short_names(entry: &Entry) -> String {
    let all = names(entry.get("author").or(entry.get("editor")).unwrap_or_default());
    let people: Vec<&str> = all.trim_end_matches(" et al.").split(" and ").flat_map(|p| p.split(", ")).filter(|p| !["Jr.", "Sr.", "II", "III"].contains(p)).collect();
    let last = |p: &str| if p.starts_with('{') { p.to_string() } else { p.rsplit(' ').next().unwrap_or_default().to_string() };
    match people[..] {
        [one] if !all.ends_with(" et al.") => last(one),
        [a, b] if !all.ends_with(" et al.") => format!("{} and {}", last(a), last(b)),
        [] => String::new(),
        [first, ..] => format!("{} et al.", last(first)),
    }
}

#[derive(Default)]
pub struct Bib { pub entries: Vec<Entry>, pub preamble: String }

/// Text between the entries is a comment. A damaged entry ends at the next "@".
pub fn parse(text: &str) -> Bib {
    let mut p = Parser { text: text.chars().collect(), at: 0, line: 1 };
    let mut words: HashMap<String, String> = [("jan", "January"), ("feb", "February"), ("mar", "March"), ("apr", "April"), ("may", "May"), ("jun", "June"), ("jul", "July"), ("aug", "August"), ("sep", "September"), ("oct", "October"), ("nov", "November"), ("dec", "December")].map(|(a, b)| (a.to_string(), b.to_string())).into();
    let mut bib = Bib::default();
    while let Some(c) = p.next() {
        if c != '@' { continue; }
        let line = p.line;
        let kind = p.word().to_lowercase();
        p.space();
        let Some(open) = p.peek().filter(|c| "{(".contains(*c)) else { continue };
        p.next();
        match kind.as_str() {
            "comment" => { p.at -= 1; p.value(&words); }
            "preamble" => bib.preamble += &p.value(&words),
            "string" => { p.space(); let name = p.word().to_lowercase(); p.space(); if p.eat('=') { let v = p.value(&words); words.insert(name, v); } }
            _ => {
                let mut key = String::new();
                while p.peek().is_some_and(|c| !",}\n".contains(c)) { key.extend(p.next()); }
                let mut entry = Entry { kind, key: key.trim().to_string(), line, fields: Vec::new() };
                loop {
                    while p.peek().is_some_and(|c| c.is_whitespace() || c == ',') { p.next(); }
                    let name = p.word().to_lowercase();
                    p.space();
                    if name.is_empty() || !p.eat('=') { break; }
                    let value = p.value(&words);
                    if !value.trim().is_empty() { entry.fields.push((name, value)); }
                }
                p.space();
                p.eat(if open == '{' { '}' } else { ')' });
                if !entry.key.is_empty() { bib.entries.push(entry); }
            }
        }
    }
    bib
}

struct Parser { text: Vec<char>, at: usize, line: usize }

impl Parser {
    fn peek(&self) -> Option<char> { self.text.get(self.at).copied() }
    fn next(&mut self) -> Option<char> { let c = self.peek()?; self.at += 1; if c == '\n' { self.line += 1; } Some(c) }
    fn eat(&mut self, c: char) -> bool { self.peek() == Some(c) && self.next().is_some() }
    fn space(&mut self) { while self.peek().is_some_and(char::is_whitespace) { self.next(); } }
    fn word(&mut self) -> String {
        let mut out = String::new();
        while self.peek().is_some_and(|c| c.is_alphanumeric() || "-_:.+/'".contains(c)) { out.extend(self.next()); }
        out
    }

    /// `{text}`, `"text"`, a number or a name, joined by "#".
    fn value(&mut self, words: &HashMap<String, String>) -> String {
        let mut out = String::new();
        loop {
            self.space();
            match self.peek() {
                Some(mark @ ('{' | '"')) => {
                    self.next();
                    let mut open = 0;
                    while let Some(c) = self.next() {
                        match c {
                            '\\' => { out.push(c); out.extend(self.next()); continue; }
                            '"' if mark == '"' && open == 0 => break,
                            '{' => open += 1,
                            '}' if open == 0 => break,
                            '}' => open -= 1,
                            _ => {}
                        }
                        out.push(c);
                    }
                }
                _ => { let w = self.word(); if w.is_empty() { return out; } out += words.get(&w.to_lowercase()).unwrap_or(&w); }
            }
            self.space();
            if !self.eat('#') { return out; }
        }
    }
}

/// With what it does not say itself from the entry in its `crossref`.
pub fn with_parent(entry: &Entry, all: &[Entry]) -> Entry {
    let mut entry = entry.clone();
    if let Some(parent) = entry.get("crossref").and_then(|key| all.iter().find(|e| e.key.eq_ignore_ascii_case(key.trim()))) {
        for (name, value) in &parent.fields {
            if entry.get(name).is_none() && name != "key" { entry.fields.push((name.clone(), value.clone())); }
        }
        if entry.get("booktitle").is_none() && entry.kind.starts_with("in") {
            if let Some(title) = parent.get("title") { entry.fields.push(("booktitle".into(), title.into())); }
        }
    }
    entry
}

/// "Lamport, Leslie and Knuth, D." → "Leslie Lamport and D. Knuth".
pub fn names(text: &str) -> String {
    let (mut list, mut open) = (vec![String::new()], 0);
    for word in text.split_whitespace() {
        if word == "and" && open == 0 { list.push(String::new()); continue; }
        open += word.matches('{').count() as i32 - word.matches('}').count() as i32;
        let last = list.last_mut().unwrap();
        if !last.is_empty() { last.push(' '); }
        last.push_str(word);
    }
    let mut list: Vec<String> = list.into_iter().filter(|n| !n.is_empty()).map(|n| {
        let parts: Vec<&str> = if n.contains('{') && n.starts_with('{') { vec![&n] } else { n.split(", ").collect() };
        match parts[..] { [last, first] => format!("{first} {last}"), [last, junior, first] => format!("{first} {last}, {junior}"), _ => n.clone() }
    }).collect();
    let last = list.pop().unwrap_or_default();
    let last = if last == "others" { "et al.".to_string() } else { last };
    if list.is_empty() { return last; }
    format!("{}{}{last}", list.join(", "), if last == "et al." { " " } else { " and " })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries() {
        let bib = parse("Free text, a@b.\n@string{acm = \"ACM\"}\n@Article{one, author = {Doe, Jane and {The Group}}, title=\"A {B} \\\"o\", month = jul, year = 1986, journal = acm # { Press},}\n@inproceedings(two, crossref={BOOK}, title={T})\n@proceedings{book, title={The Book}, year=2001}\n@misc{broken, title = {never closed");
        let e = &bib.entries;
        assert_eq!(e.iter().map(|e| (e.key.as_str(), e.line)).collect::<Vec<_>>(), [("one", 3), ("two", 4), ("book", 5), ("broken", 6)]);
        assert_eq!((e[0].get("journal"), e[0].get("month"), e[0].get("title")), (Some("ACM Press"), Some("July"), Some("A {B} \\\"o")));
        let two = with_parent(&e[1], e);
        assert_eq!((two.get("booktitle"), two.get("year"), two.get("title")), (Some("The Book"), Some("2001"), Some("T")));
        assert_eq!(names("Doe, Jane and {The Group} and others"), "Jane Doe, {The Group} et al.");
        assert_eq!(names("Ana Paz and Luis Gil"), "Ana Paz and Luis Gil");
        assert_eq!(e[0].sort_name(), "doe");
        let short = |a: &str| short_names(&parse(&format!("@book{{k, author={{{a}}}}}")).entries[0]);
        assert_eq!(["Doe, Jane", "Ana Paz and Gil, Luis", "A B and C D and E F", "A B and others"].map(short), ["Doe", "Paz and Gil", "B et al.", "B et al."]);
    }
}
