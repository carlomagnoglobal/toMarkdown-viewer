//! DocLang (https://www.doclang.ai): documents as XML (.dclg), alone or in a
//! ZIP package with their pictures (.dclx). Shows them as a page, looks for
//! mistakes, and reads and writes the document inside a package.

use crate::syntax::escape_html as esc;
use fancy_regex::Regex;
use once_cell::sync::Lazy;
use roxmltree::{Document, Node};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

const NAMESPACE: &str = "https://www.doclang.ai/ns/v0";
/// What says something about an element, in the order in which it must come.
const HEAD: [&str; 11] = ["label", "thread", "xref", "href", "layer", "location", "caption", "description", "summary", "custom", "meta"];
const CELLS: [&str; 9] = ["fcel", "ecel", "ched", "rhed", "corn", "srow", "lcel", "ucel", "xcel"];
const FORMATS: [&str; 8] = ["bold", "italic", "strikethrough", "underline", "superscript", "subscript", "rtl", "handwriting"];
const TOP: [&str; 19] = [
    "text", "heading", "code", "formula", "page_header", "page_footer", "footnote", "list", "group", "surface", "field_region", "field_heading",
    "field_item", "key", "value", "picture", "table", "index", "track",
];
const OTHERS: [&str; 25] = [
    "doclang", "head", "page_break", "default_resolution", "content", "marker", "hint", "checkbox", "redaction", "src", "tabular", "ldiv", "nl", "bdiv",
    "hours", "minutes", "seconds", "msecs", "chapter", "frame", "audio", "cover", "voice", "meta", "custom",
];
const TIMES: [&str; 4] = ["hours", "minutes", "seconds", "msecs"];
/// Deeper elements are shown by their text only.
const MAX_DEPTH: usize = 120;
/// Of a package's document, and of each picture in it.
const MAX_PART: u64 = 64 << 20;

// ---- Files ----

/// Whether a text is a DocLang document, by its first element.
pub fn is_doclang(head: &str) -> bool {
    static ROOT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\A\x{feff}?\s*(?:<\?[^>]*\?>\s*|<!--(?:(?!-->)[\s\S])*-->\s*)*<(?:[\w.-]+:)?doclang[\s/>]").unwrap());
    ROOT.is_match(head).unwrap_or(false)
}

fn has_package_name(path: &Path) -> bool { path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dclx")) }

pub fn is_package(path: &Path) -> bool {
    let mut start = [0; 2];
    has_package_name(path) && std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && &start == b"PK"
}

/// Whether text saved here belongs into a package: an existing or a new one.
pub fn saves_as_package(path: &Path) -> bool { has_package_name(path) && (!path.exists() || is_package(path)) }

const DAMAGED: &str = "This DocLang package is damaged or incomplete.";
type Package = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn open_package(path: &Path) -> Result<Package, String> {
    zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?)).map_err(|_| DAMAGED.into())
}

fn part(zip: &mut Package, name: &str) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    zip.by_name(name).ok()?.take(MAX_PART + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= MAX_PART).then_some(data)
}

/// The name of the document in a package, by the package's own list.
fn main_part(zip: &mut Package) -> Result<String, String> {
    let listed = part(zip, "_rels/.rels").and_then(|rels| {
        let rels = String::from_utf8(rels).ok()?;
        let doc = Document::parse(rels.trim_start_matches('\u{feff}')).ok()?;
        let target = doc.descendants().find(|n| n.attribute("Type").is_some_and(|t| t.ends_with("/relationships/document")))?.attribute("Target")?;
        Some(target.trim_start_matches("./").trim_start_matches('/').to_string())
    });
    [listed, Some("document.xml".into())].into_iter().flatten().find(|n| zip.index_for_name(n).is_some())
        .ok_or_else(|| "This DocLang package has no document in it.".into())
}

/// The document in a package.
pub fn read_package(path: &Path) -> Result<Vec<u8>, String> {
    let mut zip = open_package(path)?;
    let name = main_part(&mut zip)?;
    part(&mut zip, &name).ok_or_else(|| DAMAGED.into())
}

/// A picture or sound in a package, as a `data:` address.
fn package_media(path: &Path, uri: &str) -> Option<String> {
    let mut zip = open_package(path).ok()?;
    let main = main_part(&mut zip).ok()?;
    let mut place: Vec<&str> = if uri.starts_with('/') { Vec::new() } else { main.split('/').collect() };
    place.pop();
    for step in uri.split('/') {
        match step { "" | "." => {} ".." => { place.pop()?; } s => place.push(s) }
    }
    let name = place.join("/");
    let mime = match name.rsplit_once('.')?.1.to_lowercase().as_str() {
        "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "svg" => "image/svg+xml", "bmp" => "image/bmp", "avif" => "image/avif",
        "mp3" => "audio/mpeg", "wav" => "audio/wav", "ogg" | "oga" | "opus" => "audio/ogg", "m4a" => "audio/mp4", "flac" => "audio/flac", "aac" => "audio/aac",
        _ => return None,
    };
    use base64::Engine;
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(part(&mut zip, &name)?)))
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/document.xml" ContentType="application/vnd.doclang.document+xml"/>
</Types>
"#;
const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://doclang.ai/ns/package/2026/relationships/document" Target="document.xml"/>
</Relationships>
"#;

/// The bytes of a package with this document. Everything else in the package
/// at `path` is copied as it is; without one, a new package is made.
pub fn package_with(path: &Path, document: &str) -> Result<Vec<u8>, String> {
    let failed = |e: zip::result::ZipError| format!("The package could not be written: {e}");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let add = |out: &mut zip::ZipWriter<_>, name: &str, text: &str| {
        out.start_file(name, options).map_err(failed)?;
        out.write_all(text.as_bytes()).map_err(|e| e.to_string())
    };
    if path.exists() {
        let mut zip = open_package(path)?;
        let main = main_part(&mut zip)?;
        for i in 0..zip.len() {
            let file = zip.by_index_raw(i).map_err(failed)?;
            if file.name() == main { add(&mut out, &main, document)?; } else { out.raw_copy_file(file).map_err(failed)?; }
        }
    } else {
        for (name, text) in [("[Content_Types].xml", CONTENT_TYPES), ("_rels/.rels", RELATIONSHIPS), ("document.xml", document)] { add(&mut out, name, text)?; }
    }
    Ok(out.finish().map_err(failed)?.into_inner())
}

// ---- The page ----

pub struct Page {
    pub html: String,
    /// The written text, for counting.
    pub text: String,
}

/// The document as a page. `media`: a picture or sound as a `data:` address.
/// The error says where the XML has a mistake.
pub fn to_html(source: &str, path: &Path, media: &dyn Fn(&str) -> Option<String>) -> Result<Page, String> {
    let source = source.trim_start_matches('\u{feff}');
    let doc = parse(source)?;
    let root = doc.root_element();
    let package = is_package(path);
    let find = |uri: &str| {
        if uri.starts_with("data:image/") || uri.starts_with("data:audio/") { return Some(uri.to_string()); }
        if is_web(uri) { return None; }
        let uri = crate::percent_decode(uri);
        if package { package_media(path, &uri) } else { media(&uri) }
    };
    let writer = Writer { media: &find, lines: line_starts(source), threads: RefCell::default(), unknown: RefCell::default(), page: RefCell::new(1) };
    let mut html = String::from("<div class=\"dl-page\">");
    html += &writer.flow(&children(root), 0);
    let unknown = writer.unknown.borrow();
    if !unknown.is_empty() {
        let names = unknown.iter().take(20).map(|n| format!("<code>{}</code>", esc(n))).collect::<Vec<_>>().join(", ");
        html += &format!("<p class=\"dl-unknown\">Not part of DocLang, shown by their text: {names}</p>");
    }
    if text_of(root, true).trim().is_empty() && !html.contains("<img") && !html.contains("<audio") && !html.contains("dl-value") { html += "<p class=\"dl-empty\">This document has no text yet.</p>"; }
    html += "</div>";
    Ok(Page { html, text: text_of(root, true) })
}

fn parse(source: &str) -> Result<Document<'_>, String> {
    let open = open_elements(source);
    if open.len() > TOO_DEEP { return Err("Line 1: The elements are nested too deeply to be shown".into()); }
    let doc = Document::parse(source).map_err(|e| {
        if let (roxmltree::Error::UnclosedRootNode, Some(at)) = (&e, open.last()) {
            let tag = source[*at + 1..].split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or_default();
            return format!("Line {}: <{tag}> is not closed", source[..*at].matches('\n').count() + 1);
        }
        let text = e.to_string();
        let text = text.split(" at ").next().unwrap_or(&text);
        format!("Line {}: {}{}", e.pos().row, text[..1].to_uppercase(), &text[1..])
    })?;
    if doc.root_element().tag_name().name() != "doclang" {
        let line = doc.text_pos_at(doc.root_element().range().start).row;
        return Err(format!("Line {line}: The first element is <{}>, but a DocLang document starts with <doclang>", doc.root_element().tag_name().name()));
    }
    Ok(doc)
}

/// The parser and the page go into elements one call at a time, so a file
/// made to be very deep could end the app.
const TOO_DEEP: usize = 500;

/// Where the elements start that are open at the end, or when there are too many.
fn open_elements(source: &str) -> Vec<usize> {
    let (mut open, mut at) = (Vec::new(), 0);
    while let Some(next) = source[at..].find('<') {
        at += next;
        let rest = &source[at..];
        let end = if rest.starts_with("<!--") { "-->" } else if rest.starts_with("<![CDATA[") { "]]>" } else { ">" };
        let Some(close) = rest.find(end) else { break };
        let tag = &rest[..close];
        if tag.starts_with("</") { open.pop(); } else if end == ">" && !tag.starts_with("<?") && !tag.starts_with("<!") && !tag.ends_with('/') { open.push(at); }
        if open.len() > TOO_DEEP { break; }
        at += close + end.len();
    }
    open
}

fn line_starts(source: &str) -> Vec<usize> { std::iter::once(0).chain(source.match_indices('\n').map(|(i, _)| i + 1)).collect() }
fn line_of(lines: &[usize], node: Node) -> usize { lines.partition_point(|s| *s <= node.range().start) }
fn children<'a>(node: Node<'a, 'a>) -> Vec<Node<'a, 'a>> { node.children().collect() }
fn name<'a>(node: Node<'a, 'a>) -> &'a str { if node.is_element() { node.tag_name().name() } else { "" } }
fn has_text(node: &Node) -> bool { node.is_text() && node.text().is_some_and(|t| !t.trim().is_empty()) }
fn is_web(url: &str) -> bool { ["https://", "http://", "mailto:"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s))) }

/// The text in an element; `all`: also of its captions and descriptions.
fn text_of(node: Node, all: bool) -> String {
    let mut out = String::new();
    for n in node.descendants() {
        if n.is_element() { if !FORMATS.contains(&n.tag_name().name()) && n.tag_name().name() != "content" { out.push('\n'); } continue; }
        if !n.is_text() { continue; }
        let outside = n.ancestors().skip(1).take_while(|a| *a != node).any(|a| {
            let name = a.tag_name().name();
            ["head", "meta", "custom"].contains(&name) || (!all && HEAD.contains(&name))
        });
        if !outside { out.push_str(n.text().unwrap_or_default()); }
    }
    out
}

/// Code and formulas: text in `<content>` as it is written, other text
/// without the indentation of the XML around it.
fn literal(node: Node) -> String {
    let kept = node.descendants().any(|n| n.tag_name().name() == "content");
    if kept {
        let mut out = String::new();
        for n in node.descendants().filter(|n| n.is_text()) {
            let up: Vec<_> = n.ancestors().skip(1).take_while(|a| *a != node).map(|a| a.tag_name().name()).collect();
            if up.iter().any(|a| HEAD.contains(a)) { continue; }
            let text = n.text().unwrap_or_default();
            if up.contains(&"content") || !text.trim().is_empty() { out.push_str(text); }
        }
        return out.trim_end_matches('\n').to_string();
    }
    let text = node.descendants().filter(|n| n.is_text() && !n.ancestors().skip(1).take_while(|a| *a != node).any(|a| HEAD.contains(&a.tag_name().name())))
        .map(|n| n.text().unwrap_or_default()).collect::<String>();
    let lines: Vec<&str> = text.lines().skip_while(|l| l.trim().is_empty()).collect();
    let space = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    // Text that starts right after its tag has no indentation to compare.
    let first = text.starts_with(|c: char| !c.is_whitespace()) as usize;
    let indent = lines.iter().skip(first).filter(|l| !l.trim().is_empty()).map(|l| space(l)).min().unwrap_or(0);
    lines.iter().enumerate().map(|(i, l)| if i < first { l } else { l.get(indent.min(space(l))..).unwrap_or_default() }).collect::<Vec<_>>().join("\n").trim_end().to_string()
}

#[derive(Default)]
struct Head<'a> {
    label: Option<&'a str>,
    thread: Option<&'a str>,
    link: Option<String>,
    layer: Option<&'a str>,
    captions: Vec<Node<'a, 'a>>,
    notes: Vec<(&'static str, String)>,
}

impl<'a> Head<'a> {
    fn of(nodes: &[Node<'a, 'a>]) -> Self {
        let mut head = Head::default();
        for n in nodes {
            match name(*n) {
                "label" => head.label = n.attribute("value").filter(|v| !v.is_empty() && *v != "undefined"),
                "thread" => head.thread = n.attribute("thread_id"),
                "xref" => head.link = n.attribute("thread_id").map(|t| format!("#dl-thread-{t}")),
                "href" => head.link = n.attribute("uri").filter(|u| is_web(u) || !u.split(['/', '?', '#']).next().unwrap_or_default().contains(':')).map(String::from),
                "layer" => head.layer = n.attribute("value").filter(|v| *v != "body"),
                "caption" => head.captions.push(*n),
                "description" => head.notes.push(("Description", text_of(*n, false).trim().to_string())),
                "summary" => head.notes.push(("Summary", text_of(*n, false).trim().to_string())),
                _ => {}
            }
        }
        head
    }
    fn linked(&self, html: String) -> String {
        match &self.link { Some(to) if !html.trim().is_empty() => format!("<a href=\"{}\">{html}</a>", esc(to)), _ => html }
    }
}

struct Writer<'m> {
    media: &'m dyn Fn(&str) -> Option<String>,
    lines: Vec<usize>,
    /// Threads that have a place to go to already.
    threads: RefCell<HashSet<String>>,
    unknown: RefCell<BTreeSet<String>>,
    page: RefCell<usize>,
}

impl Writer<'_> {
    fn attributes(&self, node: Node, head: &Head, class: &str) -> String {
        let mut out = format!(" data-line=\"{}\"", line_of(&self.lines, node));
        let class = [Some(class).filter(|c| !c.is_empty()).map(String::from), head.layer.map(|_| "dl-aside".to_string())].into_iter().flatten().collect::<Vec<_>>().join(" ");
        if !class.is_empty() { out += &format!(" class=\"{class}\""); }
        if let Some(t) = head.thread { if self.threads.borrow_mut().insert(t.to_string()) { out += &format!(" id=\"dl-thread-{}\"", esc(t)); } }
        if let Some(l) = head.label { out += &format!(" title=\"{}\"", esc(l)); }
        out
    }

    fn captions(&self, head: &Head, depth: usize) -> String {
        head.captions.iter().map(|c| self.inside(&children(*c), depth)).filter(|c| !c.trim().is_empty()).collect::<Vec<_>>().join("<br>")
    }
    fn notes(&self, head: &Head) -> String {
        head.notes.iter().filter(|n| !n.1.is_empty()).map(|(what, text)| format!("<p class=\"dl-note\"><b>{what}:</b> {}</p>", esc(text))).collect()
    }

    /// The content of an item, a cell or a text: it can have its own head.
    fn inside<'a>(&self, nodes: &[Node<'a, 'a>], depth: usize) -> String {
        let head = Head::of(nodes);
        // Such as the text of an item: its place is the item's.
        let place = head.thread.filter(|t| self.threads.borrow_mut().insert(t.to_string())).map(|t| format!("<a id=\"dl-thread-{}\"></a>", esc(t))).unwrap_or_default();
        place + &head.linked(self.flow(nodes, depth).trim().to_string())
    }

    fn flow<'a>(&self, nodes: &[Node<'a, 'a>], depth: usize) -> String {
        let text = nodes.iter().any(|n| has_text(n) || FORMATS.contains(&name(*n)) || name(*n) == "content");
        let mut out = String::new();
        for n in nodes {
            if n.is_text() { out += &esc(n.text().unwrap_or_default()); }
            else if n.is_element() && !HEAD.contains(&name(*n)) { out += &self.element(*n, text, depth + 1); }
        }
        out
    }

    /// `in_text`: the element stands between words.
    fn element<'a>(&self, n: Node<'a, 'a>, in_text: bool, depth: usize) -> String {
        if depth > MAX_DEPTH { return esc(&text_of(n, false)); }
        let nodes = children(n);
        let head = Head::of(&nodes);
        let all = |class: &str| self.attributes(n, &head, class);
        let block = |tag: &str, class: &str| {
            let captions = self.captions(&head, depth);
            let above = if captions.is_empty() { String::new() } else { format!("<p class=\"dl-caption\">{captions}</p>") };
            format!("<{tag}{}>{above}{}{}</{tag}>\n", all(class), head.linked(self.flow(&nodes, depth).trim().to_string()), self.notes(&head))
        };
        let around = |tag: &str| format!("<{tag}>{}</{}>", self.flow(&nodes, depth), tag.split(' ').next().unwrap_or(tag));
        match name(n) {
            "content" => format!("<span class=\"dl-keep\">{}</span>", esc(n.text().unwrap_or_default())),
            "bold" => around("strong"),
            "italic" => around("em"),
            "strikethrough" => around("s"),
            "underline" => around("u"),
            "superscript" => around("sup"),
            "subscript" => around("sub"),
            "rtl" => around("span dir=\"rtl\""),
            "handwriting" => around("span class=\"dl-hand\""),
            "hint" => around("span class=\"dl-hint\""),
            "marker" => format!("<span class=\"dl-mark\">{}</span> ", self.inside(&nodes, depth)),
            "checkbox" => {
                let on = n.attribute("class") == Some("selected");
                format!("<span class=\"dl-check\" role=\"img\" aria-label=\"{}\">{}</span> ", if on { "selected" } else { "not selected" }, if on { "☑" } else { "☐" })
            }
            "redaction" => {
                let text = n.text().unwrap_or_default().trim();
                format!("<span class=\"dl-redaction\" title=\"Redacted\">{}</span>", if text.is_empty() { "&nbsp;".repeat(12) } else { esc(text) })
            }
            "page_break" => {
                let mut page = self.page.borrow_mut();
                *page += 1;
                format!("<div class=\"dl-break\" role=\"separator\"><span>Page {page}</span></div>\n")
            }
            "head" => self.document_head(n),
            "text" | "voice" | "chapter" if in_text => format!("<span{}>{}</span>", all(""), self.inside(&nodes, depth)),
            "text" => {
                // A paragraph cannot hold a list or a table.
                let simple = head.captions.is_empty() && head.notes.iter().all(|x| x.1.is_empty())
                    && !nodes.iter().any(|c| c.is_element() && !HEAD.contains(&name(*c)) && !FORMATS.contains(&name(*c)) && !["content", "marker", "hint", "checkbox", "redaction"].contains(&name(*c)));
                block(if simple { "p" } else { "div" }, if simple { "" } else { "dl-text" })
            }
            "heading" => block(&format!("h{}", level(n)), ""),
            "field_heading" => block(&format!("h{}", (level(n) + 2).min(6)), "dl-field-heading"),
            "chapter" => block("h3", "dl-chapter"),
            "page_header" | "page_footer" => block("div", "dl-aside"),
            "footnote" => block("div", "dl-footnote"),
            "group" => block("div", "dl-group"),
            "surface" => block("section", "dl-surface"),
            "field_region" => block("section", "dl-form"),
            "field_item" => block("div", "dl-field"),
            "key" => block("div", "dl-key"),
            "value" => {
                let fill = n.attribute("class") == Some("fillable");
                block("div", if fill { "dl-value dl-fill" } else { "dl-value" })
            }
            "code" => {
                let code = literal(n);
                if in_text && !code.contains('\n') { return format!("<code>{}</code>", esc(&code)); }
                let captions = self.captions(&head, depth);
                let captions = if captions.is_empty() { captions } else { format!("<p class=\"dl-caption\">{captions}</p>") };
                format!("<div{}>{captions}{}{}</div>\n", all(""), crate::render::highlight_code(&code, &head.label.unwrap_or_default().to_lowercase()), self.notes(&head))
            }
            "formula" => {
                let tex = literal(n);
                let tex = tex.trim();
                let tex = [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")].iter().find_map(|(a, b)| tex.strip_prefix(a)?.strip_suffix(b)).unwrap_or(tex).trim();
                if tex.is_empty() { return String::new(); }
                let tex = crate::render::percent_encode(&esc(tex));
                if in_text { return format!("<span class=\"math-inline\" data-tex=\"{tex}\"></span>"); }
                let captions = self.captions(&head, depth);
                let captions = if captions.is_empty() { captions } else { format!("<p class=\"dl-caption\">{captions}</p>") };
                format!("<div{}><div class=\"math-block\" data-tex=\"{tex}\"></div>{captions}{}</div>\n", all(""), self.notes(&head))
            }
            "list" => self.list(n, &nodes, &head, depth),
            "table" | "index" => {
                let captions = self.captions(&head, depth);
                let captions = if captions.is_empty() { captions } else { format!("<caption>{captions}</caption>") };
                format!("<div{}><table>{captions}{}</table>{}</div>\n", all("dl-table"), self.rows(&nodes, depth), self.notes(&head))
            }
            "picture" | "frame" | "cover" | "audio" => self.picture(n, &nodes, &head, in_text, depth),
            "track" => self.track(n, &nodes, &head, depth),
            "tabular" => format!("<table>{}</table>", self.rows(&nodes, depth)),
            // Marks that only mean something in their list, table or track.
            "src" | "ldiv" | "nl" | "bdiv" | "default_resolution" | "hours" | "minutes" | "seconds" | "msecs" => String::new(),
            other if CELLS.contains(&other) => String::new(),
            other => {
                self.unknown.borrow_mut().insert(other.to_string());
                self.flow(&nodes, depth)
            }
        }
    }

    /// The properties of the document: any elements, shown by their names.
    fn document_head(&self, n: Node) -> String {
        let mut rows = String::new();
        for e in n.descendants().skip(1).filter(|e| e.is_element() && !e.children().any(|c| c.is_element())).take(200) {
            let text = e.text().unwrap_or_default().trim();
            let values = e.attributes().map(|a| format!("{} {}", a.name(), a.value())).chain(Some(text.to_string()).filter(|t| !t.is_empty())).collect::<Vec<_>>().join(", ");
            if !values.is_empty() { rows += &format!("<tr><th>{}</th><td>{}</td></tr>", esc(&e.tag_name().name().replace('_', " ")), esc(&values)); }
        }
        if rows.is_empty() { return String::new(); }
        format!("<details class=\"dl-head\"><summary>About this document</summary><table>{rows}</table></details>\n")
    }

    fn list(&self, n: Node, nodes: &[Node<'_, '_>], head: &Head, depth: usize) -> String {
        let tag = if n.attribute("class") == Some("ordered") { "ol" } else { "ul" };
        let mut items: Vec<(Node, Vec<Node>)> = Vec::new();
        for c in nodes {
            if name(*c) == "ldiv" { items.push((*c, Vec::new())); } else if let Some(item) = items.last_mut() { item.1.push(*c); }
        }
        let mut html = String::new();
        for (start, content) in items {
            let mark = start.children().find(|c| name(*c) == "marker").map(|m| self.inside(&children(m), depth)).filter(|m| !m.is_empty());
            let (class, mark) = match mark { Some(m) => (" class=\"dl-marked\"", format!("<span class=\"dl-mark\">{m}</span> ")), None => ("", String::new()) };
            html += &format!("<li data-line=\"{}\"{class}>{mark}{}</li>\n", line_of(&self.lines, start), self.inside(&content, depth));
        }
        let captions = self.captions(head, depth);
        let captions = if captions.is_empty() { captions } else { format!("<p class=\"dl-caption\">{captions}</p>") };
        format!("{captions}<{tag}{}>\n{html}</{tag}>\n{}", self.attributes(n, head, ""), self.notes(head))
    }

    /// Cells follow each other, each after its mark: `<fcel/>` one with text,
    /// `<ched/>` a heading, `<lcel/>` more of the one on the left, `<nl/>` a new row.
    fn rows(&self, nodes: &[Node<'_, '_>], depth: usize) -> String {
        let rows = grid(nodes);
        let kind = |r: usize, c: usize| rows.get(r).and_then(|row| row.get(c)).map_or("", |cell| name(cell.0));
        let mut covered = HashSet::new();
        let mut out = String::new();
        for (r, row) in rows.iter().enumerate() {
            out += "<tr>";
            for (c, (mark, content)) in row.iter().enumerate() {
                if covered.contains(&(r, c)) { continue; }
                let own = !["lcel", "ucel", "xcel"].contains(&name(*mark));
                let (mut wide, mut high) = (1, 1);
                if own {
                    while kind(r, c + wide) == "lcel" { wide += 1; }
                    while kind(r + high, c) == "ucel" && (1..wide).all(|i| kind(r + high, c + i) == "xcel") { high += 1; }
                    for y in 0..high { for x in 0..wide { covered.insert((r + y, c + x)); } }
                }
                let (tag, extra) = match name(*mark) {
                    "ched" | "corn" => ("th", " scope=\"col\""),
                    "rhed" => ("th", " scope=\"row\""),
                    "srow" => ("th", " class=\"dl-section\""),
                    _ => ("td", ""),
                };
                out += &format!("<{tag}{extra} data-line=\"{}\"", line_of(&self.lines, *mark));
                if wide > 1 { out += &format!(" colspan=\"{wide}\""); }
                if high > 1 { out += &format!(" rowspan=\"{high}\""); }
                out += &format!(">{}</{tag}>", self.inside(content, depth));
            }
            out += "</tr>\n";
        }
        out
    }

    fn picture(&self, n: Node, nodes: &[Node<'_, '_>], head: &Head, in_text: bool, depth: usize) -> String {
        let uri = nodes.iter().find(|c| name(**c) == "src").and_then(|s| s.attribute("uri"));
        let sound = name(n) == "audio";
        let what = if sound { "Sound" } else if n.attribute("class") == Some("chart") { "Chart" } else { "Picture" };
        let about = head.notes.iter().find(|x| !x.1.is_empty()).map(|x| x.1.as_str()).or(head.label).unwrap_or_default();
        let body = self.flow(nodes, depth);
        let shown = match uri {
            Some(uri) => match (self.media)(uri) {
                Some(data) if sound => format!("<audio controls src=\"{}\"></audio>", esc(&data)),
                Some(data) => format!("<img src=\"{}\" alt=\"{}\">", esc(&data), esc(about)),
                None if is_web(uri) => format!("<span class=\"dl-missing\">{what} on the web: <a href=\"{0}\">{0}</a></span>", esc(uri)),
                None => format!("<span class=\"dl-missing\">{what} not found: {}</span>", esc(&uri.chars().take(200).collect::<String>())),
            },
            // The text in it says what there is to see.
            None if !body.trim().is_empty() => String::new(),
            None => format!("<span class=\"dl-missing\">{what}{}</span>", head.label.map(|l| format!(": {}", esc(&l.replace('_', " ")))).unwrap_or_default()),
        };
        let shown = head.linked(shown);
        if in_text && body.trim().is_empty() && head.captions.is_empty() { return shown; }
        let captions = self.captions(head, depth);
        let captions = if captions.is_empty() { captions } else { format!("<figcaption>{captions}</figcaption>") };
        format!("<figure{}>{shown}{}{captions}{}</figure>\n", self.attributes(n, head, "dl-figure"), body.trim(), self.notes(head))
    }

    /// What is said in a video or a recording, with its times.
    fn track(&self, n: Node, nodes: &[Node<'_, '_>], head: &Head, depth: usize) -> String {
        let mut cues: Vec<(Node, Vec<Node>)> = Vec::new();
        let mut html = String::new();
        for c in nodes {
            if name(*c) == "bdiv" { cues.push((*c, Vec::new())); }
            else if let Some(cue) = cues.last_mut() { cue.1.push(*c); }
            else if name(*c) == "cover" { html += &self.element(*c, false, depth + 1); }
        }
        for (start, content) in cues {
            let times = times(&content).iter().map(|t| clock(*t)).collect::<Vec<_>>().join(" – ");
            let (mut above, mut turns, mut turn) = (String::new(), String::new(), Vec::new());
            let mut voice = String::new();
            let end = |voice: &mut String, turn: &mut Vec<Node>, turns: &mut String| {
                let said = self.inside(turn, depth);
                if !voice.is_empty() || !said.is_empty() { *turns += &format!("<div class=\"dl-turn\">{voice}{said}</div>"); }
                voice.clear();
                turn.clear();
            };
            for c in content {
                match name(c) {
                    "chapter" | "frame" | "audio" => above += &self.element(c, false, depth + 1),
                    "voice" => { end(&mut voice, &mut turn, &mut turns); voice = format!("<b class=\"dl-voice\">{}</b> ", self.inside(&children(c), depth)); }
                    t if TIMES.contains(&t) => {}
                    _ => turn.push(c),
                }
            }
            end(&mut voice, &mut turn, &mut turns);
            html += &format!("{above}<div class=\"dl-cue\" data-line=\"{}\"><span class=\"dl-time\">{times}</span><div>{turns}</div></div>\n", line_of(&self.lines, start));
        }
        let captions = self.captions(head, depth);
        let captions = if captions.is_empty() { captions } else { format!("<p class=\"dl-caption\">{captions}</p>") };
        format!("<section{}>{captions}{html}{}</section>\n", self.attributes(n, head, "dl-track"), self.notes(head))
    }
}

fn level(n: Node) -> usize { n.attribute("level").and_then(|l| l.trim().parse().ok()).unwrap_or(1).clamp(1, 6) }

type Cell<'a> = (Node<'a, 'a>, Vec<Node<'a, 'a>>);
/// The rows of a table: each cell's mark and what follows it.
fn grid<'a>(nodes: &[Node<'a, 'a>]) -> Vec<Vec<Cell<'a>>> {
    let mut rows: Vec<Vec<Cell>> = vec![Vec::new()];
    for n in nodes {
        let row = rows.last_mut().unwrap();
        if CELLS.contains(&name(*n)) { row.push((*n, Vec::new())); }
        else if name(*n) == "nl" { rows.push(Vec::new()); }
        else if let Some(cell) = row.last_mut() { cell.1.push(*n); }
    }
    if rows.last().is_some_and(|r| r.is_empty()) { rows.pop(); }
    rows
}

/// The start of a cue and perhaps its end, in milliseconds.
fn times(nodes: &[Node]) -> Vec<u64> {
    let mut runs: Vec<(usize, u64)> = Vec::new(); // the last unit, and the sum
    for n in nodes {
        let Some(unit) = TIMES.iter().position(|t| *t == n.tag_name().name()) else { continue };
        let value = n.attribute("value").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0).saturating_mul([3_600_000, 60_000, 1000, 1][unit]);
        match runs.last_mut() {
            Some((last, sum)) if *last < unit => { *last = unit; *sum = sum.saturating_add(value); }
            _ => runs.push((unit, value)),
        }
    }
    runs.into_iter().map(|r| r.1).collect()
}
fn clock(ms: u64) -> String {
    let (h, m, s, rest) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    let mut out = if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") };
    if rest > 0 { out += &format!(".{rest:03}"); }
    out
}

// ---- Mistakes ----

#[derive(Serialize, Debug, PartialEq)]
pub struct Problem { pub line: usize, pub text: String }

/// Where a document does not follow the rules of DocLang 0.12.
pub fn problems(source: &str) -> Vec<Problem> {
    let source = source.trim_start_matches('\u{feff}');
    let doc = match parse(source) {
        Ok(doc) => doc,
        Err(e) => {
            let (line, text) = e.strip_prefix("Line ").and_then(|e| e.split_once(": ")).unwrap_or(("1", &e));
            return vec![Problem { line: line.parse().unwrap_or(1), text: text.to_string() }];
        }
    };
    let lines = line_starts(source);
    let mut found = Vec::new();
    let mut say = |n: Node, text: String| found.push(Problem { line: line_of(&lines, n), text });
    let root = doc.root_element();
    if root.tag_name().namespace() != Some(NAMESPACE) { say(root, format!("<doclang> should have xmlns=\"{NAMESPACE}\"")); }
    let threads: HashSet<&str> = doc.descendants().filter(|n| name(*n) == "thread").filter_map(|n| n.attribute("thread_id")).collect();
    for n in doc.descendants().filter(|n| n.is_element()) {
        // These can hold anything.
        if n.ancestors().skip(1).any(|a| ["head", "meta", "custom"].contains(&name(a))) { continue; }
        let tag = name(n);
        if ![&TOP[..], &OTHERS, &HEAD, &CELLS, &FORMATS].iter().any(|l| l.contains(&tag)) { say(n, format!("<{tag}> is not an element of DocLang")); continue; }
        attributes(n, &mut say);
        let parent = n.parent().map(name).unwrap_or_default();
        let under = |what: &str| n.ancestors().skip(1).any(|a| name(a) == what);
        let place = match tag {
            "ldiv" if parent != "list" => Some("<list>"),
            "bdiv" | "cover" | "voice" | "chapter" | "frame" | "audio" | "hours" | "minutes" | "seconds" | "msecs" if parent != "track" => Some("<track>"),
            "nl" if !["table", "index", "tabular"].contains(&parent) => Some("<table>"),
            t if CELLS.contains(&t) && !["table", "index", "tabular"].contains(&parent) => Some("<table>"),
            "tabular" if parent != "picture" => Some("<picture class=\"chart\">"),
            "src" if !["picture", "frame", "cover", "audio"].contains(&parent) => Some("<picture>"),
            "page_break" | "head" if parent != "doclang" => Some("<doclang>"),
            _ => None,
        };
        if let Some(place) = place { say(n, format!("<{tag}/> belongs directly in {place}")); }
        if ["field_item", "field_heading"].contains(&tag) && !under("field_region") { say(n, format!("<{tag}> must be inside a <field_region>")); }
        if ["key", "value"].contains(&tag) && !under("field_item") { say(n, format!("<{tag}> must be inside a <field_item>")); }
        if tag == "doclang" { for c in n.children().filter(|c| c.is_element() && (HEAD.contains(&name(*c)) || FORMATS.contains(&name(*c)) || ["content", "marker", "hint", "checkbox", "redaction"].contains(&name(*c)))) { say(c, format!("<{}> cannot stand alone: put it in a <text>", name(c))); } }
        if ["doclang", "group", "surface"].contains(&tag) { if let Some(t) = n.children().find(has_text) { say(t, format!("Text directly in <{tag}>: put it in a <text>")); } }
        if tag == "xref" && n.attribute("thread_id").is_some_and(|t| !threads.contains(t)) { say(n, format!("Nothing has <thread thread_id=\"{}\"/>", n.attribute("thread_id").unwrap_or_default())); }
        if tag == "picture" && n.attribute("class") != Some("chart") && n.children().any(|c| name(c) == "tabular") { say(n, "A <picture> with <tabular> needs class=\"chart\"".into()); }
        heads(n, &mut say);
        if ["table", "index"].contains(&tag) {
            let nodes = children(n);
            let rows = grid(&nodes);
            let wide = rows.first().map_or(0, Vec::len);
            if let Some((i, row)) = rows.iter().enumerate().find(|(_, r)| r.len() != wide) {
                say(row.first().map_or(n, |c| c.0), format!("Row {} has {} cells, but the first one has {wide}", i + 1, row.len()));
            }
        }
        if tag == "track" {
            let nodes = children(n);
            for cue in nodes.split(|c| name(*c) == "bdiv").skip(1) {
                if let [start, end, ..] = times(cue)[..] { if end < start { say(cue.iter().copied().find(|c| c.is_element()).unwrap_or(n), format!("This ends at {}, before its start at {}", clock(end), clock(start))); } }
            }
        }
    }
    found.sort_by_key(|p| p.line);
    found.dedup();
    found.truncate(200);
    found
}

fn attributes(n: Node, say: &mut impl FnMut(Node, String)) {
    let tag = n.tag_name().name();
    let needed = match tag {
        "location" | "hours" | "minutes" | "seconds" | "msecs" => "value",
        "thread" | "xref" => "thread_id",
        "href" | "src" => "uri",
        _ => "",
    };
    if !needed.is_empty() {
        match n.attribute(needed) {
            None => say(n, format!("<{tag}/> needs {needed}=\"…\"")),
            Some(v) if needed != "uri" && v.trim().parse::<i64>().map_or(true, |v| (v < 1 && needed == "thread_id") || (v < 0 && tag != "location")
                || (v > 59 && ["minutes", "seconds"].contains(&tag)) || (v > 999 && tag == "msecs")) => say(n, format!("<{tag}/>: “{v}” is not a number that can be used here")),
            _ => {}
        }
    }
    if ["heading", "field_heading"].contains(&tag) && n.attribute("level").is_some_and(|l| l.trim().parse::<u32>().map_or(true, |l| l == 0)) { say(n, "The level of a heading must be 1 or more".into()); }
    let classes: &[&str] = match tag {
        "list" => &["ordered", "unordered"],
        "checkbox" => &["selected", "unselected"],
        "value" => &["fillable", "read_only"],
        "picture" => &["chart", "undefined"],
        _ => return,
    };
    if let Some(class) = n.attribute("class").filter(|c| !classes.contains(c)) { say(n, format!("<{tag}> cannot have class=\"{class}\": it is {}", classes.join(" or "))); }
}

/// Whether what describes an element, an item or a cell comes first, in order.
fn heads(n: Node, say: &mut impl FnMut(Node, String)) {
    let tag = n.tag_name().name();
    let divider: &[&str] = match tag { "list" => &["ldiv"], "table" | "index" | "tabular" => &CELLS, "track" => &["bdiv", "voice"], _ => &[] };
    // xref and href share one place.
    let order = |name: &str| HEAD.iter().position(|h| *h == name).map(|i| if i > 2 { i - 1 } else { i });
    let (mut last, mut body, mut places, mut started) = (None, false, Vec::new(), divider.is_empty());
    for c in n.children().filter(|c| c.is_element() || has_text(c)).map(Some).chain([None]) {
        let name = c.filter(|c| c.is_element()).map_or("", |c| c.tag_name().name());
        if name != "location" && !places.is_empty() { check_places(&std::mem::take(&mut places), say); }
        let Some(c) = c else { break };
        if divider.contains(&name) { (last, body, started) = (None, false, true); continue; }
        match order(name) {
            Some(_) if body => { say(c, format!("<{name}> must come before the content of <{tag}>")); }
            Some(at) => {
                if last.is_some_and(|l| at < l) { say(c, format!("<{name}> comes too late: the order is label, thread, xref or href, layer, location, caption, description, summary, custom")); }
                else if last == Some(at) && !["location", "caption"].contains(&name) { say(c, if ["xref", "href"].contains(&name) { "Only one <xref> or <href> can be used here".into() } else { format!("<{name}> can be used only once here") }); }
                last = Some(at);
                if name == "location" { places.push(c); }
            }
            None => {
                if !started && name != "cover" && !body { say(c, format!("<{tag}> must start with <{}/>", if tag == "list" { "ldiv" } else if tag == "track" { "bdiv" } else { "fcel" })); }
                if c.is_text() || !TIMES.contains(&name) { body = true; }
            }
        }
    }
}

fn check_places(places: &[Node], say: &mut impl FnMut(Node, String)) {
    if ![4, 8].contains(&places.len()) { say(places[0], format!("A place on the page has 4 or 8 <location/>, not {}", places.len())); return; }
    let number = |i: usize| Some((places[i].attribute("value")?.trim().parse::<f64>().ok()?, places[i].attribute("resolution").and_then(|r| r.parse::<f64>().ok())));
    if places.len() == 4 {
        for (a, b, what) in [(0, 2, "right side is left of its left side"), (1, 3, "lower side is above its upper side")] {
            let (Some((x, rx)), Some((y, ry))) = (number(a), number(b)) else { continue };
            let wrong = match (rx, ry) { (None, None) => x > y, (Some(rx), Some(ry)) => x * ry > y * rx, _ => false };
            if wrong { say(places[b], format!("The {what}")); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str) -> String { show(&format!("<doclang xmlns=\"{NAMESPACE}\">{body}</doclang>")) }
    fn show(source: &str) -> String { to_html(source, Path::new("a.dclg"), &|name| (name == "a b.png").then(|| "data:image/png;base64,AA".into())).unwrap().html }
    fn has(html: &str, parts: &[&str]) { for p in parts { assert!(html.contains(p), "no {p} in\n{html}"); } }
    fn wrong(body: &str) -> Vec<(usize, String)> { problems(&format!("<doclang xmlns=\"{NAMESPACE}\">\n{body}\n</doclang>")).into_iter().map(|p| (p.line, p.text)).collect() }

    #[test]
    fn texts_and_headings() {
        let h = page("\n<heading level=\"2\"><location value=\"1\"/>Title &amp; more</heading>\n<text><thread thread_id=\"3\"/>a <bold>b <italic>c</italic></bold> &lt;script&gt;</text><page_break/>\n<text><xref thread_id=\"3\"/>see</text>");
        has(&h, &["<h2 data-line=\"2\">Title &amp; more</h2>", "<p data-line=\"3\" id=\"dl-thread-3\">a <strong>b <em>c</em></strong> &lt;script&gt;</p>", "Page 2", "<a href=\"#dl-thread-3\">see</a>"]);
        let h = page("<text>x<content>  two  </content><checkbox class=\"selected\"/><redaction/><formula>x^2</formula></text><formula>$$a+b$$</formula><text><href uri=\"javascript:alert(1)\"/>no</text>");
        has(&h, &["dl-keep\">  two  </span>", "☑", "dl-redaction", "math-inline", "math-block", "data-tex=\"a+b\""]);
        assert!(!h.contains("javascript"));
        // A paragraph would end where the list starts.
        has(&page("<text>x<list><ldiv/>y</list></text>"), &["<div data-line=\"1\" class=\"dl-text\">x<ul"]);
    }

    #[test]
    fn lists_and_code() {
        let h = page("<list class=\"ordered\"><location value=\"1\"/><ldiv><marker>a)</marker></ldiv>one<ldiv/><text>two</text></list>");
        has(&h, &["<ol", "<span class=\"dl-mark\">a)</span> one</li>", "<p data-line=\"1\">two</p></li>"]);
        let h = page("<code><label value=\"Python\"/>\n    if x:\n        y\n  </code><code><content>  kept\n</content></code>");
        has(&h, &["class=\"code\""]);
        let text = |s: &str| { let d = Document::parse(s).unwrap(); literal(d.root_element()) };
        assert_eq!(text("<code><label value=\"x\"/>\n    if x:\n        y\n  </code>"), "if x:\n    y");
        assert_eq!(text("<code>a\n  b</code>"), "a\nb");
        assert_eq!(text("<code>\n <content>  kept\n   é</content>\n</code>"), "  kept\n   é");
    }

    #[test]
    fn tables_with_joined_cells() {
        let h = page("<table><caption>T</caption><ched/>A<lcel/><ched/>B<nl/><ucel/><xcel/><fcel/>1<nl/><rhed/>r<ecel/><fcel/><text>2</text><nl/></table>");
        has(&h, &["<caption>T</caption>", "colspan=\"2\" rowspan=\"2\">A</th>", "scope=\"row\"", ">1</td></tr>"]);
        assert_eq!(h.matches("<t").count() - h.matches("<table").count() - h.matches("<tr").count(), 6);
        // Not a table that is right, but nothing is lost.
        has(&page("<table><lcel/>x<nl/><fcel/>y<fcel/>z</table>"), &[">x</td>", ">y</td>", ">z</td>"]);
    }

    #[test]
    fn pictures_forms_and_tracks() {
        let h = page("<picture><caption>C</caption><description>D</description><src uri=\"a%20b.png\"/></picture><picture><src uri=\"none.png\"/></picture><picture><src uri=\"https://x.org/a.png\"/></picture>");
        has(&h, &["<img src=\"data:image/png;base64,AA\" alt=\"D\">", "<figcaption>C</figcaption>", "not found: none.png", "on the web"]);
        has(&page("<field_region><field_item><key>Name</key><value class=\"fillable\"/></field_item></field_region>"), &["dl-form", "dl-key\">Name</div>", "dl-value dl-fill\"></div>"]);
        let h = page("<track><bdiv/><minutes value=\"1\"/><seconds value=\"2\"/><msecs value=\"30\"/><hours value=\"1\"/><seconds value=\"4\"/><voice>Ana</voice>Hi<voice>Bo</voice>Yes</track>");
        has(&h, &["1:02.030 – 1:00:04", "dl-voice\">Ana</b> Hi</div>", "Bo</b> Yes"]);
        has(&page("<head><title>T</title></head><wrong>kept</wrong>"), &["<th>title</th><td>T</td>", "kept", "<code>wrong</code>"]);
    }

    #[test]
    fn says_where_the_xml_is_wrong() {
        let fail = |s: &str| to_html(s, Path::new("a.dclg"), &|_| None).err().unwrap();
        assert!(fail("<doclang>\n<text>\n</doclang>").starts_with("Line 3: "));
        assert_eq!(fail("<doclang>\n<text>"), "Line 2: <text> is not closed");
        assert!(fail("<html/>").contains("starts with <doclang>"));
        assert!(fail("").starts_with("Line 1: "));
        assert!(fail(&("<doclang>".to_string() + &"<group>".repeat(100_000))).contains("too deeply"));
        let deep = format!("<doclang>{}x{}</doclang>", "<group>".repeat(400), "</group>".repeat(400));
        std::thread::Builder::new().stack_size(2 << 20).spawn(move || has(&show(&deep), &["x"])).unwrap().join().unwrap();
    }

    #[test]
    fn finds_mistakes() {
        assert_eq!(wrong("<text>ok</text>"), []);
        for (body, text) in [
            ("<txt/>", "<txt> is not"), ("words", "put it in a <text>"), ("<bold>x</bold>", "cannot stand alone"), ("<list><text>a</text></list>", "must start with <ldiv/>"),
            ("<table><fcel/>a<fcel/>b<nl/><fcel/>c<nl/></table>", "Row 2 has 1 cells"), ("<text><location value=\"1\"/>x</text>", "4 or 8"),
            ("<text><location value=\"9\"/><location value=\"1\"/><location value=\"2\"/><location value=\"3\"/>x</text>", "right side"),
            ("<text>x<label value=\"a\"/></text>", "must come before"), ("<text><layer value=\"body\"/><label value=\"a\"/>x</text>", "too late"),
            ("<text><xref thread_id=\"1\"/>x</text>", "Nothing has"), ("<key>x</key>", "inside a <field_item>"), ("<text><thread/>x</text>", "needs thread_id"),
            ("<list class=\"x\"/>", "ordered or unordered"), ("<heading level=\"0\">x</heading>", "1 or more"),
            ("<track><bdiv/><seconds value=\"5\"/><seconds value=\"2\"/>x</track>", "before its start"), ("<text>", "Line"),
        ] {
            let found = wrong(body);
            assert!(!found.is_empty() && (text == "Line" || (found[0].0 == 2 || body == "words") && found[0].1.contains(text)), "{body}: {found:?}");
        }
        assert_eq!(wrong("<list><ldiv/><text>a</text><ldiv/><label value=\"b\"/>b</list><track><cover/><bdiv/><seconds value=\"1\"/><voice>A</voice>x</track>"), []);
        assert_eq!(problems("<doclang/>")[0].text, format!("<doclang> should have xmlns=\"{NAMESPACE}\""));
    }

    #[test]
    fn packages_keep_their_other_parts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.dclx");
        assert!(saves_as_package(&file) && !is_package(&file));
        let source = format!("<doclang xmlns=\"{NAMESPACE}\"><picture><src uri=\"media/p.png\"/></picture></doclang>");
        std::fs::write(&file, package_with(&file, &source).unwrap()).unwrap();
        assert!(is_package(&file));
        assert_eq!(read_package(&file).unwrap(), source.as_bytes());
        // One with a picture, and its document elsewhere.
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [("_rels/.rels", RELATIONSHIPS.replace("\"document.xml\"", "\"/doc/main.xml\"").as_bytes()), ("doc/main.xml", source.as_bytes()), ("doc/media/p.png", b"PNG")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        assert!(to_html(&source, &file, &|_| None).unwrap().html.contains("data:image/png;base64,UE5H"));
        std::fs::write(&file, package_with(&file, "<doclang/>").unwrap()).unwrap();
        assert_eq!(read_package(&file).unwrap(), b"<doclang/>");
        let mut zip = open_package(&file).unwrap();
        assert_eq!((zip.len(), part(&mut zip, "doc/media/p.png").unwrap()), (3, b"PNG".to_vec()));
        std::fs::write(&file, b"PK\x03\x04").unwrap();
        assert_eq!(read_package(&file).unwrap_err(), DAMAGED);
        assert!(package_with(&file, "x").is_err());
    }

    #[test]
    fn known_by_the_first_element() {
        for (text, yes) in [("<doclang>", true), ("\u{feff}<?xml version=\"1.0\"?>\n<!-- a > b -->\n<d:doclang xmlns:d=\"x\">", true), ("<doclanguage>", false), ("<a><doclang/></a>", false)] {
            assert_eq!(is_doclang(text), yes, "{text}");
        }
    }
}
