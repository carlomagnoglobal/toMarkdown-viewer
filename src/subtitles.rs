//! Subtitles and captions: SubRip, WebVTT, SubStation Alpha, TTML/DFXP, SAMI,
//! SubViewer and Scenarist (CEA-608) as one list of timed, styled texts.

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use roxmltree::Node;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

pub const EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "ttml", "dfxp", "itt", "sbv"];

#[derive(Serialize, Debug, Clone, Default, PartialEq)]
pub struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    /// "#rrggbb"
    color: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Run {
    text: String,
    #[serde(flatten)]
    style: Style,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Cue {
    /// Milliseconds.
    start: i64,
    end: Option<i64>,
    /// Who speaks, or the language if the file has several.
    label: String,
    runs: Vec<Run>,
}

#[derive(Serialize, Debug, Default)]
pub struct Subtitles {
    title: String,
    cues: Vec<Cue>,
    /// Why there is nothing to show in a file that is not damaged.
    note: Option<&'static str>,
}

/// Whether a file whose extension has other uses too holds subtitles.
/// `start` is its beginning.
pub fn is_subtitle_content(ext: &str, start: &[u8]) -> bool {
    // Also finds it in UTF-16.
    let text: String = start.iter().filter(|b| **b != 0).map(|b| b.to_ascii_lowercase() as char).collect();
    match ext {
        "smi" | "sami" => text.contains("<sami"),
        "scc" => text.contains("scenarist_scc"),
        "xml" => ["/ns/ttml", "/ttaf1"].iter().any(|n| text.contains(n)) && ["<tt ", "<tt\n", "<tt\r", "<tt:tt"].iter().any(|n| text.contains(n)),
        _ => false,
    }
}

/// The text of a file, and whether it is UTF-8.
pub fn decode(bytes: &[u8]) -> (String, bool) {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, broken) = encoding.decode_with_bom_removal(bytes);
        if encoding != encoding_rs::UTF_8 || !broken {
            return (text.into_owned(), encoding == encoding_rs::UTF_8);
        }
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_string(), true);
    }
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    let korean = start.contains("<sami") && (start.contains("ko-kr") || start.contains("krcc"));
    let encoding = if korean { encoding_rs::EUC_KR } else { encoding_rs::WINDOWS_1252 };
    (encoding.decode_without_bom_handling(bytes).0.into_owned(), false)
}

pub fn parse(ext: &str, text: &str) -> Result<Subtitles, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let found = match ext {
        "ass" | "ssa" => substation(&text),
        "ttml" | "dfxp" | "itt" | "xml" => ttml(&text).map_err(|e| format!("This {} file is damaged or incomplete: {e}", ext.to_uppercase()))?,
        "smi" | "sami" => sami(&text),
        "scc" => scenarist(&text),
        "sbv" => subviewer(&text),
        _ => arrows(&text, ext == "vtt"),
    };
    if found.cues.is_empty() && found.note.is_none() {
        return Err(format!("This {} file is damaged or incomplete: it has no subtitles.", ext.to_uppercase()));
    }
    Ok(found)
}

/// "1:02:03,450", "02:03.45" or "3.5" in milliseconds.
fn clock(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let mut seconds = 0.0;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 || s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b':') {
        return None;
    }
    for part in parts {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some((seconds * 1000.0).round() as i64)
}

/// "#rrggbb" from the ways colors are written in these formats.
fn color(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let named = [("white", "ffffff"), ("silver", "c0c0c0"), ("gray", "808080"), ("grey", "808080"), ("black", "000000"), ("maroon", "800000"), ("red", "ff0000"),
        ("purple", "800080"), ("fuchsia", "ff00ff"), ("magenta", "ff00ff"), ("green", "008000"), ("lime", "00ff00"), ("olive", "808000"), ("yellow", "ffff00"),
        ("navy", "000080"), ("blue", "0000ff"), ("teal", "008080"), ("aqua", "00ffff"), ("cyan", "00ffff"), ("orange", "ffa500"), ("pink", "ffc0cb")];
    if let Some((_, hex)) = named.iter().find(|(name, _)| *name == s) {
        return Some(format!("#{hex}"));
    }
    if let Some(rest) = s.strip_prefix("rgb") {
        let n: Vec<u8> = rest.trim_start_matches('a').trim_matches(['(', ')', ' ']).split(',').take(3).filter_map(|n| n.trim().parse().ok()).collect();
        return (n.len() == 3).then(|| format!("#{:02x}{:02x}{:02x}", n[0], n[1], n[2]));
    }
    let hex = s.strip_prefix('#').unwrap_or(&s);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => Some(format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>())),
        6 | 8 => Some(format!("#{}", &hex[..6])),
        _ => None,
    }
}

fn push(runs: &mut Vec<Run>, text: &str, style: &Style) {
    match runs.last_mut() {
        _ if text.is_empty() => {}
        Some(last) if last.style == *style => last.text.push_str(text),
        _ => runs.push(Run { text: text.to_string(), style: style.clone() }),
    }
}

/// Without white space at the ends; None if nothing else is left.
fn trimmed(mut runs: Vec<Run>) -> Option<Vec<Run>> {
    while let Some(last) = runs.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() { break; }
        runs.pop();
    }
    while let Some(first) = runs.first_mut() {
        first.text = first.text.trim_start().to_string();
        if !first.text.is_empty() { break; }
        runs.remove(0);
    }
    (!runs.is_empty()).then_some(runs)
}

/// White space as in HTML: one space, and none around line breaks.
fn collapsed(runs: Vec<Run>) -> Vec<Run> {
    let mut before = '\n';
    let mut out: Vec<Run> = Vec::new();
    for run in runs {
        let mut text = String::new();
        for c in run.text.chars() {
            // U+2028 stands for <br> until here.
            let c = match c { '\u{2028}' => '\n', ' ' | '\t' | '\n' => ' ', c => c };
            if c == ' ' && matches!(before, ' ' | '\n') { continue; }
            if c == '\n' && before == ' ' && text.ends_with(' ') { text.pop(); }
            text.push(c);
            before = c;
        }
        push(&mut out, &text, &run.style);
    }
    out
}

fn entities(s: &str) -> String {
    static ENTITY: Lazy<Regex> = Lazy::new(|| Regex::new(r"&(#x[0-9a-fA-F]{1,6}|#\d{1,7}|\w{2,6});?").unwrap());
    ENTITY.replace_all(s, |c: &fancy_regex::Captures<str>| {
        let name = &c[1];
        let number = name.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok()));
        match name.to_ascii_lowercase().as_str() {
            "amp" => "&".into(), "lt" => "<".into(), "gt" => ">".into(), "quot" => "\"".into(), "apos" => "'".into(), "nbsp" => "\u{a0}".into(),
            "lrm" => "\u{200e}".into(), "rlm" => "\u{200f}".into(),
            _ => number.and_then(char::from_u32).map_or_else(|| c[0].to_string(), String::from),
        }
    }).into_owned()
}

/// The value of an attribute in a tag, quoted or not.
fn attribute(tag: &str, name: &str) -> Option<String> {
    static ATTRIBUTE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"([\w:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).unwrap());
    ATTRIBUTE.captures_iter(tag).flatten().find(|c| c[1].eq_ignore_ascii_case(name))
        .and_then(|c| c.get(2).or(c.get(3)).or(c.get(4)).map(|m| m.as_str().to_string()))
}

/// The classes of a style sheet with their lower-case properties.
fn classes(css: &str) -> HashMap<String, HashMap<String, String>> {
    static RULE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\.([\w-]+)\s*\)?\s*\{([^}]*)\}").unwrap());
    RULE.captures_iter(css).flatten().map(|c| {
        let properties = c[2].split(';').filter_map(|p| p.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        (c[1].to_ascii_lowercase(), properties)
    }).collect()
}

fn apply_css(style: &mut Style, css: &HashMap<String, String>) {
    if let Some(c) = css.get("color").and_then(|c| color(c)) { style.color = Some(c); }
    if css.get("font-weight").is_some_and(|w| w == "bold" || w.parse().is_ok_and(|n: u32| n >= 600)) { style.bold = true; }
    if css.get("font-style").is_some_and(|s| s == "italic" || s == "oblique") { style.italic = true; }
    if css.get("text-decoration").is_some_and(|d| d.contains("underline")) { style.underline = true; }
}

#[derive(PartialEq, Clone, Copy)]
enum Markup { SubRip, WebVtt, Sami }

/// Text with tags such as <i>; also gives the speaker of a WebVTT text.
fn markup(text: &str, kind: Markup, css: &HashMap<String, HashMap<String, String>>, base: Style) -> (Vec<Run>, String) {
    static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"<(/?)([A-Za-z]+|\d[\d:.]*)([^<>]*)>|\{\\[^{}]*\}").unwrap());
    let plain = |s: &str| if kind == Markup::SubRip { s.to_string() } else { entities(s) };
    let (mut runs, mut speaker, mut open, mut at) = (Vec::new(), String::new(), vec![(String::new(), base)], 0);
    for tag in TAG.captures_iter(text).flatten() {
        let whole = tag.get(0).unwrap();
        let name = tag.get(2).map_or("", |m| m.as_str()).to_ascii_lowercase();
        let rest = tag.get(3).map_or("", |m| m.as_str());
        let known = match kind {
            Markup::Sami => !name.is_empty(),
            // Some SubRip files have positions of SubStation Alpha.
            Markup::SubRip => matches!(name.as_str(), "" | "b" | "i" | "u" | "s" | "font" | "br"),
            Markup::WebVtt => matches!(name.as_str(), "b" | "i" | "u" | "c" | "v" | "lang" | "ruby" | "rt") || name.starts_with(|c: char| c.is_ascii_digit()),
        };
        if !known { continue; }
        push(&mut runs, &plain(&text[at..whole.start()]), &open[open.len() - 1].1);
        at = whole.end();
        if name == "br" {
            push(&mut runs, if kind == Markup::Sami { "\u{2028}" } else { "\n" }, &open[open.len() - 1].1);
        } else if tag.get(1).is_some_and(|m| m.as_str() == "/") {
            if let Some(i) = open.iter().skip(1).rposition(|(n, _)| *n == name) { open.truncate(i + 1); }
        } else if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) {
            let mut style = open[open.len() - 1].1.clone();
            match name.as_str() {
                "b" | "strong" => style.bold = true,
                "i" | "em" => style.italic = true,
                "u" => style.underline = true,
                "font" => if let Some(c) = attribute(rest, "color").and_then(|c| color(&c)) { style.color = Some(c) },
                _ => {}
            }
            if kind == Markup::WebVtt {
                let (names, about) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                for class in names.split('.').filter(|c| !c.is_empty()).map(str::to_ascii_lowercase) {
                    match css.get(&class) {
                        Some(css) => apply_css(&mut style, css),
                        // Color names are classes that always exist.
                        None => if let Some(c) = (!class.bytes().all(|b| b.is_ascii_hexdigit())).then(|| color(&class)).flatten() { style.color = Some(c) },
                    }
                }
                if name == "v" && speaker.is_empty() { speaker = entities(about.trim()); }
            }
            open.push((name, style));
        }
    }
    push(&mut runs, &plain(&text[at..]), &open[open.len() - 1].1);
    (runs, speaker)
}

/// SubRip and WebVTT: "start --> end" and the lines below it.
fn arrows(text: &str, vtt: bool) -> Subtitles {
    let kind = if vtt { Markup::WebVtt } else { Markup::SubRip };
    let mut css = HashMap::new();
    let times = |line: &str| {
        let (start, rest) = line.split_once("-->")?;
        Some((clock(start)?, clock(rest.split_whitespace().next()?)?))
    };
    let lines: Vec<&str> = text.lines().collect();
    let (mut cues, mut i) = (Vec::new(), 0);
    while i < lines.len() {
        if vtt && lines[i].trim() == "STYLE" {
            let end = lines[i..].iter().position(|l| l.trim().is_empty()).map_or(lines.len(), |n| i + n);
            css.extend(classes(&lines[i..end].join("\n")));
            i = end;
        }
        let Some((start, end)) = lines.get(i).and_then(|l| times(l)) else { i += 1; continue };
        i += 1;
        let from = i;
        while i < lines.len() && times(lines[i]).is_none() && !(vtt && lines[i].trim().is_empty()) { i += 1; }
        let mut body = &lines[from..i];
        // The number of the next one; SubRip texts may have empty lines.
        if !vtt && i < lines.len() && body.last().is_some_and(|l| l.trim().parse::<u64>().is_ok()) { body = &body[..body.len() - 1]; }
        let (runs, label) = markup(&body.join("\n"), kind, &css, Style::default());
        cues.push(Cue { start, end: Some(end), label, runs: trimmed(runs).unwrap_or_default() });
    }
    let note = (vtt && cues.is_empty() && text.starts_with("WEBVTT")).then_some("This file has no subtitles yet.");
    Subtitles { cues, note, ..Default::default() }
}

/// SubViewer, as YouTube exports it: "0:00:01.000,0:00:03.000" and lines.
fn subviewer(text: &str) -> Subtitles {
    let mut cues: Vec<Cue> = Vec::new();
    for block in text.split("\n\n") {
        let (times, body) = block.trim_start_matches('\n').split_once('\n').unwrap_or((block, ""));
        let Some((Some(start), Some(end))) = times.split_once(',').map(|(a, b)| (clock(a), clock(b))) else { continue };
        let runs = vec![Run { text: body.replace("[br]", "\n"), style: Style::default() }];
        cues.push(Cue { start, end: Some(end), label: String::new(), runs: trimmed(runs).unwrap_or_default() });
    }
    Subtitles { cues, ..Default::default() }
}

/// SubStation Alpha (.ssa, .ass).
fn substation(text: &str) -> Subtitles {
    static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"\\(1?c|b|i|u|r|p)(&?H?[0-9A-Fa-f]+&?|[^\\]*)(?=\\|$)").unwrap());
    // "&HAABBGGRR", or the same as a decimal number.
    let bgr = |s: &str| {
        let s = s.trim().trim_matches('&');
        let n = match s.strip_prefix(['H', 'h']) { Some(hex) => i64::from_str_radix(hex, 16), None => s.parse() }.ok()?;
        Some(format!("#{:02x}{:02x}{:02x}", n & 255, n >> 8 & 255, n >> 16 & 255))
    };
    let (mut section, mut fields, mut title) = (String::new(), Vec::<String>::new(), String::new());
    let (mut styles, mut cues) = (HashMap::<String, Style>::new(), Vec::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_ascii_lowercase();
            fields.clear();
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        let values: Vec<&str> = value.splitn(fields.len().max(1), ',').collect();
        let get = |name: &str| fields.iter().position(|f| f == name).and_then(|i| values.get(i)).map_or("", |v| v.trim());
        match key.as_str() {
            "title" if section == "[script info]" => title = value.to_string(),
            "format" => fields = value.split(',').map(|f| f.trim().to_ascii_lowercase()).collect(),
            "style" if section.contains("styles") => {
                let on = |name| !matches!(get(name), "" | "0");
                let style = Style { bold: on("bold"), italic: on("italic"), underline: on("underline"), color: bgr(get("primarycolour")) };
                styles.insert(get("name").trim_start_matches('*').to_string(), style);
            }
            "dialogue" if section == "[events]" => {
                let Some(start) = clock(get("start")) else { continue };
                let base = styles.get(get("style").trim_start_matches('*')).cloned().unwrap_or_default();
                let (mut style, mut runs, mut drawing, mut rest) = (base.clone(), Vec::new(), false, get("text"));
                while !rest.is_empty() {
                    let (before, tags) = match rest.split_once('{') { Some((a, b)) if b.contains('}') => (a, Some(b)), _ => (rest, None) };
                    if !drawing { push(&mut runs, &before.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", "\u{a0}"), &style); }
                    let Some((tags, after)) = tags.and_then(|t| t.split_once('}')) else { break };
                    for tag in TAG.captures_iter(tags).flatten() {
                        let (value, number) = (&tag[2], tag[2].parse::<i64>().ok());
                        let on = |default| number.map_or(default, |n| n != 0);
                        match &tag[1] {
                            "b" => if value.is_empty() || number.is_some() { style.bold = number.map_or(base.bold, |n| n == 1 || n >= 600) },
                            "i" => if value.is_empty() || number.is_some() { style.italic = on(base.italic) },
                            "u" => if value.is_empty() || number.is_some() { style.underline = on(base.underline) },
                            "p" => if number.is_some() { drawing = on(false) },
                            "r" => style = styles.get(value).unwrap_or(&base).clone(),
                            _ => style.color = if value.is_empty() { base.color.clone() } else { bgr(value) },
                        }
                    }
                    rest = after;
                }
                let label = ["name", "actor"].iter().map(|n| get(n)).find(|n| !n.is_empty()).unwrap_or("").to_string();
                // Without text it is a drawing.
                if let Some(runs) = trimmed(runs) { cues.push(Cue { start, end: clock(get("end")), label, runs }); }
            }
            _ => {}
        }
    }
    cues.sort_by_key(|c| c.start);
    let note = (cues.is_empty() && section == "[events]").then_some("This file has no subtitles with text.");
    Subtitles { title, cues, note }
}

/// Timed Text Markup Language (.ttml, .dfxp, .itt).
fn ttml(text: &str) -> Result<Subtitles, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "tt" {
        return Err("it is not Timed Text.".into());
    }
    let parameter = |name: &str| root.attributes().find(|a| a.name() == name).map(|a| a.value());
    let mut rate = parameter("frameRate").and_then(|r| r.trim().parse().ok()).filter(|r| *r > 0.0).unwrap_or(30.0);
    let ticks = parameter("tickRate").and_then(|r| r.trim().parse().ok()).filter(|r| *r > 0.0).unwrap_or(if parameter("frameRate").is_some() { rate } else { 1.0 });
    if let Some([a, b]) = parameter("frameRateMultiplier").map(|m| m.split([' ', ':']).filter_map(|n| n.parse::<f64>().ok()).collect::<Vec<_>>()).as_deref() {
        if *a > 0.0 && *b > 0.0 { rate *= a / b; }
    }
    let styles = doc.descendants().filter(|n| n.tag_name().name() == "style").filter_map(|n| Some((n.attributes().find(|a| a.name() == "id")?.value(), n))).collect();
    let mut reader = Ttml { rate, ticks, styles, cues: Vec::new() };
    if let Some(body) = root.children().find(|n| n.tag_name().name() == "body") {
        reader.walk(body, 0, None, Style::default());
    }
    let title = root.children().filter(|n| n.tag_name().name() == "head").flat_map(|h| h.descendants()).find(|n| n.tag_name().name() == "title").and_then(|n| n.text()).unwrap_or("").trim().to_string();
    reader.cues.sort_by_key(|c| c.start);
    let note = reader.cues.is_empty().then_some("This file has no subtitles with text.");
    Ok(Subtitles { title, cues: reader.cues, note })
}

struct Ttml<'a> {
    rate: f64,
    ticks: f64,
    styles: HashMap<&'a str, Node<'a, 'a>>,
    cues: Vec<Cue>,
}

impl Ttml<'_> {
    fn time(&self, s: &str) -> Option<i64> {
        let s = s.trim();
        if s.contains(':') {
            // Frames may follow the seconds: "00:00:01:12".
            return match s.splitn(4, ':').collect::<Vec<_>>()[..] {
                [h, m, sec, frames] => Some(clock(&format!("{h}:{m}:{sec}"))? + (frames.parse::<f64>().ok()? * 1000.0 / self.rate).round() as i64),
                _ => clock(s),
            };
        }
        let unit = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let n: f64 = s[..s.len() - unit.len()].parse().ok()?;
        let ms = match unit { "h" => n * 3.6e6, "m" => n * 6e4, "s" | "" => n * 1e3, "ms" => n, "f" => n * 1e3 / self.rate, "t" => n * 1e3 / self.ticks, _ => return None };
        Some(ms.round() as i64)
    }

    fn style(&self, node: Node, style: &mut Style, depth: usize) {
        for name in node.attributes().filter(|a| a.name() == "style" && a.namespace().is_none()).flat_map(|a| a.value().split_whitespace()) {
            if let Some(named) = self.styles.get(name).filter(|_| depth < 8) { self.style(*named, style, depth + 1); }
        }
        for a in node.attributes().filter(|a| a.namespace().is_some_and(|n| n.ends_with("#styling") || n.ends_with("#style"))) {
            match a.name() {
                "color" => if let Some(c) = color(a.value()) { style.color = Some(c) },
                "fontWeight" => style.bold = a.value() == "bold",
                "fontStyle" => style.italic = matches!(a.value(), "italic" | "oblique"),
                "textDecoration" => style.underline = a.value().split_whitespace().any(|d| d == "underline"),
                _ => {}
            }
        }
    }

    /// `start` and `end` are the times of the parent.
    fn walk(&mut self, node: Node, start: i64, end: Option<i64>, mut style: Style) {
        let time = |name: &str| node.attribute(name).and_then(|t| self.time(t));
        let from = start + time("begin").unwrap_or(0);
        let to = match (time("end"), time("dur")) {
            (Some(e), Some(d)) => Some((start + e).min(from + d)),
            (Some(e), None) => Some(start + e),
            (None, Some(d)) => Some(from + d),
            _ => None,
        };
        let to = match (to, end) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) };
        self.style(node, &mut style, 0);
        let timed_parts = node.descendants().skip(1).any(|n| n.tag_name().name() == "span" && n.has_attribute("begin"));
        if matches!(node.tag_name().name(), "p" | "span") && !timed_parts {
            let mut runs = Vec::new();
            self.text(node, &style, &mut runs);
            if let Some(runs) = trimmed(collapsed(runs)) { self.cues.push(Cue { start: from, end: to, label: String::new(), runs }); }
            return;
        }
        for child in node.children().filter(Node::is_element) {
            if matches!(child.tag_name().name(), "div" | "p" | "span") { self.walk(child, from, to, style.clone()); }
        }
    }

    fn text(&self, node: Node, style: &Style, runs: &mut Vec<Run>) {
        for child in node.children() {
            if child.is_text() {
                push(runs, child.text().unwrap_or(""), style);
            } else if child.tag_name().name() == "br" {
                push(runs, "\u{2028}", style);
            } else if child.tag_name().name() == "span" {
                let mut inner = style.clone();
                self.style(child, &mut inner, 0);
                self.text(child, &inner, runs);
            }
        }
    }
}

/// SAMI (.smi): a text is shown until the next one in its language.
fn sami(text: &str) -> Subtitles {
    static PART: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<(sync|p|/body|/sami)\b([^>]*)>").unwrap());
    static HEAD: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());
    let title = HEAD.captures(text).ok().flatten().map_or(String::new(), |c| entities(c[1].trim()));
    let body = text.to_ascii_lowercase().find("<sync").unwrap_or(text.len());
    let css = classes(&text[..body]);
    let parts: Vec<_> = PART.captures_iter(&text[body..]).flatten().map(|c| (c.get(0).unwrap().range(), c[1].to_ascii_lowercase(), c[2].to_string())).collect();
    let (mut time, mut order, mut open) = (None, Vec::<String>::new(), HashMap::<String, usize>::new());
    let mut cues: Vec<Cue> = Vec::new();
    for (i, (range, name, attributes)) in parts.iter().enumerate() {
        if name == "sync" { time = attribute(attributes, "start").and_then(|s| s.trim_end_matches("ms").parse::<i64>().ok()); }
        let (Some(start), "sync" | "p") = (time, name.as_str()) else { continue };
        let raw = &text[body..][range.end..parts.get(i + 1).map_or(text.len() - body, |p| p.0.start)];
        if name == "sync" && raw.trim().is_empty() { continue; }
        // An empty text that some programs escape twice.
        let raw = &raw.replace("&amp;nbsp;", "&nbsp;");
        let class = attribute(attributes, "class").filter(|_| name == "p").unwrap_or_default().to_ascii_lowercase();
        if !order.contains(&class) { order.push(class.clone()); }
        if let Some(before) = open.remove(&class) { cues[before].end = Some(start); }
        let mut style = Style::default();
        if let Some(css) = css.get(&class) { apply_css(&mut style, css); }
        if let Some(runs) = trimmed(collapsed(markup(raw, Markup::Sami, &css, style).0)) {
            open.insert(class.clone(), cues.len());
            cues.push(Cue { start, end: None, label: class, runs });
        }
    }
    for cue in &mut cues {
        cue.label = if order.len() < 2 { String::new() } else { css.get(&cue.label).and_then(|c| c.get("name").or(c.get("lang"))).cloned().unwrap_or(cue.label.to_uppercase()) };
    }
    let note = (cues.is_empty() && !parts.is_empty()).then_some("This file has no subtitles with text.");
    Subtitles { title, cues, note }
}

/// Scenarist (.scc): the bytes of CEA-608 captions, of the first channel.
fn scenarist(text: &str) -> Subtitles {
    let mut captions = Captions::default();
    let mut timed = false;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(start) = words.next().and_then(scc_frame) else { continue };
        timed = true;
        // Every pair of bytes takes one frame.
        for (i, word) in words.enumerate() {
            let Ok(word) = u16::from_str_radix(word, 16) else { continue };
            // 29.97 frames per second.
            captions.word((word >> 8) as u8 & 0x7F, word as u8 & 0x7F, ((start + i as i64) as f64 * 1001.0 / 30.0).round() as i64);
        }
        captions.last = (0, 0);
    }
    captions.finish(None);
    let note = (captions.cues.is_empty() && timed).then_some("This file has times and control codes, but no caption text.");
    Subtitles { cues: captions.cues, note, ..Default::default() }
}

/// The number of a frame: "00:01:00:02", or "00:01:00;02" where two numbers
/// are skipped every minute, except every tenth.
fn scc_frame(s: &str) -> Option<i64> {
    // Some files have a comma after the time.
    let s = s.trim_end_matches(',');
    let n: Vec<i64> = s.split([':', ';', '.', ',']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [h, m, sec, frame] = n[..] else { return None };
    let minutes = h * 60 + m;
    let skipped = if s.contains([';', '.', ',']) { 2 * (minutes - minutes / 10) } else { 0 };
    Some((minutes * 60 + sec) * 30 + frame - skipped)
}

#[derive(Default)]
struct Captions {
    /// The text being received by its row on the screen, and since when it is there.
    text: BTreeMap<u8, Vec<Run>>,
    since: Option<i64>,
    /// The text on screen that was prepared before.
    shown: Option<(i64, Vec<Run>)>,
    /// Whether text appears as it arrives.
    direct: bool,
    other_channel: bool,
    style: Style,
    row: u8,
    last: (u8, u8),
    cues: Vec<Cue>,
}

impl Captions {
    fn word(&mut self, a: u8, b: u8, now: i64) {
        const BASIC: [(u8, char); 11] = [(0x27, '’'), (0x2A, 'á'), (0x5C, 'é'), (0x5E, 'í'), (0x5F, 'ó'), (0x60, 'ú'), (0x7B, 'ç'), (0x7C, '÷'), (0x7D, 'Ñ'), (0x7E, 'ñ'), (0x7F, '█')];
        const SPECIAL: &str = "®°½¿™¢£♪à\u{a0}èâêîôû";
        const MORE: [&str; 2] = ["ÁÉÓÚÜü‘¡*’—©℠•“”ÀÂÇÈÊËëÎÏïÔÙùÛ«»", "ÃãÍÌìÒòÕõ{}\\^_|~ÄäÖöß¥¤│ÅåØø┌┐└┘"];
        if a >= 0x20 {
            self.last = (0, 0);
            for byte in [a, b] {
                if byte >= 0x20 && !self.other_channel {
                    self.add(BASIC.iter().find(|(n, _)| *n == byte).map_or(byte as char, |(_, c)| *c), now);
                }
            }
            return;
        }
        if a < 0x10 { return; }
        // Control codes are sent twice.
        if std::mem::replace(&mut self.last, (a, b)) == (a, b) {
            self.last = (0, 0);
            return;
        }
        self.other_channel = a & 8 != 0;
        if self.other_channel { return; }
        match (a, b) {
            (0x14 | 0x15, 0x20) => { self.finish(Some(now)); self.direct = false; }
            (0x14 | 0x15, 0x25..=0x27 | 0x29) => { if self.direct { self.finish(Some(now)) } else { self.text.clear(); } self.direct = true; }
            (0x14 | 0x15, 0x21) => self.back(),
            (0x14 | 0x15, 0x2C) => { self.hide(now); if self.direct { self.finish(Some(now)); } }
            (0x14 | 0x15, 0x2D) => if self.direct { self.finish(Some(now)) },
            (0x14 | 0x15, 0x2E) => if !self.direct { self.text.clear() },
            (0x14 | 0x15, 0x2F) => {
                self.hide(now);
                self.direct = false;
                self.shown = self.take().map(|t| (now, t));
            }
            (0x11, 0x20..=0x2F) => {
                self.add(' ', now);
                let color = self.style.color.clone();
                self.style = Self::attributes(b - 0x20);
                if b >= 0x2E { self.style.color = color; }
            }
            (0x11, 0x30..=0x3F) => self.add(SPECIAL.chars().nth(b as usize - 0x30).unwrap(), now),
            (0x12 | 0x13, 0x20..=0x3F) => {
                // Instead of a similar letter for old receivers.
                self.back();
                self.add(MORE[a as usize - 0x12].chars().nth(b as usize - 0x20).unwrap(), now);
            }
            (0x10..=0x17, 0x40..=0x7F) => {
                self.row = [11, 1, 3, 12, 14, 5, 7, 9][a as usize & 7] + u8::from(b & 0x20 != 0);
                // Further to the right in a row that has text.
                if self.text.contains_key(&self.row) { self.add(' ', now); }
                self.style = if b & 0x10 == 0 { Self::attributes(b & 0x0F) } else { Style { underline: b & 1 != 0, ..Default::default() } };
            }
            _ => {}
        }
    }

    fn attributes(n: u8) -> Style {
        let colors = [None, Some("#00ff00"), Some("#0000ff"), Some("#00ffff"), Some("#ff0000"), Some("#ffff00"), Some("#ff00ff"), None];
        Style { italic: n >> 1 == 7, underline: n & 1 != 0, color: colors[n as usize >> 1 & 7].map(String::from), bold: false }
    }

    fn add(&mut self, c: char, now: i64) {
        if self.direct { self.since.get_or_insert(now); }
        push(self.text.entry(self.row).or_default(), c.encode_utf8(&mut [0; 4]), &self.style);
    }

    fn back(&mut self) {
        if let Some(run) = self.text.get_mut(&self.row).and_then(|r| r.last_mut()) { run.text.pop(); }
    }

    /// The rows received until now, from top to bottom.
    fn take(&mut self) -> Option<Vec<Run>> {
        std::mem::take(&mut self.text).into_values().filter_map(trimmed).reduce(|mut all, row| {
            if let Some(last) = all.last_mut() { last.text.push('\n'); }
            for run in row { push(&mut all, &run.text, &run.style); }
            all
        })
    }

    fn hide(&mut self, now: i64) {
        if let Some((start, runs)) = self.shown.take() { self.cues.push(Cue { start, end: Some(now), label: String::new(), runs }); }
    }

    /// Text shown as it arrived ends; None at the end of the file.
    fn finish(&mut self, now: Option<i64>) {
        if now.is_none() {
            if let Some((start, runs)) = self.shown.take() { self.cues.push(Cue { start, end: None, label: String::new(), runs }); }
        }
        if !self.direct { return; }
        if let (Some(start), Some(runs)) = (self.since.take(), self.take()) {
            self.cues.push(Cue { start, end: now, label: String::new(), runs });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "start-end label: text", with styles as in "<b i #ff0000>text</>".
    fn read(ext: &str, text: &str) -> Vec<String> {
        parse(ext, text).unwrap().cues.iter().map(|c| {
            let text: String = c.runs.iter().map(|r| {
                let s = &r.style;
                let about = [(s.bold, "b"), (s.italic, "i"), (s.underline, "u")].iter().filter(|x| x.0).map(|x| x.1).chain(s.color.as_deref()).collect::<Vec<_>>().join(" ");
                if about.is_empty() { r.text.clone() } else { format!("<{about}>{}</>", r.text) }
            }).collect();
            format!("{}-{} {}{text}", c.start, c.end.map_or("?".into(), |e| e.to_string()), if c.label.is_empty() { String::new() } else { format!("{}: ", c.label) })
        }).collect()
    }

    #[test]
    fn subrip() {
        let text = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,500 X1:5\r\n{\\an8}<i>One</i> <font color=\"#FF0000\">red</font>\r\nI <3 a <word> &amp;\r\n\r\n2\r\n01:00:04,000 --> 01:00:06,000\r\nTwo\r\n\r\n1984\r\n\r\n3\r\n01:00:07,000 --> 01:00:08,000\r\n42";
        assert_eq!(read("srt", text), ["1000-3500 <i>One</> <#ff0000>red</>\nI <3 a <word> &amp;", "3604000-3606000 Two\n\n1984", "3607000-3608000 42"]);
        assert!(parse("srt", "only words").unwrap_err().starts_with("This SRT file is damaged"));
        assert!(parse("srt", "").is_err());
    }

    #[test]
    fn webvtt() {
        let text = "WEBVTT - x\n\nNOTE no --> cue\n\nSTYLE\n::cue(.big) { color: #0f0; font-weight: bold }\n\nid\n00:01.000 --> 00:03.000 align:start\n<v.loud Ann Lee>Hi &lt;you&gt; <00:02.000><c.big>there</c> <c.yellow>sun</c>\n\n1:00:00.000 --> 1:00:01.000\n<b>x</b>\n";
        assert_eq!(read("vtt", text), ["1000-3000 Ann Lee: Hi <you> <b #00ff00>there</> <#ffff00>sun</>", "3600000-3601000 <b>x</>"]);
        assert!(parse("vtt", "WEBVTT\n").unwrap().note.is_some());
    }

    #[test]
    fn substation_alpha() {
        let text = "[Script Info]\nTitle: T\n[V4+ Styles]\nFormat: Name, PrimaryColour, Bold\nStyle: Main,&H000000FF,-1\nStyle: Plain,&H00FFFFFF,0\n[Events]\nFormat: Layer, Start, End, Style, Name, Text\n\
            Dialogue: 0,0:00:05.00,0:00:06.00,Plain,,{\\p1}m 0 0 l 1 1{\\p0}\nComment: 0,0:00:01.00,0:00:02.00,Main,,no\nDialogue: 0,0:00:03.50,0:00:04.00,Plain,Ann,One, two{\\i1\\bord3\\c&H00FF00&}\\Nthree{\\i0\\c}!{note}\nDialogue: 0,0:00:01.00,0:00:02.00,Main,,First";
        assert_eq!(read("ass", text), ["1000-2000 <b #ff0000>First</>", "3500-4000 Ann: <#ffffff>One, two</><i #00ff00>\nthree</><#ffffff>!</>"]);
    }

    #[test]
    fn timed_text() {
        let text = r##"<?xml version="1.0"?><tt:tt xmlns:tt="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" xmlns:p="http://www.w3.org/ns/ttml#parameter" p:frameRate="25" p:tickRate="100">
            <tt:head><tt:styling><tt:style xml:id="a" s:color="rgba(255,0,0,255)"/><tt:style xml:id="b" style="a" s:fontStyle="italic"/></tt:styling></tt:head>
            <tt:body begin="10s"><tt:div><tt:p begin="00:00:01:05" end="2.5s" style="b">One
               two<tt:br/> <tt:span s:color="#00FF00FF" s:fontStyle="normal">three</tt:span></tt:p>
            <tt:p begin="300t" dur="500ms">x</tt:p><tt:p><tt:span begin="5s" end="6s">a</tt:span><tt:span begin="6s">b</tt:span></tt:p><tt:p begin="9s"/></tt:div></tt:body></tt:tt>"##;
        assert_eq!(read("ttml", text), ["11200-12500 <i #ff0000>One two\n</><#00ff00>three</>", "13000-13500 x", "15000-16000 a", "16000-? b"]);
        assert!(parse("ttml", "<tt><body>").is_err());
        assert!(parse("dfxp", "<html/>").unwrap_err().contains("not Timed Text"));
        assert!(is_subtitle_content("xml", text.as_bytes()));
        assert!(!is_subtitle_content("xml", b"<note>/ns/ttml</note>"));
    }

    #[test]
    fn sami_languages() {
        let text = "<SAMI><HEAD><TITLE>T</TITLE><STYLE><!-- .ENCC {Name: English; lang: en-US;} .FRCC {Name:French;} --></STYLE></HEAD><BODY>\
            <SYNC Start=1000><P Class=ENCC>One<br>\n two &amp; <font color=yellow>three</font><P Class=FRCC>Un\n<SYNC Start=2000><P Class=ENCC>&nbsp;\n<SYNC Start=3000><P Class=FRCC>Deux<SYNC Start=4000><P Class=FRCC>&amp;nbsp;</P></SYNC></BODY></SAMI>";
        assert_eq!(read("smi", text), ["1000-2000 English: One\ntwo & <#ffff00>three</>", "1000-3000 French: Un", "3000-4000 French: Deux"]);
        assert!(!is_subtitle_content("smi", b"SNMPv2-SMI DEFINITIONS ::= BEGIN"));
        let utf16: Vec<u8> = "\u{feff}<SAMI>é".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(is_subtitle_content("smi", &utf16));
        assert_eq!(decode(&utf16), ("<SAMI>é".into(), false));
        assert_eq!(decode(b"caf\xe9 \x93x\x94"), ("café “x”".into(), false));
    }

    #[test]
    fn scenarist_captions() {
        // Prepared, shown, and cleared after it.
        let pop = "Scenarist_SCC V1.0\n\n00:00:01:00\t94ae 94ae 9420 9420 94d0 94d0 c8e5 ecec ef80 9723 9723 91b0 91b0 9470 9470 91ae 91ae f7ef 942f 942f\n\n00:00:03;00\t942c 942c";
        assert_eq!(read("scc", pop), ["1602-3003 Hello®\n<i>wo</>"]);
        // The lower row first, and a comma after the time.
        assert_eq!(read("scc", "Scenarist_SCC V1.0\n\n00:00:01:00,\t9420 9420 9470 9470 c1c2 13d0 13d0 c3c4 942f 942f"), ["1268-? CD\nAB"]);
        // Shown as it arrives, a line at a time.
        let roll = "Scenarist_SCC V1.0\n\n00:00:01:00\t9425 9425 94ad 94ad 9470 9470 c1c2\n\n00:00:02:00\t94ad 94ad 9470 9470 c3c4\n\n00:00:03:00\t942c 942c";
        assert_eq!(read("scc", roll), ["1201-2002 AB", "2135-3003 CD"]);
        let empty = parse("scc", "Scenarist_SCC V1.0\n\n00:00:01:00\t9420 9420 9452\n00:00:03:00\t94ae 94ae").unwrap();
        assert!(empty.cues.is_empty() && empty.note.is_some());
        assert_eq!(scc_frame("00:01:00;02"), Some(1800));
        assert_eq!(scc_frame("00:10:00;00"), Some(17982));
    }

    #[test]
    fn youtube_captions() {
        assert_eq!(read("sbv", "0:00:01.000,0:00:03.000\nOne\ntwo\n\n0:00:04.000,0:00:05.000\nThree\n"), ["1000-3000 One\ntwo", "4000-5000 Three"]);
    }
}
