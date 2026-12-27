//! Wikitext, the markup of MediaWiki (Wikipedia), as a page.
//!
//! Templates are in a wiki, not in the file: they are shown by their name and
//! values. Conditions (`#if`, `#ifeq`, `#switch`) are worked out. Everything
//! from the file is escaped, and only harmless HTML tags are kept.

use crate::render::highlight_code;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const EXTENSIONS: [&str; 4] = ["wiki", "wikitext", "mediawiki", "mw"];
/// Deeper nesting is shown as it is written.
const MAX_DEPTH: usize = 24;

// Finished HTML waits in `stash`; in the text a number between these marks
// stands for it, so that nothing reads it as markup.
const INLINE: char = '\u{E000}';
const BLOCK: char = '\u{E002}';
const END: char = '\u{E001}';

const INLINE_TAGS: &[&str] = &["b", "i", "u", "s", "del", "ins", "em", "strong", "small", "big", "sup", "sub", "code", "tt", "kbd", "samp", "var", "cite", "q", "dfn", "abbr", "span", "bdi", "mark", "br", "wbr", "ruby", "rt", "rp", "rb"];
const BLOCK_TAGS: &[&str] = &["div", "center", "blockquote", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "hr", "table", "tr", "td", "th", "caption", "thead", "tbody", "tfoot"];
/// Tags that only say where a template's text is used.
const HIDDEN_TAGS: &[&str] = &["noinclude", "includeonly", "onlyinclude", "section", "templatestyles", "nowiki"];
const SWITCHES: &[&str] = &["TOC", "NOTOC", "FORCETOC", "NOEDITSECTION", "NEWSECTIONLINK", "NONEWSECTIONLINK", "NOGALLERY", "HIDDENCAT", "INDEX", "NOINDEX", "STATICREDIRECT", "DISAMBIG", "NOCONTENTCONVERT", "NOTITLECONVERT"];

/// `picture`: the address of a picture by its file name, if it is there.
pub fn to_html(source: &str, title: &str, picture: &dyn Fn(&str) -> Option<String>) -> String {
    let source = source.replace("\r\n", "\n").replace([INLINE, BLOCK, END], "");
    let mut page = Page { title, picture, stash: Vec::new(), refs: Vec::new(), refs_place: None, categories: Vec::new(), links: 0 };
    let text = page.strip(&source, true, 0);
    let text = page.expand_all(&text, 0);
    let mut html = page.blocks(&text, 0);
    let notes = page.references();
    match page.refs_place {
        Some(place) => page.stash[place] = notes,
        None => html.push_str(&notes),
    }
    if !page.categories.is_empty() {
        let list: Vec<String> = page.categories.iter().map(|c| format!("<span>{}</span>", attr(c))).collect();
        html.push_str(&format!("<div class=\"wiki-categories\">Categories: {}</div>", list.join(" ")));
    }
    let mut out = String::with_capacity(html.len() * 2);
    page.unstash(&html, &mut out);
    format!("<div class=\"wiki-page\">{out}</div>")
}

/// The file of the page that a link in `from` names: next to it, or anywhere
/// in the vault. Capitals do not matter, and `_` is a space.
pub fn find_page(from: &Path, root: Option<&Path>, name: &str) -> Option<PathBuf> {
    let key = |s: &str| s.replace('_', " ").trim().to_lowercase();
    let (folder, name) = name.trim_matches('/').rsplit_once('/').map_or(("", name), |(f, n)| (f, n));
    let wanted = key(name);
    let in_text = crate::file_types::extension_of(from) == "txt";
    let is_page = |p: &Path| {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        (EXTENSIONS.contains(&&*ext) || (in_text && ext == "txt")) && p.file_stem().is_some_and(|s| key(&s.to_string_lossy()) == wanted)
    };
    fn search(dir: &Path, depth: usize, is_page: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
        let mut entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
        entries.sort_by_key(|e| e.file_name());
        let is_dir = |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir());
        let here = entries.iter().find(|e| !is_dir(e) && is_page(&e.path())).map(|e| e.path());
        here.or_else(|| (depth > 0).then(|| entries.iter().filter(|e| is_dir(e)).find_map(|e| search(&e.path(), depth - 1, is_page))).flatten())
    }
    if wanted.is_empty() { return None; }
    let beside = search(&from.parent()?.join(folder), 0, &is_page);
    beside.or_else(|| search(root?, 8, &is_page))
}

struct Reference { name: String, content: Option<String>, uses: usize }

struct Page<'a> {
    title: &'a str,
    picture: &'a dyn Fn(&str) -> Option<String>,
    stash: Vec<String>,
    refs: Vec<Reference>,
    refs_place: Option<usize>,
    categories: Vec<String>,
    /// Web links without a text, which are numbered.
    links: usize,
}

// ---- Text and attributes ----

/// Escaped for a page; entities such as `&nbsp;` stay.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for (i, c) in s.char_indices() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '&' if !is_entity(&s[i + 1..]) => out.push_str("&amp;"),
            c => out.push(c),
        }
    }
    out
}

fn is_entity(rest: &str) -> bool {
    rest.bytes().take(12).position(|b| b == b';').is_some_and(|n| n > 1 && rest.bytes().take(n).enumerate().all(|(i, b)| b.is_ascii_alphanumeric() || (i == 0 && b == b'#')))
}

/// Without the marks of finished HTML, which may not be put in an attribute.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            INLINE | BLOCK => inside = true,
            END => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn attr(s: &str) -> String { esc(&plain(s)) }

pub fn encode(s: &str) -> String {
    plain(s).replace("&amp;", "&").bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_./".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn attributes(text: &str) -> Vec<(String, String)> {
    let text = plain(text);
    let mut found = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        rest = &rest[start..];
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let Some(value) = rest.strip_prefix('=') else { found.push((name, String::new())); continue };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split_once(q).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        found.push((name, value.to_string()));
        rest = after;
    }
    found
}

/// The harmless ones, ready to be put in a tag.
fn safe_attributes(text: &str) -> String {
    let mut out = String::new();
    let mut style = String::new();
    for (name, value) in attributes(text) {
        match name.as_str() {
            "colspan" | "rowspan" | "start" if value.parse::<u16>().is_ok_and(|n| n <= 1000) => out.push_str(&format!(" {name}=\"{value}\"")),
            "title" | "lang" | "dir" | "scope" => out.push_str(&format!(" {name}=\"{}\"", attr(&value))),
            "align" if ["left", "right", "center"].contains(&&*value) => style.push_str(&format!("text-align:{value};")),
            // Colors are left out: they are chosen for a white page.
            "style" => for (property, value) in value.split(';').filter_map(|p| p.split_once(':')) {
                let (property, value) = (property.trim().to_ascii_lowercase(), value.trim());
                if ["text-align", "vertical-align", "font-weight", "font-style", "text-decoration", "white-space"].contains(&&*property) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b" -.%".contains(&b)) {
                    style.push_str(&format!("{property}:{value};"));
                }
            },
            _ => {}
        }
    }
    if !style.is_empty() { out.push_str(&format!(" style=\"{style}\"")); }
    out
}

struct Tag<'t> { name: String, closing: bool, empty: bool, attributes: &'t str, len: usize }

/// The tag at the start of `text`.
fn tag_at(text: &str) -> Option<Tag<'_>> {
    let rest = text.strip_prefix('<')?;
    let closing = rest.starts_with('/');
    let rest = &rest[closing as usize..];
    let n = rest.bytes().position(|b| !b.is_ascii_alphanumeric()).unwrap_or(rest.len());
    if n == 0 || !matches!(rest.as_bytes().get(n), Some(b' ' | b'\n' | b'\t' | b'/' | b'>')) { return None; }
    let end = n + rest.as_bytes()[n..].iter().take(4000).position(|b| *b == b'>')?;
    let inner = &rest[n..end];
    Some(Tag { name: rest[..n].to_ascii_lowercase(), closing, empty: inner.ends_with('/'), attributes: inner.trim_end_matches('/'), len: 1 + closing as usize + end + 1 })
}

fn has_block_tag(line: &str) -> bool {
    line.match_indices('<').any(|(i, _)| tag_at(&line[i..]).is_some_and(|t| BLOCK_TAGS.contains(&&*t.name)))
}

/// The namespace of a link, in English or Spanish.
fn is_picture(space: &str) -> bool { ["file", "image", "archivo", "imagen"].contains(&&*space.trim().to_lowercase()) }
fn is_category(space: &str) -> bool { ["category", "categoría", "categoria"].contains(&&*space.trim().to_lowercase()) }

// ---- Braces ----

/// Where each `{{` and `{{{` begins → its end, and how many braces it has.
type Pairs = HashMap<usize, (usize, usize)>;

fn brace_pairs(text: &str) -> Pairs {
    let bytes = text.as_bytes();
    let (mut pairs, mut open, mut i) = (Pairs::new(), Vec::<(usize, usize)>::new(), 0);
    while i < bytes.len() {
        let b = bytes[i];
        let run = bytes[i..].iter().take_while(|c| **c == b).count();
        if b == b'{' && run > 1 {
            open.push((i, run));
        } else if b == b'}' {
            let mut left = run;
            while left > 1 {
                let Some((at, count)) = open.last_mut() else { break };
                let k = left.min(*count).min(3);
                *count -= k;
                pairs.insert(*at + *count, (i + run - left + k, k));
                left -= k;
                if *count < 2 { open.pop(); }
            }
        }
        i += if b == b'{' || b == b'}' { run } else { 1 };
    }
    pairs
}

/// Splits at `mark`, except inside braces and links.
fn split_top(text: &str, pairs: &Pairs, from: usize, to: usize, mark: u8, max: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let (mut parts, mut start, mut i) = (Vec::new(), from, from);
    while i < to {
        if let Some((end, _)) = pairs.get(&i).filter(|(end, _)| *end <= to) { i = *end; continue; }
        if bytes[i..to].starts_with(b"[[") {
            let line_end = text[i..to].find("]]");
            if let Some(n) = line_end { i += n + 2; continue; }
        }
        if bytes[i] == mark && parts.len() + 1 < max { parts.push((start, i)); start = i + 1; }
        i += 1;
    }
    parts.push((start, to));
    parts
}

impl Page<'_> {
    fn keep(&mut self, mark: char, html: String) -> String {
        self.stash.push(html);
        format!("{mark}{}{END}", self.stash.len() - 1)
    }

    fn unstash(&self, html: &str, out: &mut String) {
        let mut rest = html;
        while let Some(at) = rest.find([INLINE, BLOCK]) {
            out.push_str(&rest[..at]);
            let after = &rest[at + INLINE.len_utf8()..];
            let Some((n, next)) = after.split_once(END) else { return };
            if let Some(html) = n.parse::<usize>().ok().and_then(|n| self.stash.get(n)) { self.unstash(html, out); }
            rest = next;
        }
        out.push_str(rest);
    }

    // ---- First: what is not wikitext, and references ----

    fn strip(&mut self, text: &str, uses: bool, depth: usize) -> String {
        let lower = text.to_ascii_lowercase();
        let mut unclosed = HashSet::new();
        let (mut out, mut i) = (String::with_capacity(text.len()), 0);
        while let Some(n) = text[i..].find('<') {
            out.push_str(&text[i..i + n]);
            i += n;
            if text[i..].starts_with("<!--") {
                let end = text[i..].find("-->").map_or(text.len(), |n| i + n + 3);
                let line = out.rfind('\n').map_or(0, |n| n + 1);
                // A comment alone on its line takes the line with it.
                let next = text[end..].find('\n').filter(|n| text[end..end + n].trim().is_empty());
                match next {
                    Some(n) if out[line..].trim().is_empty() => { out.truncate(line); i = end + n + 1; }
                    _ => i = end,
                }
                continue;
            }
            let known = ["nowiki", "pre", "syntaxhighlight", "source", "math", "gallery", "ref", "references"];
            let Some(tag) = tag_at(&text[i..]).filter(|t| !t.closing && known.contains(&&*t.name)) else { out.push('<'); i += 1; continue };
            let start = i + tag.len;
            let (body, end) = if tag.empty { ("", start) } else {
                let close = format!("</{}", tag.name);
                let found = if unclosed.contains(&tag.name) { None } else { lower[start..].find(&close) };
                match found {
                    Some(n) => (&text[start..start + n], text[start + n..].find('>').map_or(text.len(), |m| start + n + m + 1)),
                    None if tag.name == "references" => ("", start),
                    None => { unclosed.insert(tag.name.clone()); out.push('<'); i += 1; continue; }
                }
            };
            let options = attributes(tag.attributes);
            let option = |name: &str| options.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
            let kept = match tag.name.as_str() {
                "nowiki" => self.keep(INLINE, esc(body)),
                "pre" => self.keep(BLOCK, format!("<pre>{}</pre>", esc(body.strip_prefix('\n').unwrap_or(body)))),
                "syntaxhighlight" | "source" if option("inline").is_some() => self.keep(INLINE, format!("<code>{}</code>", crate::syntax::escape_html(body))),
                "syntaxhighlight" | "source" => {
                    let html = highlight_code(body.trim_matches('\n'), &option("lang").unwrap_or_default());
                    self.keep(BLOCK, html)
                }
                "math" => {
                    let block = option("display").as_deref() == Some("block");
                    let tex = encode(body.trim());
                    if block { self.keep(BLOCK, format!("<div class=\"math-block\" data-tex=\"{tex}\"></div>")) } else { self.keep(INLINE, format!("<span class=\"math-inline\" data-tex=\"{tex}\"></span>")) }
                }
                "gallery" => {
                    let pictures: String = body.lines().filter(|l| !l.trim().is_empty()).map(|l| {
                        let (name, caption) = l.split_once('|').unwrap_or((l, ""));
                        let name = name.split_once(':').filter(|(space, _)| is_picture(space)).map_or(name, |(_, n)| n);
                        self.picture(name.trim(), caption.trim(), true, "", depth + 1)
                    }).collect();
                    self.keep(BLOCK, format!("<div class=\"wiki-gallery\">{pictures}</div>"))
                }
                "ref" => {
                    let content = if depth < MAX_DEPTH && !body.trim().is_empty() { Some(self.strip(body, uses, depth + 1)) } else { None };
                    self.reference(option("name").unwrap_or_default(), content, uses)
                }
                _ => {
                    if depth < MAX_DEPTH { self.strip(body, false, depth + 1); }
                    self.references_here()
                }
            };
            out.push_str(&kept);
            i = end;
        }
        out.push_str(&text[i..]);
        out
    }

    fn reference(&mut self, name: String, content: Option<String>, used: bool) -> String {
        let n = match self.refs.iter().position(|r| !name.is_empty() && r.name == name) {
            Some(n) => n,
            None => { self.refs.push(Reference { name, content: None, uses: 0 }); self.refs.len() - 1 }
        };
        let entry = &mut self.refs[n];
        if entry.content.is_none() { entry.content = content; }
        if !used { return String::new(); }
        entry.uses += 1;
        let (n, uses) = (n + 1, entry.uses);
        self.keep(INLINE, format!("<sup class=\"wiki-ref\"><a name=\"ref-{n}-{uses}\"></a><a href=\"#note-{n}\">[{n}]</a></sup>"))
    }

    fn references_here(&mut self) -> String {
        if self.refs_place.is_some() { return String::new(); }
        self.refs_place = Some(self.stash.len());
        self.keep(BLOCK, String::new())
    }

    fn references(&mut self) -> String {
        if self.refs.is_empty() { return String::new(); }
        let contents: Vec<_> = self.refs.iter().map(|r| (r.content.clone(), r.uses)).collect();
        let mut out = String::from("<ol class=\"wiki-refs\">");
        for (i, (content, uses)) in contents.into_iter().enumerate() {
            let n = i + 1;
            let text = match content {
                Some(c) => { let c = self.expand_all(&c, 1); self.inline(c.trim(), 1) }
                None => "<em>This reference has no text in the file.</em>".to_string(),
            };
            let back: String = (1..=uses.min(20)).map(|u| format!("<a href=\"#ref-{n}-{u}\" title=\"Back to the text\">↑</a> ")).collect();
            out.push_str(&format!("<li><a name=\"note-{n}\"></a>{back}{text}</li>"));
        }
        out + "</ol>"
    }

    // ---- Second: templates, parameters and conditions ----

    fn expand_all(&mut self, text: &str, depth: usize) -> String {
        let pairs = brace_pairs(text);
        self.expand(text, &pairs, 0, text.len(), depth)
    }

    fn expand(&mut self, text: &str, pairs: &Pairs, from: usize, to: usize, depth: usize) -> String {
        let (mut out, mut i) = (String::new(), from);
        while let Some(n) = text[i..to].find('{') {
            let at = i + n;
            out.push_str(&text[i..at]);
            match pairs.get(&at).filter(|(end, _)| *end <= to && depth < MAX_DEPTH) {
                Some(&(end, braces)) => {
                    let html = if braces == 3 { self.parameter(text, pairs, at + 3, end - 3, depth) } else { self.call(text, pairs, at + 2, end - 2, depth) };
                    out.push_str(&html);
                    i = end;
                }
                None => { out.push('{'); i = at + 1; }
            }
        }
        out.push_str(&text[i..to]);
        out
    }

    /// `{{{name|default}}}`: a page shown by itself has the default.
    fn parameter(&mut self, text: &str, pairs: &Pairs, from: usize, to: usize, depth: usize) -> String {
        match split_top(text, pairs, from, to, b'|', 3)[..] {
            [_, (a, b), ..] => self.expand(text, pairs, a, b, depth + 1),
            _ => self.keep(INLINE, format!("<code class=\"wiki-code\">{{{{{{{}}}}}}}</code>", attr(&text[from..to]))),
        }
    }

    fn call(&mut self, text: &str, pairs: &Pairs, from: usize, to: usize, depth: usize) -> String {
        let parts = split_top(text, pairs, from, to, b'|', usize::MAX);
        let name = self.expand(text, pairs, parts[0].0, parts[0].1, depth + 1).trim().to_string();
        let part = |page: &mut Self, n: usize| parts.get(n).map(|(a, b)| page.expand(text, pairs, *a, *b, depth + 1).trim().to_string()).unwrap_or_default();
        match name.as_str() {
            // The way to write "|" where it would be markup.
            "!" => return if depth == 0 { self.keep(INLINE, "|".into()) } else { "|".into() },
            "=" => return "=".into(),
            "PAGENAME" | "FULLPAGENAME" | "BASEPAGENAME" | "SUBPAGENAME" => return self.title.to_string(),
            _ => {}
        }
        if let Some((function, first)) = name.split_once(':') {
            let first = first.trim();
            match function.trim().to_lowercase().as_str() {
                "#if" => return part(self, if first.is_empty() { 2 } else { 1 }),
                "#ifeq" => { let second = part(self, 1); return part(self, if first == second { 2 } else { 3 }); }
                "#switch" => return self.switch(text, pairs, first, &parts[1..], depth),
                "lc" => return first.to_lowercase(),
                "uc" => return first.to_uppercase(),
                f @ ("ucfirst" | "lcfirst") => {
                    let mut chars = first.chars();
                    let Some(c) = chars.next() else { return String::new() };
                    return if f == "ucfirst" { c.to_uppercase().collect::<String>() } else { c.to_lowercase().collect() } + chars.as_str();
                }
                "defaultsort" | "displaytitle" => return String::new(),
                f if f.starts_with('#') => {
                    let source = esc(&text[from..to]);
                    return self.keep(INLINE, format!("<code class=\"wiki-code\">{{{{{source}}}}}</code>"));
                }
                _ => {}
            }
        }
        let name = name.strip_prefix("Template:").or_else(|| name.strip_prefix("Plantilla:")).unwrap_or(&name).trim().to_string();
        let kind = name.to_lowercase();
        if ["reflist", "references", "listaref"].contains(&&*kind) { return self.references_here(); }

        let mut values = Vec::new();
        let mut unnamed = 0;
        for &(a, b) in &parts[1..] {
            let (key, value) = match split_top(text, pairs, a, b, b'=', 2)[..] {
                [(a, b), (c, d)] => (Some(plain(text[a..b].trim())), (c, d)),
                _ => { unnamed += 1; (None, (a, b)) }
            };
            values.push((key, self.expand(text, pairs, value.0, value.1, depth + 1).trim().to_string()));
        }
        if kind.starts_with("cite ") || kind == "citation" { return self.citation(&values, depth); }
        let label = attr(&name);
        let alone = depth == 0 && text[..from - 2].chars().next_back().is_none_or(|c| c == '\n') && text[to + 2..].chars().next().is_none_or(|c| c == '\n');
        if (alone && unnamed < values.len()) || text[from..to].contains('\n') {
            let mut n = 0;
            let rows: String = values.into_iter().map(|(key, value)| {
                let key = key.unwrap_or_else(|| { n += 1; n.to_string() });
                if value.is_empty() { return String::new(); }
                format!("<tr><th>{}</th><td>{}</td></tr>", attr(&key), self.content(&value, depth + 1))
            }).collect();
            return self.keep(BLOCK, format!("<table class=\"wiki-template\"><caption title=\"The file has the values of this template, not how it looks\">{label} <small>template</small></caption>{rows}</table>"));
        }
        let list: Vec<String> = values.into_iter().filter(|(_, v)| !v.is_empty()).map(|(key, value)| {
            let value = self.inline(&value, depth + 1);
            key.map_or(value.clone(), |k| format!("{} = {value}", attr(&k)))
        }).collect();
        let html = format!("<span class=\"wiki-chip\" title=\"Template\"><b>{label}</b>{}{}</span>", if list.is_empty() { "" } else { ": " }, list.join(", "));
        if alone { self.keep(BLOCK, format!("<div>{html}</div>")) } else { self.keep(INLINE, html) }
    }

    fn switch(&mut self, text: &str, pairs: &Pairs, value: &str, parts: &[(usize, usize)], depth: usize) -> String {
        let (mut found, mut other) = (false, None);
        for (i, &(a, b)) in parts.iter().enumerate() {
            match split_top(text, pairs, a, b, b'=', 2)[..] {
                [(a, b), result] => {
                    let case = self.expand(text, pairs, a, b, depth + 1);
                    if found || case.trim() == value { other = Some(result); break; }
                    if case.trim() == "#default" { other = Some(result); }
                }
                _ if i + 1 == parts.len() => other = Some((a, b)),
                // A case without a result has the one of the next.
                _ => found |= self.expand(text, pairs, a, b, depth + 1).trim() == value,
            }
        }
        other.map(|(a, b)| self.expand(text, pairs, a, b, depth + 1).trim().to_string()).unwrap_or_default()
    }

    /// `{{cite web|title=…|url=…}}`, as references have it.
    fn citation(&mut self, values: &[(Option<String>, String)], depth: usize) -> String {
        let get = |names: &[&str]| names.iter().find_map(|n| values.iter().find(|(k, v)| k.as_deref() == Some(*n) && !v.is_empty())).map(|(_, v)| v.clone());
        let mut parts = Vec::new();
        let author = get(&["author", "author1", "autor"]).or_else(|| get(&["last", "last1", "apellidos"]).map(|last| match get(&["first", "first1", "nombre"]) { Some(first) => format!("{last}, {first}"), None => last }));
        parts.extend(author.map(|a| self.inline(&a, depth + 1)));
        if let Some(title) = get(&["title", "título", "titulo"]) {
            let title = self.inline(&title, depth + 1);
            parts.push(match get(&["url"]).filter(|u| is_web(u)) { Some(url) => format!("<a href=\"{}\">{title}</a>", attr(&url)), None => format!("<i>{title}</i>") });
        }
        for names in [&["work", "website", "newspaper", "journal", "magazine", "obra"][..], &["publisher", "editorial"], &["date", "year", "fecha", "año"], &["isbn"], &["doi"]] {
            if let Some(value) = get(names) {
                let value = self.inline(&value, depth + 1);
                parts.push(if ["isbn", "doi"].contains(&names[0]) { format!("{} {value}", names[0].to_uppercase()) } else { value });
            }
        }
        self.keep(INLINE, format!("<span>{}.</span>", parts.join(". ")))
    }

    // ---- Third: paragraphs, headings, lists and tables ----

    /// Text of a table cell or a template: a page of its own if it has lines.
    fn content(&mut self, text: &str, depth: usize) -> String {
        if text.contains('\n') || text.starts_with(['*', '#', ':', ';', BLOCK]) { self.blocks(text, depth) } else { self.inline(text, depth) }
    }

    fn blocks(&mut self, text: &str, depth: usize) -> String {
        if depth > MAX_DEPTH { return esc(text); }
        let lines: Vec<&str> = text.split('\n').collect();
        let mut out = String::new();
        let mut paragraph: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();
            let table = line.trim_start_matches([':', ' ', '\t']).starts_with("{|");
            let raw = trimmed.contains(BLOCK) || has_block_tag(trimmed);
            let preformatted = line.starts_with(' ') && !trimmed.is_empty() && !raw && !table;
            let level = heading_level(trimmed);
            let redirect = (i == 0 && depth == 0).then(|| ["#redirect", "#redirección", "#redireccion"].iter().find(|r| trimmed.to_lowercase().starts_with(**r)).map(|r| trimmed.chars().skip(r.chars().count()).collect::<String>())).flatten();
            let list = redirect.is_none() && line.starts_with(['*', '#', ':', ';']) && !table;
            let rule = line.starts_with("----");
            if !(trimmed.is_empty() || table || raw || preformatted || level > 0 || list || rule || redirect.is_some()) {
                paragraph.push(line);
                i += 1;
                continue;
            }
            self.paragraph(&mut paragraph, &mut out, depth);
            if table {
                let end = table_end(&lines, i);
                out.push_str(&self.table(&lines[i..end], depth + 1));
                i = end;
                continue;
            }
            if list {
                let end = i + lines[i..].iter().take_while(|l| l.starts_with(['*', '#', ':', ';']) && !l.trim_start_matches([':', ' ']).starts_with("{|")).count();
                self.list(&lines[i..end], &mut out, depth);
                i = end;
                continue;
            }
            if preformatted {
                let end = i + lines[i..].iter().take_while(|l| l.starts_with(' ') && !l.trim().is_empty() && !l.contains(BLOCK) && !has_block_tag(l)).count();
                let text: Vec<&str> = lines[i..end].iter().map(|l| &l[1..]).collect();
                out.push_str(&format!("<pre>{}</pre>", self.inline(&text.join("\n"), depth)));
                i = end;
                continue;
            }
            if let Some(target) = redirect {
                out.push_str(&format!("<p>↪ This page redirects to {}</p>", self.inline(target.trim_start_matches(':').trim(), depth)));
            } else if raw {
                out.push_str(&self.inline(line, depth));
                out.push('\n');
            } else if level > 0 {
                let title = self.inline(trimmed[level..trimmed.len() - level].trim(), depth);
                out.push_str(&format!("<h{level}>{title}</h{level}>\n"));
            } else if rule {
                out.push_str("<hr>");
                let rest = line.trim_start_matches('-').trim();
                if !rest.is_empty() { out.push_str(&format!("<p>{}</p>", self.inline(rest, depth))); }
            }
            i += 1;
        }
        self.paragraph(&mut paragraph, &mut out, depth);
        out
    }

    fn paragraph(&mut self, lines: &mut Vec<&str>, out: &mut String, depth: usize) {
        if lines.is_empty() { return; }
        let html = self.inline(&lines.join("\n"), depth);
        lines.clear();
        // Only a category or a switch.
        if html.trim().is_empty() { return; }
        // A figure cannot be in a paragraph.
        let tag = if html.contains("<figure") { "div" } else { "p" };
        out.push_str(&format!("<{tag}>{}</{tag}>\n", html.trim()));
    }

    fn list(&mut self, lines: &[&str], out: &mut String, depth: usize) {
        // The open lists: their mark, and the tag of the open item.
        let mut open: Vec<(char, &str)> = Vec::new();
        let same = |a: char, b: char| a == b || (matches!(a, ':' | ';') && matches!(b, ':' | ';'));
        let outer = |c: char| match c { '*' => "ul", '#' => "ol", _ => "dl" };
        let item = |c: char| match c { ';' => "dt", ':' => "dd", _ => "li" };
        for line in lines {
            let marks: Vec<char> = line.chars().take_while(|c| "*#:;".contains(*c)).take(MAX_DEPTH).collect();
            let text = line[marks.len()..].trim();
            let common = open.iter().zip(&marks).take_while(|((a, _), b)| same(*a, **b)).count();
            while open.len() > common {
                let (mark, tag) = open.pop().unwrap();
                out.push_str(&format!("</{tag}></{}>", outer(mark)));
            }
            if common == marks.len() {
                let last = open.last_mut().unwrap();
                let tag = item(marks[common - 1]);
                out.push_str(&format!("</{}><{tag}>", last.1));
                *last = (marks[common - 1], tag);
            }
            for &mark in &marks[common..] {
                out.push_str(&format!("<{}><{}>", outer(mark), item(mark)));
                open.push((mark, item(mark)));
            }
            // "; term : meaning" on one line.
            match (marks.last() == Some(&';')).then(|| term_end(text)).flatten() {
                Some(n) => {
                    let (term, meaning) = (self.inline(text[..n].trim(), depth), self.inline(text[n + 1..].trim(), depth));
                    out.push_str(&format!("{term}</dt><dd>{meaning}"));
                    *open.last_mut().unwrap() = (':', "dd");
                }
                None => out.push_str(&self.inline(text, depth)),
            }
        }
        while let Some((mark, tag)) = open.pop() { out.push_str(&format!("</{tag}></{}>", outer(mark))); }
        out.push('\n');
    }

    fn table(&mut self, lines: &[&str], depth: usize) -> String {
        if depth > MAX_DEPTH { return esc(&lines.join("\n")); }
        struct Cell { tag: &'static str, attributes: String, text: String }
        let first = lines[0].trim_start_matches([':', ' ', '\t']);
        let mut caption: Option<String> = None;
        let mut before = String::new();
        let mut rows: Vec<(String, Vec<Cell>)> = vec![(String::new(), Vec::new())];
        let mut in_caption = false;
        let mut i = 1;
        while i < lines.len() {
            let line = lines[i].trim_start();
            let cells = |rows: &mut Vec<(String, Vec<Cell>)>, parts: Vec<&str>, tag| for part in parts {
                let (attributes, text) = match part.split_once('|') {
                    Some((a, t)) if !a.contains("[[") && !a.contains(INLINE) => (safe_attributes(a), t),
                    _ => (String::new(), part),
                };
                rows.last_mut().unwrap().1.push(Cell { tag, attributes, text: text.to_string() });
            };
            if line.starts_with("|}") { break; }
            if let Some(rest) = line.strip_prefix("|-") {
                rows.push((safe_attributes(rest.trim_start_matches('-')), Vec::new()));
                in_caption = false;
            } else if let Some(rest) = line.strip_prefix("|+") {
                caption = Some(rest.split_once('|').filter(|(a, _)| !a.contains("[[")).map_or(rest, |(_, t)| t).to_string());
                in_caption = true;
            } else if let Some(rest) = line.strip_prefix('|') {
                cells(&mut rows, rest.split("||").collect(), "td");
                in_caption = false;
            } else if let Some(rest) = line.strip_prefix('!') {
                cells(&mut rows, rest.split("!!").flat_map(|p| p.split("||")).collect(), "th");
                in_caption = false;
            } else {
                // More text of the same cell, which may be a table.
                let end = if line.starts_with("{|") { table_end(lines, i) } else { i + 1 };
                let text = lines[i..end].join("\n");
                let target = if in_caption { caption.as_mut() } else { rows.last_mut().unwrap().1.last_mut().map(|c| &mut c.text) };
                let target = target.unwrap_or(&mut before);
                target.push('\n');
                target.push_str(&text);
                i = end;
                continue;
            }
            i += 1;
        }
        let mut out = String::new();
        if !before.trim().is_empty() { out.push_str(&self.blocks(&before, depth)); }
        out.push_str(&format!("<table{}>", safe_attributes(first.trim_start_matches("{|"))));
        if let Some(caption) = caption { out.push_str(&format!("<caption>{}</caption>", self.inline(caption.trim(), depth))); }
        for (attributes, cells) in rows.into_iter().filter(|(_, c)| !c.is_empty()) {
            out.push_str(&format!("<tr{attributes}>"));
            for cell in cells {
                let text = cell.text.trim();
                let html = if text.contains('\n') || cell.text.starts_with('\n') { self.blocks(text, depth) } else { self.inline(text, depth) };
                out.push_str(&format!("<{0}{1}>{html}</{0}>", cell.tag, cell.attributes));
            }
            out.push_str("</tr>");
        }
        out + "</table>\n"
    }

    // ---- Fourth: the text of a line ----

    fn inline(&mut self, text: &str, depth: usize) -> String {
        if depth > MAX_DEPTH { return esc(text); }
        let mut line = Line::default();
        let mut i = 0;
        while i < text.len() {
            let rest = &text[i..];
            let n = rest.find(['\'', '[', '<', '\n', '_', 'h']).unwrap_or(rest.len());
            if n > 0 { line.text(&esc_from(text, i, i + n)); i += n; continue; }
            i += match rest.as_bytes()[0] {
                b'\'' => {
                    let quotes = rest.bytes().take_while(|b| *b == b'\'').count();
                    line.quotes(quotes);
                    quotes
                }
                b'\n' => { line.end(); line.text("\n"); 1 }
                b'[' => match if rest.starts_with("[[") { self.link(rest, depth) } else { self.web_link(rest, depth) } {
                    Some((html, len)) => { line.text(&html); len }
                    None => { line.text("["); 1 }
                },
                b'<' => match tag_at(rest) {
                    Some(t) if INLINE_TAGS.contains(&&*t.name) || BLOCK_TAGS.contains(&&*t.name) => {
                        let void = ["br", "hr", "wbr"].contains(&&*t.name);
                        if t.closing && !void { line.text(&format!("</{}>", t.name)); }
                        else {
                            // Links lead to an id by the name of an anchor.
                            if let Some((_, id)) = attributes(t.attributes).into_iter().find(|(n, v)| n == "id" && !v.is_empty()) { line.text(&format!("<a name=\"{}\"></a>", attr(&id))); }
                            line.text(&format!("<{}{}>", t.name, safe_attributes(t.attributes)));
                            if t.empty && !void { line.text(&format!("</{}>", t.name)); }
                        }
                        t.len
                    }
                    Some(t) if HIDDEN_TAGS.contains(&&*t.name) => t.len,
                    _ => { line.text("&lt;"); 1 }
                },
                b'_' => match rest.strip_prefix("__").and_then(|r| r.split_once("__")).filter(|(word, _)| SWITCHES.contains(word)) {
                    Some((word, _)) => word.len() + 4,
                    None => { let n = rest.bytes().take_while(|b| *b == b'_').count(); line.text(&rest[..n]); n }
                },
                _ => {
                    let in_word = text[..i].chars().next_back().is_some_and(char::is_alphanumeric);
                    let end = if in_word || !(rest.starts_with("http://") || rest.starts_with("https://")) { 0 } else {
                        let url = &rest[..rest.find(|c: char| c.is_whitespace() || "<>\"[]|".contains(c) || [INLINE, BLOCK].contains(&c)).unwrap_or(rest.len())];
                        let marks: &[char] = if url.contains('(') { &[',', ';', '.', ':', '!', '?', '\''] } else { &[',', ';', '.', ':', '!', '?', '\'', ')'] };
                        url.trim_end_matches(marks).len()
                    };
                    if end > 8 { let url = attr(&rest[..end]); line.text(&format!("<a href=\"{url}\">{url}</a>")); end } else { line.text("h"); 1 }
                }
            };
        }
        line.end();
        line.html
    }

    /// `[[Page|text]]`, a picture or a category.
    fn link(&mut self, text: &str, depth: usize) -> Option<(String, usize)> {
        let (mut open, mut i) = (0, 0);
        let bytes = text.as_bytes();
        loop {
            match bytes.get(i..i + 2)? {
                b"[[" => { open += 1; i += 2; }
                b"]]" => { open -= 1; i += 2; if open == 0 { break; } }
                _ => i += 1,
            }
            if i > 20_000 { return None; }
        }
        let inner = &text[2..i - 2];
        let (target, label) = inner.split_once('|').map_or((inner, None), |(t, l)| (t, Some(l)));
        let shown = target.trim().starts_with(':');
        let target = target.trim().trim_start_matches(':').trim();
        if target.is_empty() || target.contains(['[', ']', '{', '}', '<', '>', '\n']) { return None; }
        if let Some((space, name)) = target.split_once(':').filter(|_| !shown) {
            if is_category(space) {
                let name = plain(name.trim());
                if !self.categories.contains(&name) { self.categories.push(name); }
                return Some((String::new(), i));
            }
            if is_picture(space) {
                let parts: Vec<&str> = split_links(label.unwrap_or_default());
                let is_option = |p: &str| {
                    let p = p.trim();
                    ["thumb", "thumbnail", "miniatura", "miniaturadeimagen", "frame", "framed", "frameless", "border", "left", "right", "center", "none", "upright", "izquierda", "derecha", "centro"].contains(&p) || (p.ends_with("px") && p.trim_end_matches("px").bytes().all(|b| b.is_ascii_digit() || b == b'x'))
                        || ["alt=", "link=", "upright=", "lang=", "page=", "class="].iter().any(|o| p.starts_with(o))
                };
                let framed = parts.iter().any(|p| ["thumb", "thumbnail", "miniatura", "miniaturadeimagen", "frame", "framed"].contains(&p.trim()));
                let width = parts.iter().find_map(|p| p.trim().strip_suffix("px")?.split('x').next()?.parse::<u16>().ok()).map(|w| format!(" width=\"{w}\"")).unwrap_or_default();
                let caption = parts.iter().rev().find(|p| !is_option(p)).map_or("", |p| p.trim());
                return Some((self.picture(name.trim(), caption, framed, &width, depth), i));
            }
        }
        let (page, part) = target.split_once('#').map_or((target, None), |(p, s)| (p, Some(s)));
        let href = match part {
            Some(part) => format!("{}#{}", encode(page), encode(&part.replace('_', " "))),
            None => encode(page),
        };
        let label = match label.map(str::trim) {
            None => attr(target),
            // "[[Mercury (planet)|]]" reads "Mercury".
            Some("") => attr(page.rsplit_once(':').map_or(page, |(_, p)| p).split(" (").next().unwrap_or(page)),
            Some(label) => self.inline(label, depth + 1),
        };
        // "[[bus]]es": the letters after a link are part of it.
        let trail: String = text[i..].chars().take_while(|c| c.is_alphabetic()).collect();
        Some((format!("<a href=\"{href}\">{label}{}</a>", attr(&trail)), i + trail.len()))
    }

    /// `[https://… text]`
    fn web_link(&mut self, text: &str, depth: usize) -> Option<(String, usize)> {
        let end = text.find([']', '\n']).filter(|n| text.as_bytes()[*n] == b']')?;
        let inner = &text[1..end];
        let (url, label) = inner.split_once([' ', '\t']).unwrap_or((inner, ""));
        if !is_web(url) { return None; }
        let label = if label.trim().is_empty() { self.links += 1; format!("[{}]", self.links) } else { self.inline(label.trim(), depth + 1) };
        let url = if url.starts_with("//") { format!("https:{url}") } else { url.to_string() };
        Some((format!("<a href=\"{}\">{label}</a>", attr(&url)), end + 1))
    }

    fn picture(&mut self, name: &str, caption: &str, framed: bool, width: &str, depth: usize) -> String {
        let name = plain(name);
        let text = self.inline(caption, depth + 1);
        let html = match (self.picture)(&name) {
            Some(src) => format!("<img src=\"{src}\" alt=\"{}\"{width}>", attr(if caption.is_empty() { &name } else { caption })),
            None => format!("<span class=\"wiki-missing\" title=\"This file is not in the folder or the vault\">🖼 {}</span>", attr(&name)),
        };
        let html = if framed { format!("<figure class=\"wiki-figure\">{html}<figcaption>{text}</figcaption></figure>") } else { html };
        self.keep_figure(html, framed)
    }

    /// Kept, as its address is long, but seen as a figure by `paragraph`.
    fn keep_figure(&mut self, html: String, framed: bool) -> String {
        if !framed { return self.keep(INLINE, html); }
        let inner = html.trim_start_matches("<figure class=\"wiki-figure\">").trim_end_matches("</figure>").to_string();
        format!("<figure class=\"wiki-figure\">{}</figure>", self.keep(INLINE, inner))
    }
}

fn is_web(url: &str) -> bool { ["https://", "http://", "mailto:", "//"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s)) && url.len() > s.len()) }

/// `esc` of a part, seeing what follows it.
fn esc_from(text: &str, from: usize, to: usize) -> String {
    let part = &text[from..to];
    match part.rfind('&').filter(|n| !part[*n..].contains(';') && is_entity(&text[from + n + 1..])) {
        Some(n) => format!("{}&{}", esc(&part[..n]), esc(&part[n + 1..])),
        None => esc(part),
    }
}

/// Splits at "|", except inside links.
fn split_links(text: &str) -> Vec<&str> { split_top(text, &Pairs::new(), 0, text.len(), b'|', usize::MAX).into_iter().map(|(a, b)| &text[a..b]).collect() }

fn heading_level(line: &str) -> usize {
    let (start, end) = (line.bytes().take_while(|b| *b == b'=').count(), line.bytes().rev().take_while(|b| *b == b'=').count());
    let level = start.min(end).min(6);
    if level > 0 && line.len() > 2 * level && !line[level..line.len() - level].trim().is_empty() { level } else { 0 }
}

/// The line after the table that starts at `from`, or the end if it is not closed.
fn table_end(lines: &[&str], from: usize) -> usize {
    let mut open = 0;
    for (i, line) in lines.iter().enumerate().skip(from) {
        let line = line.trim_start_matches([':', ' ', '\t']);
        if line.starts_with("{|") { open += 1; }
        else if line.starts_with("|}") { open -= 1; if open == 0 { return i + 1; } }
    }
    lines.len()
}

/// The ":" between a term and its meaning, not one of an address or a link.
fn term_end(text: &str) -> Option<usize> {
    let (mut links, mut in_tag) = (0, false);
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'[' => links += 1,
            b']' => links -= 1,
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            b':' if links <= 0 && !in_tag && !bytes[i + 1..].starts_with(b"//") => return Some(i),
            _ => {}
        }
    }
    None
}

/// HTML of a line whose `''` and `'''` are paired at its end.
#[derive(Default)]
struct Line { html: String, start: usize, /** Where they are in `html`, and how many. */ marks: Vec<(usize, usize)> }

impl Line {
    fn text(&mut self, html: &str) { self.html.push_str(html); }

    fn quotes(&mut self, n: usize) {
        // One is an apostrophe, and so is what is over 2, 3 or 5.
        let (extra, mark) = match n { 1 => (1, 0), 2 | 3 | 5 => (0, n), 4 => (1, 3), n => (n - 5, 5) };
        self.html.push_str(&"'".repeat(extra));
        if mark > 0 { self.marks.push((self.html.len(), mark)); }
    }

    fn end(&mut self) {
        let count = |n| self.marks.iter().filter(|(_, m)| *m == n || *m == 5).count();
        // "L'''amour''": one bold is an apostrophe and an italic.
        let mut apostrophe = None;
        if count(2) % 2 == 1 && count(3) % 2 == 1 {
            let bold = |test: &dyn Fn(&str) -> bool| self.marks.iter().position(|(at, m)| *m == 3 && test(&self.html[self.start..*at]));
            let single = |s: &str| { let mut c = s.chars().rev(); c.next().is_some_and(|c| c != ' ') && c.next().is_none_or(|c| c == ' ') };
            apostrophe = bold(&single).or_else(|| bold(&|s| !s.ends_with(' '))).or_else(|| bold(&|_| true));
        }
        let source = self.html.split_off(self.start);
        let (mut at, mut open) = (0, Vec::<&str>::new());
        for (i, (position, mark)) in std::mem::take(&mut self.marks).into_iter().enumerate() {
            self.html.push_str(&source[at..position - self.start]);
            at = position - self.start;
            let tags: &[&str] = if apostrophe == Some(i) { self.html.push('\''); &["i"] } else { match mark { 2 => &["i"], 3 => &["b"], _ if open.last() == Some(&"b") => &["b", "i"], _ => &["i", "b"] } };
            for &tag in tags { toggle(&mut self.html, &mut open, tag); }
        }
        self.html.push_str(&source[at..]);
        for tag in open.into_iter().rev() { self.html.push_str(&format!("</{tag}>")); }
        self.start = self.html.len();
    }
}

fn toggle(html: &mut String, open: &mut Vec<&str>, tag: &'static str) {
    match open.iter().position(|t| *t == tag) {
        None => { open.push(tag); html.push_str(&format!("<{tag}>")); }
        Some(n) => {
            // Another one inside it is closed and opened again.
            for t in open[n..].iter().rev() { html.push_str(&format!("</{t}>")); }
            open.remove(n);
            for t in &open[n..] { html.push_str(&format!("<{t}>")); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(source: &str) -> String {
        let html = to_html(source, "My page", &|name| (name == "Here.png").then(|| "data:image/png;base64,AA".to_string()));
        html.strip_prefix("<div class=\"wiki-page\">").unwrap().strip_suffix("</div>").unwrap().trim().to_string()
    }

    #[test]
    fn text_formatting() {
        assert_eq!(html("''i'' '''b''' '''''both''''' it's"), "<p><i>i</i> <b>b</b> <i><b>both</b></i> it's</p>");
        assert_eq!(html("'''''a''' b''"), "<p><i><b>a</b> b</i></p>");
        assert_eq!(html("'''''a'' b'''"), "<p><i><b>a</b></i><b> b</b></p>");
        assert_eq!(html("L'''amour''"), "<p>L'<i>amour</i></p>");
        assert_eq!(html("''open\nnext"), "<p><i>open</i>\nnext</p>");
        assert_eq!(html("a & b &nbsp; &#91;x < y"), "<p>a &amp; b &nbsp; &#91;x &lt; y</p>");
        assert_eq!(html("&hellip; &there"), "<p>&hellip; &amp;there</p>");
        assert_eq!(html("one\ntwo\n\nthree __NOTOC__ a__b"), "<p>one\ntwo</p>\n<p>three  a__b</p>");
        assert_eq!(html(" code ''x''\n more"), "<pre>code <i>x</i>\nmore</pre>");
    }

    #[test]
    fn headings_lists_and_lines() {
        assert_eq!(html("== A ==\n=== B ===\n----"), "<h2>A</h2>\n<h3>B</h3>\n<hr>");
        assert_eq!(html("= = ="), "<h1>=</h1>");
        assert_eq!(html("== no"), "<p>== no</p>");
        assert_eq!(html("* a\n** b\n* c\n# d"), "<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul><ol><li>d</li></ol>");
        assert_eq!(html("; t\n: d\n; x : y"), "<dl><dt>t</dt><dd>d</dd><dt>x</dt><dd>y</dd></dl>");
        assert_eq!(html("; https://a.org/x"), "<dl><dt><a href=\"https://a.org/x\">https://a.org/x</a></dt></dl>");
        assert_eq!(html("#REDIRECT [[Other]]"), "<p>↪ This page redirects to <a href=\"Other\">Other</a></p>");
    }

    #[test]
    fn links() {
        assert_eq!(html("[[Intel 4004|the ''4004'']] [[bus]]es [[A#B c|]]"), "<p><a href=\"Intel%204004\">the <i>4004</i></a> <a href=\"bus\">buses</a> <a href=\"A#B%20c\">A</a></p>");
        assert_eq!(html("[https://a.org/m The manual] [https://b.org] see https://c.org/x. (https://d.org)"), "<p><a href=\"https://a.org/m\">The manual</a> <a href=\"https://b.org\">[1]</a> see <a href=\"https://c.org/x\">https://c.org/x</a>. (<a href=\"https://d.org\">https://d.org</a>)</p>");
        assert_eq!(html("[[open [x] [[Category:Sample|key]]"), "<p>[[open [x]</p>\n<div class=\"wiki-categories\">Categories: <span>Sample</span></div>");
        assert_eq!(html("[[:Category:Sample]]"), "<p><a href=\"Category%3ASample\">Category:Sample</a></p>");
        assert_eq!(html("[[File:Here.png|20px|x]]"), "<p><img src=\"data:image/png;base64,AA\" alt=\"x\" width=\"20\"></p>");
        let missing = html("[[File:Die photo.jpg|thumb|A [[link|text]] here]]");
        assert!(missing.starts_with("<div><figure class=\"wiki-figure\"><span class=\"wiki-missing\"") && missing.contains("<figcaption>A <a href=\"link\">text</a> here</figcaption>"), "{missing}");
    }

    #[test]
    fn tables() {
        let table = "{| class=\"wikitable\"\n|+ Registers\n|-\n! Name !! Bits\n|-\n| A || colspan=2 | 4\n|-\n| [[a|b]]\n* one\n|}";
        assert_eq!(html(table), "<table><caption>Registers</caption><tr><th>Name</th><th>Bits</th></tr><tr><td>A</td><td colspan=\"2\">4</td></tr><tr><td><p><a href=\"a\">b</a></p>\n<ul><li>one</li></ul>\n</td></tr></table>");
        assert_eq!(html("{|\n| a\n{|\n| b\n|}\n| c\n|}\nafter"), "<table><tr><td><p>a</p>\n<table><tr><td>b</td></tr></table>\n</td><td>c</td></tr></table>\n<p>after</p>");
        assert_eq!(html("{|\n| a"), "<table><tr><td>a</td></tr></table>");
        assert_eq!(html("{|\n| {{!}} x\n|}"), "<table><tr><td>| x</td></tr></table>");
    }

    #[test]
    fn templates_and_conditions() {
        assert_eq!(html("{{{clock|1 MHz}}} {{{x}}}"), "<p>1 MHz <code class=\"wiki-code\">{{{x}}}</code></p>");
        assert_eq!(html("{{#if: {{{year|}}} | Year: {{{year}}} | Year unknown }}"), "<p>Year unknown</p>");
        assert_eq!(html("{{#ifeq: a | a | yes | no }} {{#switch: b | a = 1 | b | c = 2 | 3 }} {{#switch: z | a = 1 | 3 }} {{uc:x}} {{PAGENAME}}"), "<p>yes 2 3 X My page</p>");
        assert!(html("{{#expr: 1 < 2}}").contains("{{#expr: 1 &lt; 2}}"));
        assert_eq!(html("a {{unit|5|kind=km}}"), "<p>a <span class=\"wiki-chip\" title=\"Template\"><b>unit</b>: 5, kind = km</span></p>");
        let info = html("{{Infobox CPU\n| name = Sample [[CPU|x]]\n| year = {{b|1971}}\n| no =\n}}\nText");
        assert!(info.contains("Infobox CPU <small>template</small>") && info.contains("<th>name</th><td>Sample <a href=\"CPU\">x</a></td>") && info.contains("1971") && !info.contains("<th>no</th>"), "{info}");
        assert!(info.ends_with("<p>Text</p>"), "{info}");
        assert_eq!(html("{{never closed [[ and '''x"), "<p>{{never closed [[ and <b>x</b></p>");
    }

    #[test]
    fn references_and_what_is_not_wikitext() {
        let text = html("A<ref name=\"d\">Sheet, ''1972''.</ref> b<ref name=d />\n\n<references />\nend");
        assert!(text.contains("<a href=\"#note-1\">[1]</a>") && text.contains("name=\"ref-1-2\"") && text.contains("Sheet, <i>1972</i>.</li></ol>") && text.ends_with("<p>end</p>"), "{text}");
        assert!(html("A<ref>{{cite web|title=T|url=https://a.org|date=2020}}</ref>").contains("<a href=\"https://a.org\">T</a>. 2020."));
        assert!(html("A<ref name=x />").contains("no text in the file"));
        assert_eq!(html("a\n<!-- {{ [[ -->\nb <!-- c -->d"), "<p>a\nb d</p>");
        assert_eq!(html("<nowiki>''no'' {{no}} <b></nowiki>"), "<p>''no'' {{no}} &lt;b&gt;</p>");
        assert_eq!(html("<pre>\n''x'' [[y]]</pre>"), "<pre>''x'' [[y]]</pre>");
        assert!(html("<syntaxhighlight lang=\"python\">x = '''a'''</syntaxhighlight>").starts_with("<pre class=\"code\">"));
        assert!(html("<math>a < b & c</math>").contains("<span class=\"math-inline\" data-tex=\"a%20%3C%20b%20%26%20c\">"));
        assert_eq!(html("<ref>open ''x''"), "<p>&lt;ref&gt;open <i>x</i></p>");
    }

    #[test]
    fn nothing_harmful_gets_through() {
        for bad in ["<script>alert(1)</script>", "<img src=x onerror=alert(1)>", "<b onclick=\"alert(1)\">x</b>", "<a href=\"javascript:alert(1)\">x</a>", "[javascript:alert(1) x]", "<iframe src=x></iframe>",
            "<span style=\"background:url(x)\">x</span>", "<span title=\"{{a|\" onclick=alert(1) x=\"}}\">x</span>", "[https://a\"onclick=alert(1) x]", "{| onclick=alert(1)\n| onclick=alert(1) | x\n|}", "[[a\" onclick=\"b|x]]", "{{a\"><script>|b=<script>}}", "<ref name=\"a\"><script></ref>"] {
            let html = html(bad);
            for tag in html.split('<').skip(1).map(|t| t.split('>').next().unwrap()) {
                assert!(!["script", "img", "iframe"].iter().any(|t| tag.starts_with(t)) && !tag.contains("url("), "{bad} → {html}");
                // Outside of quoted values.
                assert!(!tag.split('"').step_by(2).any(|p| p.contains("on")  && p.contains('=') && (p.contains("onclick") || p.contains("onerror"))), "{bad} → {html}");
            }
            assert!(!html.contains("href=\"javascript"), "{html}");
        }
    }

    #[test]
    fn strange_text_ends_quickly() {
        let start = std::time::Instant::now();
        for piece in ["{{", "{{{", "}}", "[[", "[[a|", "<ref>", "<!--", "{|\n", "{|\n|", "'''''", "*#:;", "''a'''", "{{a|", "<b>", "|-\n", "=", "{{#if:", "é{{ñ|", "[https://a "] {
            for n in [1, 7, 3000] { html(&piece.repeat(n)); }
            html(&format!("{}x{}", piece.repeat(400), "}}]]|}".repeat(400)));
        }
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn pages_are_found_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        for f in ["Start.wiki", "Intel_4004.wiki", "sub/Other page.mediawiki", "note.md"] { std::fs::write(dir.path().join(f), "x").unwrap(); }
        let find = |name: &str| find_page(&dir.path().join("Start.wiki"), Some(dir.path()), name).map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().into_owned());
        assert_eq!(find("intel 4004").as_deref(), Some("Intel_4004.wiki"));
        assert_eq!(find("Other_page").as_deref(), Some("sub/Other page.mediawiki"));
        assert_eq!(find("sub/Other page").as_deref(), Some("sub/Other page.mediawiki"));
        assert_eq!(find("note"), None);
    }
}
