//! RTF → HTML for the reading view and the rich text editor. The editor
//! writes RTF back in `ui/js/documents.js` (`htmlToRtf`); what HTML cannot
//! show (headers, footnotes, metafiles, objects) is carried along unchanged.

use crate::syntax::escape_html;
use base64::Engine;
use encoding_rs::Encoding;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize, Default)]
pub struct RtfHead {
    /// Font number → name.
    pub fonts: BTreeMap<i32, String>,
    pub default_font: i32,
    /// Encoding of `\'hh` escapes in the carried-along parts.
    pub codepage: i32,
    /// Raw `{\fonttbl...}` group: the carried-along parts refer to it.
    pub font_table: String,
    /// CSS colors by index; "" is the automatic color.
    pub colors: Vec<String>,
    /// Page setup, headers, footers and document properties, as RTF.
    pub extra: String,
}

#[derive(Serialize)]
pub struct RtfDoc {
    pub html: String,
    pub text: String,
    pub head: RtfHead,
}

#[derive(Clone, Default, PartialEq)]
struct Char {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    hidden: bool,
    caps: bool,
    script: i8,
    font: i32,
    half_points: i32,
    color: usize,
    back: usize,
    link: Option<String>,
}

#[derive(Clone, Default)]
struct Para {
    align: &'static str,
    left: i32,
    right: i32,
    first: i32,
    before: i32,
    after: i32,
    line: i32,
    in_table: bool,
    level: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Dest {
    Body,
    Skip,
    ColorTable,
    ListText,
    FieldInst,
}

#[derive(Clone)]
struct State {
    ch: Char,
    para: Para,
    dest: Dest,
    uc: usize,
}

enum Block {
    Html(String),
    Item { level: usize, ordered: bool, html: String },
}

struct Row {
    cells: Vec<String>,
    edges: Vec<i32>,
}

struct Parser<'a> {
    src: &'a [u8],
    state: State,
    stack: Vec<State>,
    head: RtfHead,
    charsets: BTreeMap<i32, i32>,
    codepage: &'static Encoding,
    /// Bytes of `\'hh` escapes, decoded together (multi-byte encodings).
    bytes: Vec<u8>,
    high_surrogate: Option<u32>,
    skip_chars: usize,
    line: String,
    open_run: Option<(String, String)>,
    list_marker: Option<String>,
    field: String,
    rgb: [Option<u8>; 3],
    blocks: Vec<Block>,
    cell: Vec<Block>,
    row: Row,
    rows: Vec<Row>,
    borders: bool,
    text: String,
}

pub fn parse(src: &[u8]) -> Result<RtfDoc, String> {
    if !src.trim_ascii_start().starts_with(b"{\\rtf") {
        return Err("This is not an RTF document".to_string());
    }
    let state = State {
        ch: Char { half_points: 24, ..Char::default() },
        para: Para::default(),
        dest: Dest::Body,
        uc: 1,
    };
    let mut p = Parser {
        src,
        state,
        stack: Vec::new(),
        head: RtfHead { codepage: 1252, ..RtfHead::default() },
        charsets: BTreeMap::new(),
        codepage: encoding_rs::WINDOWS_1252,
        bytes: Vec::new(),
        high_surrogate: None,
        skip_chars: 0,
        line: String::new(),
        open_run: None,
        list_marker: None,
        field: String::new(),
        rgb: [None; 3],
        blocks: Vec::new(),
        cell: Vec::new(),
        row: Row { cells: Vec::new(), edges: Vec::new() },
        rows: Vec::new(),
        borders: false,
        text: String::new(),
    };
    p.run();
    Ok(RtfDoc { html: render(&p.blocks), text: p.text, head: p.head })
}

/// Control word at `i` (after the backslash): name, parameter, next index.
fn control_word(src: &[u8], mut i: usize) -> (&str, Option<i32>, usize) {
    let start = i;
    while i < src.len() && src[i].is_ascii_alphabetic() {
        i += 1;
    }
    let name = std::str::from_utf8(&src[start..i]).unwrap_or_default();
    let digits = i;
    if i + 1 < src.len() && src[i] == b'-' && src[i + 1].is_ascii_digit() {
        i += 1;
    }
    while i < src.len() && src[i].is_ascii_digit() {
        i += 1;
    }
    let value = std::str::from_utf8(&src[digits..i]).ok().and_then(|s| s.parse().ok());
    if src.get(i) == Some(&b' ') {
        i += 1;
    }
    (name, value, i)
}

/// Index just after the group that starts at `start` (a `{`).
fn group_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut i) = (0usize, start);
    while i < src.len() {
        match src[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            b'\\' if src.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                let (name, value, next) = control_word(src, i + 1);
                i = next + if name == "bin" { value.unwrap_or(0).max(0) as usize } else { 0 };
                continue;
            }
            b'\\' => i += 1,
            _ => {}
        }
        i += 1;
    }
    src.len()
}

/// First control word of the group at `start`, ignoring `\*`.
fn group_name(src: &[u8], start: usize) -> &str {
    let mut i = start + 1;
    while i < src.len() && matches!(src[i], b'\r' | b'\n') {
        i += 1;
    }
    if src[i.min(src.len())..].starts_with(b"\\*") {
        i += 2;
        while i < src.len() && matches!(src[i], b'\r' | b'\n' | b' ') {
            i += 1;
        }
    }
    if src.get(i) == Some(&b'\\') { control_word(src, i + 1).0 } else { "" }
}

/// A group as ASCII text; None if it holds binary data.
fn raw_group(group: &[u8]) -> Option<String> {
    if group.windows(4).any(|w| w == b"\\bin") {
        return None;
    }
    let mut out = String::with_capacity(group.len());
    for &b in group {
        if b.is_ascii() { out.push(b as char) } else { out.push_str(&format!("\\'{b:02x}")) }
    }
    Some(out)
}

fn charset_encoding(charset: i32) -> Option<&'static Encoding> {
    Some(match charset {
        128 => encoding_rs::SHIFT_JIS,
        129 => encoding_rs::EUC_KR,
        134 => encoding_rs::GBK,
        136 => encoding_rs::BIG5,
        161 => encoding_rs::WINDOWS_1253,
        162 => encoding_rs::WINDOWS_1254,
        163 => encoding_rs::WINDOWS_1258,
        177 => encoding_rs::WINDOWS_1255,
        178 => encoding_rs::WINDOWS_1256,
        186 => encoding_rs::WINDOWS_1257,
        204 => encoding_rs::WINDOWS_1251,
        222 => encoding_rs::WINDOWS_874,
        238 => encoding_rs::WINDOWS_1250,
        _ => return None,
    })
}

fn codepage_encoding(cp: i32) -> &'static Encoding {
    match cp {
        437 | 850 | 1252 => encoding_rs::WINDOWS_1252,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        874 => encoding_rs::WINDOWS_874,
        10000 => encoding_rs::MACINTOSH,
        65001 => encoding_rs::UTF_8,
        _ => Encoding::for_label(format!("windows-{cp}").as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252),
    }
}

/// Points, without trailing zeros.
fn pt(twips: i32) -> String {
    format!("{}pt", (twips as f64 / 20.0 * 100.0).round() / 100.0)
}

fn safe_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "file:", "#"].iter().any(|p| lower.starts_with(p))
}

impl Parser<'_> {
    fn run(&mut self) {
        let src = self.src;
        let mut i = 0;
        while i < src.len() {
            match src[i] {
                b'{' => {
                    self.flush_bytes();
                    if let Some(next) = self.special_group(i) {
                        i = next;
                        continue;
                    }
                    self.stack.push(self.state.clone());
                    i += 1;
                }
                b'}' => {
                    self.flush_bytes();
                    let ended = self.state.dest;
                    let Some(previous) = self.stack.pop() else { break };
                    self.state = previous;
                    if ended == Dest::FieldInst && self.state.dest != Dest::FieldInst {
                        // The result group that follows is the link's text.
                        let inst = std::mem::take(&mut self.field);
                        self.state.ch.link = link_target(&inst);
                    }
                    self.skip_chars = 0;
                    i += 1;
                    if self.stack.is_empty() {
                        break;
                    }
                }
                b'\\' => i = self.control(i + 1),
                b'\r' | b'\n' => i += 1,
                b => {
                    i += 1;
                    if self.skip_chars > 0 {
                        self.skip_chars -= 1;
                    } else if b.is_ascii() {
                        self.flush_bytes();
                        self.push(&(b as char).to_string());
                    } else {
                        self.bytes.push(b);
                    }
                }
            }
        }
        self.flush_bytes();
        if !self.line.is_empty() || self.open_run.is_some() || self.list_marker.is_some() {
            self.end_paragraph();
        }
        self.end_table();
    }

    /// Groups handled as a whole. Returns the index after the group.
    fn special_group(&mut self, start: usize) -> Option<usize> {
        if self.state.dest != Dest::Body {
            return None;
        }
        let name = group_name(self.src, start);
        let whole = matches!(name, "fonttbl" | "pict" | "info" | "object" | "shp" | "footnote" | "nonshppict" | "docvar")
            || name.starts_with("header")
            || name.starts_with("footer");
        if !whole {
            return None;
        }
        let end = group_end(self.src, start);
        let group = &self.src[start..end];
        match name {
            "fonttbl" => self.font_table(group),
            "nonshppict" => {} // duplicate of a picture that precedes it
            "pict" => self.picture(group),
            "object" | "shp" | "footnote" => {
                self.raw(group, if name == "footnote" { "[note]" } else { "[object]" })
            }
            _ => self.head.extra.push_str(&raw_group(group).unwrap_or_default()),
        }
        Some(end)
    }

    fn control(&mut self, i: usize) -> usize {
        let src = self.src;
        let Some(&c) = src.get(i) else { return i };
        if c == b'\'' {
            let hex = src.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            if self.skip_chars > 0 {
                self.skip_chars -= 1;
            } else if let Some(b) = hex {
                self.bytes.push(b);
            }
            return (i + 3).min(src.len());
        }
        self.flush_bytes();
        if !c.is_ascii_alphabetic() {
            if self.skip_chars > 0 {
                self.skip_chars -= 1;
                return i + 1;
            }
            match c {
                b'\\' | b'{' | b'}' => self.push(&(c as char).to_string()),
                b'~' => self.push("\u{a0}"),
                b'_' => self.push("\u{2011}"),
                b'-' => self.push("\u{ad}"),
                b'\r' | b'\n' => self.end_paragraph(),
                // `\*` marks a destination that readers may ignore.
                b'*' if !matches!(group_word(src, i + 1), "fldinst" | "shppict") => self.state.dest = Dest::Skip,
                _ => {}
            }
            return i + 1;
        }
        let (name, value, next) = control_word(src, i);
        if name == "bin" {
            return (next + value.unwrap_or(0).max(0) as usize).min(src.len());
        }
        if name == "u" {
            self.skip_chars = self.state.uc;
            self.unicode(value.unwrap_or(0));
            return next;
        }
        if self.skip_chars > 0 {
            self.skip_chars -= 1;
            return next;
        }
        self.word(name, value);
        next
    }

    fn word(&mut self, name: &str, value: Option<i32>) {
        let on = value != Some(0);
        let n = value.unwrap_or(0);
        match name {
            "colortbl" => {
                self.state.dest = Dest::ColorTable;
                self.head.colors.clear();
                return;
            }
            "stylesheet" | "listtable" | "listoverridetable" | "revtbl" | "pn" | "themedata" | "datastore"
            | "generator" | "bkmkstart" | "bkmkend" | "xe" | "tc" | "annotation" | "atnid" | "atnauthor" | "mmath" => {
                self.state.dest = Dest::Skip;
                return;
            }
            "listtext" | "pntext" if self.state.dest == Dest::Body => {
                self.state.dest = Dest::ListText;
                self.list_marker = Some(String::new());
                return;
            }
            "fldinst" => {
                self.state.dest = Dest::FieldInst;
                self.field.clear();
                return;
            }
            "uc" => self.state.uc = n.max(0) as usize,
            _ => {}
        }
        if self.state.dest == Dest::ColorTable {
            let slot = match name { "red" => 0, "green" => 1, "blue" => 2, _ => return };
            self.rgb[slot] = Some(n.clamp(0, 255) as u8);
            return;
        }
        if self.state.dest == Dest::Skip {
            return;
        }
        let (ch, para) = (&mut self.state.ch, &mut self.state.para);
        match name {
            "ansicpg" => {
                self.codepage = codepage_encoding(n);
                self.head.codepage = n;
            }
            "mac" => self.codepage = encoding_rs::MACINTOSH,
            "deff" => {
                self.head.default_font = n;
                ch.font = n;
            }
            "paperw" | "paperh" | "margl" | "margr" | "margt" | "margb" | "deftab" | "landscape" => {
                self.head.extra.push_str(&format!("\\{name}{}", value.map_or(String::new(), |v| v.to_string())));
            }
            "plain" => {
                let link = ch.link.take();
                *ch = Char { half_points: 24, font: self.head.default_font, link, ..Char::default() };
            }
            "b" => ch.bold = on,
            "i" => ch.italic = on,
            "ul" | "uldb" | "ulw" | "uld" | "uldash" | "ulwave" | "ulth" => ch.underline = on,
            "ulnone" => ch.underline = false,
            "strike" | "striked" => ch.strike = on,
            "v" => ch.hidden = on,
            "caps" => ch.caps = on,
            "super" => ch.script = on as i8,
            "sub" => ch.script = -(on as i8),
            "nosupersub" => ch.script = 0,
            "f" => ch.font = n,
            "fs" => ch.half_points = value.unwrap_or(24).clamp(2, 800),
            "cf" => ch.color = n.max(0) as usize,
            "highlight" | "cb" | "chcbpat" => ch.back = n.max(0) as usize,
            "pard" => *para = Para::default(),
            "ql" => para.align = "",
            "qc" => para.align = "center",
            "qr" => para.align = "right",
            "qj" => para.align = "justify",
            "li" | "lin" => para.left = n,
            "ri" | "rin" => para.right = n,
            "fi" => para.first = n,
            "sb" => para.before = n,
            "sa" => para.after = n,
            "sl" => para.line = n,
            "ilvl" => para.level = n.clamp(0, 8) as usize,
            "intbl" => para.in_table = true,
            "par" | "sect" => self.end_paragraph(),
            "line" | "softline" => self.push_html("<br>", "\n"),
            "page" => {
                if !self.line.is_empty() || self.open_run.is_some() {
                    self.end_paragraph();
                }
                self.add(Block::Html("<hr class=\"page-break\">".to_string()));
            }
            "tab" => self.push("\t"),
            "emdash" => self.push("—"),
            "endash" => self.push("–"),
            "bullet" => self.push("•"),
            "lquote" => self.push("‘"),
            "rquote" => self.push("’"),
            "ldblquote" => self.push("“"),
            "rdblquote" => self.push("”"),
            "emspace" => self.push("\u{2003}"),
            "enspace" => self.push("\u{2002}"),
            "trowd" => {
                self.row.edges.clear();
                self.state.para.in_table = true;
            }
            "cellx" => self.row.edges.push(n),
            "brdrs" | "brdrdb" | "brdrth" => self.borders = true,
            "cell" | "nestcell" => {
                self.state.para.in_table = true;
                if self.has_line() || self.cell.is_empty() {
                    self.end_paragraph();
                }
                let html = render(&std::mem::take(&mut self.cell));
                self.row.cells.push(html);
            }
            "row" => {
                let cells = std::mem::take(&mut self.row.cells);
                self.rows.push(Row { cells, edges: self.row.edges.clone() });
            }
            _ => {}
        }
    }

    fn unicode(&mut self, n: i32) {
        let unit = (if n < 0 { n + 65536 } else { n }) as u32;
        match (self.high_surrogate.take(), unit) {
            (_, 0xD800..=0xDBFF) => self.high_surrogate = Some(unit),
            (Some(high), 0xDC00..=0xDFFF) => {
                let c = char::from_u32(0x10000 + ((high - 0xD800) << 10) + (unit - 0xDC00));
                self.push(&c.unwrap_or('\u{fffd}').to_string());
            }
            // Symbol fonts use the private area for their 8-bit codes.
            (_, 0xF020..=0xF0FF) => self.symbol((unit - 0xF000) as u8),
            _ => self.push(&char::from_u32(unit).unwrap_or('\u{fffd}').to_string()),
        }
    }

    fn symbol(&mut self, b: u8) {
        self.push(&match b { 0xB7 | 0xA7 | 0xD8 => '•', _ => b as char }.to_string());
    }

    fn flush_bytes(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let charset = self.charsets.get(&self.state.ch.font).copied().unwrap_or(0);
        if charset == 2 {
            bytes.iter().for_each(|&b| self.symbol(b));
            return;
        }
        let (text, _) = charset_encoding(charset).unwrap_or(self.codepage).decode_without_bom_handling(&bytes);
        self.push(&text);
    }

    fn push(&mut self, text: &str) {
        match self.state.dest {
            Dest::Body => {}
            Dest::Skip => return,
            Dest::ListText => return self.list_marker.get_or_insert_default().push_str(text),
            Dest::FieldInst => return self.field.push_str(text),
            Dest::ColorTable => {
                if text == ";" {
                    let css = match self.rgb {
                        [None, None, None] => String::new(),
                        [r, g, b] => format!("#{:02x}{:02x}{:02x}", r.unwrap_or(0), g.unwrap_or(0), b.unwrap_or(0)),
                    };
                    self.head.colors.push(css);
                    self.rgb = [None; 3];
                }
                return;
            }
        }
        if self.state.ch.hidden {
            return;
        }
        let text = if self.state.ch.caps { text.to_uppercase() } else { text.to_string() };
        self.push_html(&escape_html(&text), &text);
    }

    /// Add inline HTML with the current character format; `text` is its plain
    /// text.
    fn push_html(&mut self, html: &str, text: &str) {
        if self.state.dest != Dest::Body {
            return;
        }
        let tags = self.run_tags();
        if self.open_run.as_ref() != Some(&tags) {
            self.close_run();
            self.line.push_str(&tags.0);
            self.open_run = Some(tags);
        }
        self.line.push_str(html);
        self.text.push_str(text);
    }

    fn close_run(&mut self) {
        if let Some((_, close)) = self.open_run.take() {
            self.line.push_str(&close);
        }
    }

    fn run_tags(&self) -> (String, String) {
        let ch = &self.state.ch;
        let (mut open, mut close) = (String::new(), String::new());
        let mut tag = |start: String, name: &str| {
            open.push_str(&start);
            close.insert_str(0, &format!("</{name}>"));
        };
        if let Some(url) = &ch.link {
            tag(format!("<a href=\"{}\">", escape_html(url)), "a");
        }
        let mut css = String::new();
        if ch.font != self.head.default_font {
            if let Some(font) = self.head.fonts.get(&ch.font) {
                css.push_str(&format!("font-family:'{font}';"));
            }
        }
        if ch.half_points != 24 {
            css.push_str(&format!("font-size:{};", pt(ch.half_points * 10)));
        }
        for (property, index) in [("color", ch.color), ("background-color", ch.back)] {
            if let Some(color) = self.head.colors.get(index).filter(|c| !c.is_empty()) {
                css.push_str(&format!("{property}:{color};"));
            }
        }
        if !css.is_empty() {
            tag(format!("<span style=\"{css}\">"), "span");
        }
        for (on, name) in [
            (ch.bold, "b"),
            (ch.italic, "i"),
            (ch.underline, "u"),
            (ch.strike, "s"),
            (ch.script > 0, "sup"),
            (ch.script < 0, "sub"),
        ] {
            if on {
                tag(format!("<{name}>"), name);
            }
        }
        (open, close)
    }

    fn has_line(&self) -> bool {
        !self.line.is_empty() || self.open_run.is_some()
    }

    fn end_paragraph(&mut self) {
        if self.state.dest != Dest::Body {
            return;
        }
        self.close_run();
        self.text.push('\n');
        let mut html = std::mem::take(&mut self.line);
        if html.is_empty() {
            html.push_str("<br>");
        }
        let marker = self.list_marker.take();
        let para = &self.state.para;
        let mut css = String::new();
        if !para.align.is_empty() {
            css.push_str(&format!("text-align:{};", para.align));
        }
        for (property, twips) in [("margin-top", para.before), ("margin-bottom", para.after), ("margin-right", para.right)] {
            if twips != 0 {
                css.push_str(&format!("{property}:{};", pt(twips)));
            }
        }
        if para.line > 0 && para.line != 240 {
            css.push_str(&format!("line-height:{};", (para.line as f64 / 240.0 * 100.0).round() / 100.0));
        }
        if marker.is_none() {
            for (property, twips) in [("margin-left", para.left), ("text-indent", para.first)] {
                if twips != 0 {
                    css.push_str(&format!("{property}:{};", pt(twips)));
                }
            }
        }
        let style = if css.is_empty() { String::new() } else { format!(" style=\"{css}\"") };
        let block = match marker {
            Some(marker) => Block::Item {
                level: para.level.max((para.left / 720 - 1).clamp(0, 8) as usize),
                ordered: marker.chars().any(char::is_alphanumeric),
                html: format!("<li{style}>{html}"),
            },
            None => Block::Html(format!("<p{style}>{html}</p>")),
        };
        self.add(block);
    }

    fn add(&mut self, block: Block) {
        if self.state.para.in_table {
            self.cell.push(block);
        } else {
            self.end_table();
            self.blocks.push(block);
        }
    }

    fn end_table(&mut self) {
        // Paragraphs of a cell that was never closed.
        let loose = std::mem::take(&mut self.cell);
        let rows = std::mem::take(&mut self.rows);
        if !rows.is_empty() {
            let mut html = format!("<table{}><tbody>", if self.borders { "" } else { " class=\"borderless\"" });
            for row in rows {
                html.push_str("<tr>");
                let mut left = 0;
                for (i, cell) in row.cells.iter().enumerate() {
                    let right = row.edges.get(i).copied().unwrap_or(left);
                    let width = if right > left { format!(" style=\"width:{}\"", pt(right - left)) } else { String::new() };
                    left = right;
                    html.push_str(&format!("<td{width}>{cell}</td>"));
                }
                html.push_str("</tr>");
            }
            html.push_str("</tbody></table>");
            self.blocks.push(Block::Html(html));
            self.borders = false;
        }
        self.blocks.extend(loose);
    }

    fn font_table(&mut self, group: &[u8]) {
        self.head.font_table = raw_group(group).unwrap_or_default();
        let (mut i, mut depth, mut skip_from) = (0, 0usize, usize::MAX);
        let (mut font, mut name) = (0, Vec::new());
        while i < group.len() {
            match group[i] {
                b'{' => {
                    depth += 1;
                    // {\*\panose ...}, {\*\falt ...}
                    if group[i + 1..].starts_with(b"\\*") {
                        skip_from = skip_from.min(depth);
                    }
                }
                b'}' => {
                    if depth == skip_from {
                        skip_from = usize::MAX;
                    }
                    depth = depth.saturating_sub(1);
                }
                b'\\' if group.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                    let (word, value, next) = control_word(group, i + 1);
                    match word {
                        "f" => font = value.unwrap_or(0),
                        "fcharset" => {
                            self.charsets.insert(font, value.unwrap_or(0));
                        }
                        _ => {}
                    }
                    i = next;
                    continue;
                }
                b'\\' => i += 1,
                b';' if skip_from == usize::MAX => {
                    let text = String::from_utf8_lossy(&std::mem::take(&mut name)).into_owned();
                    // Goes into a style attribute.
                    let text: String = text.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).collect();
                    self.head.fonts.insert(font, text.trim().to_string());
                }
                b if skip_from == usize::MAX && b >= b' ' => name.push(b),
                _ => {}
            }
            i += 1;
        }
    }

    /// Something HTML cannot show: a marker that carries the RTF.
    fn raw(&mut self, group: &[u8], label: &str) {
        if let Some(raw) = raw_group(group) {
            let html = format!(
                "<span class=\"rtf-raw\" contenteditable=\"false\" title=\"Kept when saving, but cannot be shown here\" data-rtf=\"{}\">{label}</span>",
                escape_html(&raw)
            );
            self.push_html(&html, label);
        }
    }

    fn picture(&mut self, group: &[u8]) {
        let (mut mime, mut data, mut i, mut depth) = ("", Vec::new(), 0, 0);
        let mut size = BTreeMap::new();
        while i < group.len() {
            match group[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b'\\' if group.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                    let (word, value, next) = control_word(group, i + 1);
                    i = next;
                    match word {
                        "pngblip" => mime = "image/png",
                        "jpegblip" => mime = "image/jpeg",
                        "bin" => {
                            let end = (i + value.unwrap_or(0).max(0) as usize).min(group.len());
                            data = group[i..end].iter().flat_map(|b| format!("{b:02x}").into_bytes()).collect();
                            i = end;
                        }
                        _ => {
                            size.insert(word.to_string(), value.unwrap_or(0));
                        }
                    }
                    continue;
                }
                b'\\' => i += 1,
                // Nested groups hold picture properties, not data.
                b if depth == 1 && b.is_ascii_hexdigit() => data.push(b),
                _ => {}
            }
            i += 1;
        }
        if mime.is_empty() {
            return self.raw(group, "[picture]");
        }
        let bytes: Vec<u8> = data
            .chunks_exact(2)
            .filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
            .collect();
        let side = |goal: &str, scale: &str| {
            let twips = size.get(goal).copied().unwrap_or(0) as f64 * size.get(scale).copied().unwrap_or(100) as f64 / 100.0;
            if twips > 0.0 { (twips / 15.0).round() as i64 } else { 0 }
        };
        let (w, h) = (side("picwgoal", "picscalex"), side("pichgoal", "picscaley"));
        let size = if w > 0 && h > 0 { format!(" width=\"{w}\" height=\"{h}\"") } else { String::new() };
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.push_html(&format!("<img alt=\"\" src=\"data:{mime};base64,{encoded}\"{size}>"), "");
    }
}

/// The control word after `\*`.
fn group_word(src: &[u8], mut i: usize) -> &str {
    while src.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
        i += 1;
    }
    if src.get(i) == Some(&b'\\') { control_word(src, i + 1).0 } else { "" }
}

fn link_target(inst: &str) -> Option<String> {
    let rest = inst.trim().strip_prefix("HYPERLINK")?.trim();
    let (local, rest) = match rest.strip_prefix("\\l") {
        Some(r) => ("#", r.trim()),
        None => ("", rest),
    };
    let url = format!("{local}{}", rest.trim_start_matches('"').split('"').next()?.trim());
    safe_link(&url).then_some(url)
}

/// Join blocks, turning runs of list items into nested lists.
fn render(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut open: Vec<bool> = Vec::new(); // `ordered` per open list
    let close = |out: &mut String, open: &mut Vec<bool>| {
        out.push_str(if open.pop() == Some(true) { "</li></ol>" } else { "</li></ul>" });
    };
    for block in blocks {
        match block {
            Block::Html(html) => {
                while !open.is_empty() {
                    close(&mut out, &mut open);
                }
                out.push_str(html);
            }
            Block::Item { level, ordered, html } => {
                while open.len() > level + 1 || (open.len() == level + 1 && open.last() != Some(ordered)) {
                    close(&mut out, &mut open);
                }
                if open.len() == level + 1 {
                    out.push_str("</li>");
                }
                while open.len() < level + 1 {
                    if !open.is_empty() && out.ends_with("l>") {
                        out.push_str("<li>");
                    }
                    out.push_str(if *ordered { "<ol>" } else { "<ul>" });
                    open.push(*ordered);
                }
                out.push_str(html);
            }
        }
    }
    while !open.is_empty() {
        close(&mut out, &mut open);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(body: &str) -> String {
        let head = r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fnil Arial;}{\f1\fcharset204 Times New Roman;}{\f2\fcharset2 Symbol;}}{\colortbl ;\red255\green0\blue0;}";
        parse(format!("{head}{body}}}").as_bytes()).unwrap().html
    }

    #[test]
    fn character_formats() {
        assert_eq!(html(r"a \b bold\b0  \i it\i0\par"), "<p>a <b>bold</b> <i>it</i></p>");
        assert_eq!(html(r"{\cf1\fs36 big}\par"), r#"<p><span style="font-size:18pt;color:#ff0000;">big</span></p>"#);
        assert_eq!(html(r"x{\super 2}\ul u\ulnone\par"), "<p>x<sup>2</sup><u>u</u></p>");
        assert_eq!(html(r"{\v hidden}a<b>&\par"), "<p>a&lt;b&gt;&amp;</p>");
    }

    #[test]
    fn encodings() {
        assert_eq!(html(r"caf\'e9 \u8364? \u-10179?\u-8704?\par"), "<p>café € 😀</p>");
        assert_eq!(html(r"{\f1 \'cf\'f0}\par"), "<p><span style=\"font-family:'Times New Roman';\">Пр</span></p>");
        assert_eq!(html(r"{\uc2\u241 \'f1x}y\ldblquote q\rdblquote\par"), "<p>ñy“q”</p>");
        assert_eq!(html(r"\{\\\}\par"), r"<p>{\}</p>");
    }

    #[test]
    fn paragraphs_lists_and_tables() {
        assert_eq!(html(r"\pard\qc\li720 c\par\pard\par d"), r#"<p style="text-align:center;margin-left:36pt;">c</p><p><br></p><p>d</p>"#);
        let item = r"\pard{\pntext\f2\'b7\tab}{\*\pn\pnlvlblt{\pntxtb\'b7}}\fi-360\li720 ";
        let list = html(&format!(r"{item}a\par{item}b\par\pard{{\listtext 1.\tab}}n\par\pard z\par"));
        assert_eq!(list, "<ul><li>a</li><li>b</li></ul><ol><li>n</li></ol><p>z</p>");
        let nested = html(r"\pard{\listtext x\tab}a\par{\listtext y\tab}\ilvl1 b\par\pard z\par");
        assert_eq!(nested, "<ol><li>a<ol><li>b</li></ol></li></ol><p>z</p>");
        let table = html(r"\trowd\clbrdrt\brdrs\cellx1000\cellx3000\pard\intbl a\cell b\cell\row\pard after\par");
        assert_eq!(table, r#"<table><tbody><tr><td style="width:50pt"><p>a</p></td><td style="width:100pt"><p>b</p></td></tr></tbody></table><p>after</p>"#);
    }

    #[test]
    fn links_pictures_and_kept_parts() {
        let link = html(r#"{\field{\*\fldinst{HYPERLINK "https://a.b/?x=1&y"}}{\fldrslt{go}}} end\par"#);
        assert_eq!(link, r#"<p><a href="https://a.b/?x=1&amp;y">go</a> end</p>"#);
        assert_eq!(html(r#"{\field{\*\fldinst{HYPERLINK "javascript:x"}}{\fldrslt{go}}}\par"#), "<p>go</p>");
        let png = html(r"{\pict{\*\picprop{\sp ab}}\pngblip\picwgoal300\pichgoal150 0102ff}\par");
        assert_eq!(png, r#"<p><img alt="" src="data:image/png;base64,AQL/" width="20" height="10"></p>"#);
        let wmf = html(r"{\pict\wmetafile8 0102}\par");
        assert!(wmf.contains(r#"data-rtf="{\pict\wmetafile8 0102}""#), "{wmf}");

        let doc = parse(br"{\rtf1\deff0{\fonttbl{\f0 Arial;}}\paperw12240{\header\pard top\par}{\*\generator X;}body\par}").unwrap();
        assert_eq!(doc.html, "<p>body</p>");
        assert_eq!(doc.head.extra, r"\paperw12240{\header\pard top\par}");
        assert!(parse(b"plain").is_err());
    }

    #[test]
    fn broken_input_does_not_panic() {
        let doc = br#"{\rtf1{\fonttbl{\f0 A;}}{\pict\pngblip\bin99999 x}\'e\u-1{\field{\*\fldinst HYPERLINK "}\trowd\cell\row}}}"#;
        for end in 5..=doc.len() {
            let _ = parse(&doc[..end]);
        }
    }
}
