//! Markdown → HTML rendering for the viewer: syntect-highlighted code,
//! Obsidian syntax (callouts, ==highlights==, %%comments%%, wikilinks,
//! embeds with transclusion), math/mermaid placeholders for the vendored
//! client-side renderers, and local-media inlining as data: URLs.

use std::path::{Path, PathBuf};

use pulldown_cmark::{html, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use syntect::html::{css_for_theme_with_class_style, ClassStyle};

use crate::syntax::{self, escape_html};

use to_markdown_mcp::obsidian::{callout, vault, wikilink};

use crate::pictures::{self, EXTENSIONS as IMAGE_EXTS};
const AUDIO_EXTS: &[&str] = &["mp3", "wav", "m4a", "ogg", "flac"];
const VIDEO_EXTS: &[&str] = &["mp4", "webm", "mov", "ogv"];
const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_MEDIA_BYTES: u64 = 20 * 1024 * 1024;
const MAX_EMBED_DEPTH: usize = 2;

pub struct RenderOpts<'a> {
    /// Directory of the file being rendered (for relative media paths).
    pub file_dir: Option<&'a Path>,
    /// Vault root: enables wikilinks, transclusion, and attachment lookup.
    pub vault_root: Option<&'a Path>,
}

impl RenderOpts<'_> {
    #[cfg_attr(not(test), allow(dead_code))] // used by render tests and plain contexts
    pub const PLAIN: RenderOpts<'static> = RenderOpts { file_dir: None, vault_root: None };
}

/// Class-based syntax CSS for both app themes, scoped so the frontend can
/// inject it once and have code follow the active theme.
pub fn syntax_css() -> String {
    let themes = syntect::highlighting::ThemeSet::load_defaults();
    let light = css_for_theme_with_class_style(&themes.themes["InspiredGitHub"], ClassStyle::Spaced)
        .unwrap_or_default();
    let dark = css_for_theme_with_class_style(&themes.themes["base16-eighties.dark"], ClassStyle::Spaced)
        .unwrap_or_default();
    // Scope: light rules by default and for the light/sepia themes; dark rules
    // under data-theme="dark" and under system-dark when following the OS.
    let scope = |css: &str, prefix: &str| -> String {
        css.lines()
            .map(|l| {
                let t = l.trim_start();
                if t.starts_with('.') || t.starts_with("code") {
                    // Selector lists are comma-separated on one line; every
                    // selector must be scoped or its colors leak across themes.
                    let sel = l.trim_end().trim_end_matches('{').trim_end();
                    let scoped = sel
                        .split(',')
                        .map(|s| format!("{} {}", prefix, s.trim()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{} {{", scoped)
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let any_of = |names: &[&str]| -> String {
        names.iter().map(|n| format!("[data-theme=\"{n}\"]")).collect::<Vec<_>>().join(",")
    };
    // Light rules must be hard-scoped to the light themes (not just outranked):
    // InspiredGitHub ships JSON rules dozens of classes deep whose specificity
    // beats any theme-prefixed dark selector.
    format!(
        "{}\n{}\n{}\n{}\n@media (prefers-color-scheme: light) {{\n{}\n}}\n{}\n@media (prefers-color-scheme: dark) {{\n{}\n}}\n",
        scope(&light, ":root[data-theme=\"light\"]"),
        scope(&light, ":root[data-theme=\"sepia\"]"),
        scope(&light, &format!(":root:is({})", any_of(&["rose", "blue", "lightblue", "green", "lightgreen", "gold", "silver"]))),
        scope(&dark, &format!(":root:is({})", any_of(&["darkblue", "darkgreen", "darkrose", "darkgold", "darksilver", "blacksilver"]))),
        scope(&light, ":root[data-theme=\"system\"]"),
        scope(&dark, ":root[data-theme=\"dark\"]"),
        scope(&dark, ":root[data-theme=\"system\"]"),
    )
}

pub fn percent_encode(s: &str) -> String {
    s.replace('%', "%25").replace(' ', "%20").replace('"', "%22")
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b1 = chunk[0] as u32;
        let b2 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b3 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b1 << 16) | (b2 << 8) | b3;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        _ => "application/octet-stream",
    }
}

// ---- Inline Obsidian syntax (outside code fences) ----

/// Line-based pass applying `%%comment%%` stripping and `==highlight==` →
/// `<mark>` outside fenced code blocks; also extracts `$math$` into
/// placeholder tags the frontend renders with vendored KaTeX.
fn apply_inline_syntax(md: &str) -> String {
    inline_syntax_lines(md).into_iter().map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

/// Each line with the number of the line it comes from.
fn inline_syntax_lines(md: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None; // its sign, and how many
    let mut in_comment = false;
    let mut math_block: Option<Vec<String>> = None;
    for (n, line) in md.lines().enumerate() {
        let trimmed = line.trim_start();
        // Multi-line display math: standalone $$ lines delimit a block.
        if let Some(buf) = &mut math_block {
            if trimmed == "$$" {
                let tex = buf.join("\n");
                out.push((n, format!(
                    "<div class=\"math-block\" data-tex=\"{}\"></div>",
                    percent_encode(&escape_html(&tex))
                )));
                math_block = None;
            } else {
                buf.push(line.to_string());
            }
            continue;
        }
        if fence.is_none() && trimmed == "$$" {
            math_block = Some(Vec::new());
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let sign = trimmed.chars().next().unwrap_or('`');
            let count = trimmed.chars().take_while(|c| *c == sign).count();
            match fence {
                None => fence = Some((sign, count)),
                // Only the same sign, as many times, ends it.
                Some((s, n)) if s == sign && count >= n && trimmed[count..].trim().is_empty() => fence = None,
                _ => {}
            }
            out.push((n, line.to_string()));
            continue;
        }
        if fence.is_some() {
            out.push((n, line.to_string()));
            continue;
        }
        out.push((n, transform_inline_line(line, &mut in_comment)));
    }
    // Unterminated $$ block degrades to literal lines.
    if let Some(buf) = math_block {
        let from = md.lines().count() - buf.len();
        out.push((from - 1, "$$".to_string()));
        out.extend(buf.into_iter().enumerate().map(|(i, line)| (from + i, line)));
    }
    out
}

fn transform_inline_line(line: &str, in_comment: &mut bool) -> String {
    let mut result = String::with_capacity(line.len() + 16);
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_backtick = false;
    let mut in_mark = false;
    let mut math: Option<(bool, String)> = None; // (block, buffer)
    while i < chars.len() {
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if let Some((block, buf)) = &mut math {
            // Collect math until the closing delimiter.
            if (*block && two == "$$") || (!*block && chars[i] == '$') {
                let tag = if *block { "div class=\"math-block\"" } else { "span class=\"math-inline\"" };
                let close = if *block { "div" } else { "span" };
                result.push_str(&format!(
                    "<{} data-tex=\"{}\"></{}>",
                    tag,
                    percent_encode(&escape_html(buf)),
                    close
                ));
                i += if *block { 2 } else { 1 };
                math = None;
            } else {
                buf.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if *in_comment {
            if two == "%%" {
                *in_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if chars[i] == '`' {
            in_backtick = !in_backtick;
            result.push('`');
            i += 1;
            continue;
        }
        if in_backtick {
            result.push(chars[i]);
            i += 1;
            continue;
        }
        match two.as_str() {
            // Addresses are left as they are: embedded pictures can end in "==".
            "](" => {
                let end = chars[i..].iter().position(|c| *c == ')' || c.is_whitespace()).map_or(chars.len(), |n| i + n);
                result.extend(&chars[i..end]);
                i = end;
            }
            "%%" => {
                *in_comment = true;
                i += 2;
            }
            "==" => {
                result.push_str(if in_mark { "</mark>" } else { "<mark>" });
                in_mark = !in_mark;
                i += 2;
            }
            "$$" => {
                math = Some((true, String::new()));
                i += 2;
            }
            _ if chars[i] == '$'
                && i + 1 < chars.len()
                && !chars[i + 1].is_whitespace()
                && chars[i + 1] != '$' =>
            {
                math = Some((false, String::new()));
                i += 1;
            }
            _ if chars[i] == '#'
                && (i == 0 || chars[i - 1].is_whitespace())
                && i + 1 < chars.len()
                && (chars[i + 1].is_alphanumeric() || chars[i + 1] == '_') =>
            {
                // Inline #tag → clickable anchor (headings have '# ' and never match).
                let mut j = i + 1;
                while j < chars.len()
                    && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '-' | '/'))
                {
                    j += 1;
                }
                let tag: String = chars[i + 1..j].iter().collect();
                result.push_str(&format!("[#{}](hashtag:{})", tag, percent_encode(&tag)));
                i = j;
            }
            _ => {
                result.push(chars[i]);
                i += 1;
            }
        }
    }
    // Unterminated constructs degrade gracefully to literal text.
    if let Some((block, buf)) = math {
        result.push_str(if block { "$$" } else { "$" });
        result.push_str(&buf);
    }
    if in_mark {
        result.push_str("</mark>");
    }
    result
}

// ---- Callouts ----

fn render_callouts(md: &str, opts: &RenderOpts, depth: usize) -> String {
    let callouts = callout::parse_callouts(md);
    if callouts.is_empty() {
        return md.to_string();
    }
    let lines: Vec<&str> = md.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut skip_until = 0usize; // 1-indexed line after the current callout
    let mut idx = 0usize;
    for (n, line) in lines.iter().enumerate() {
        let lineno = n + 1;
        if lineno < skip_until {
            continue;
        }
        if idx < callouts.len() && callouts[idx].line == lineno {
            let c = &callouts[idx];
            idx += 1;
            skip_until = lineno + 1 + c.body.lines().count();
            let title = c.title.clone().unwrap_or_else(|| {
                let mut k = c.kind.clone();
                if let Some(f) = k.get_mut(0..1) {
                    f.make_ascii_uppercase();
                }
                k
            });
            let body_html = render_note(&c.body, opts, depth + 1);
            let inner = format!(
                "<div class=\"callout-title\">{}</div><div class=\"callout-body\">{}</div>",
                escape_html(&title),
                body_html
            );
            let html = match c.fold {
                Some(f) => format!(
                    "<details class=\"callout callout-{}\"{}><summary>{}</summary><div class=\"callout-body\">{}</div></details>",
                    escape_html(&c.kind),
                    if f == '+' { " open" } else { "" },
                    escape_html(&title),
                    body_html
                ),
                None => format!(
                    "<div class=\"callout callout-{}\">{}</div>",
                    escape_html(&c.kind),
                    inner
                ),
            };
            out.push(String::new());
            out.push(html);
            out.push(String::new());
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

// ---- Wikilink embeds & links ----

fn resolve_media(target: &str, opts: &RenderOpts) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = [
        opts.file_dir.map(|d| d.join(target)),
        opts.vault_root.map(|r| r.join(target)),
    ]
    .into_iter()
    .flatten()
    .collect();
    for c in &candidates {
        if c.is_file() {
            return Some(c.clone());
        }
    }
    // Obsidian-style shortest-path lookup anywhere in the vault by filename.
    let root = opts.vault_root?;
    let name = Path::new(target).file_name()?.to_string_lossy().to_lowercase();
    let mut found: Vec<PathBuf> = Vec::new();
    walk_for_file(root, &name, &mut found, 0);
    found.sort_by_key(|p| p.components().count());
    found.into_iter().next()
}

fn walk_for_file(dir: &Path, name: &str, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 || out.len() > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let fname = e.file_name().to_string_lossy().to_lowercase();
        if fname.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk_for_file(&p, name, out, depth + 1);
        } else if fname == name {
            out.push(p);
        }
    }
}

fn note_section(body: &str, heading: Option<&str>) -> String {
    let Some(h) = heading else { return body.to_string() };
    let mut out = Vec::new();
    let mut level = 0usize;
    let mut collecting = false;
    for line in body.lines() {
        if let Some(stripped) = line.strip_prefix('#') {
            let l = 1 + stripped.len() - stripped.trim_start_matches('#').len();
            let title = stripped.trim_start_matches('#').trim();
            if collecting && l <= level {
                break;
            }
            if !collecting && title.eq_ignore_ascii_case(h.trim()) {
                collecting = true;
                level = l;
                out.push(line.to_string());
                continue;
            }
        }
        if collecting {
            out.push(line.to_string());
        }
    }
    if out.is_empty() { body.to_string() } else { out.join("\n") }
}

/// Expand `![[...]]` embeds: images/PDF/audio/video become media tags
/// (resolved to absolute paths, inlined later), note embeds transclude the
/// target's rendered body. Non-embed wikilinks become `wikilink:` anchors.
fn expand_wikilinks(md: &str, opts: &RenderOpts, depth: usize) -> String {
    // Not in code blocks: "[[x]]" is a shape in Mermaid and a test in shells.
    let mut out = String::with_capacity(md.len());
    let mut text = String::new();
    let mut fence: Option<String> = None;
    for line in md.split_inclusive('\n') {
        let start = line.trim_start_matches([' ', '\t', '>']);
        let marks: String = start.chars().take_while(|c| *c == '`' || *c == '~').collect();
        let is_fence = marks.len() >= 3 && marks.chars().all(|c| marks.starts_with(c));
        match &fence {
            None if is_fence && !start[marks.len()..].contains('`') => {
                out.push_str(&expand_links_in_text(&std::mem::take(&mut text), opts, depth));
                out.push_str(line);
                fence = Some(marks);
            }
            None => text.push_str(line),
            Some(open) => {
                out.push_str(line);
                if is_fence && marks.starts_with(open.as_str()) && start[marks.len()..].trim().is_empty() {
                    fence = None;
                }
            }
        }
    }
    out.push_str(&expand_links_in_text(&text, opts, depth));
    out
}

fn expand_links_in_text(md: &str, opts: &RenderOpts, depth: usize) -> String {
    let mut out = md.to_string();
    for link in wikilink::parse_wikilinks(md) {
        let replacement = if link.embed {
            embed_html(&link, opts, depth)
        } else {
            anchor_markdown(&link)
        };
        out = out.replace(&link.raw, &replacement);
    }
    out
}

fn anchor_markdown(link: &wikilink::WikiLink) -> String {
    let mut label = link.alias.clone().unwrap_or_else(|| link.target.clone());
    if link.alias.is_none() {
        if let Some(h) = &link.heading {
            label = format!("{} › {}", label, h);
        }
    }
    let href = format!(
        "wikilink:{}{}",
        percent_encode(&link.target),
        link.heading.as_ref().map(|h| format!("#{}", percent_encode(h))).unwrap_or_default(),
    );
    format!("[{}]({})", label, href)
}

fn embed_html(link: &wikilink::WikiLink, opts: &RenderOpts, depth: usize) -> String {
    let ext = Path::new(&link.target)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    let media = |tag: &str| -> Option<String> {
        let path = resolve_media(&link.target, opts)?;
        let src = escape_html(&path.to_string_lossy());
        Some(match tag {
            "img" => format!("<img src=\"{}\" alt=\"{}\">", src, escape_html(&link.target)),
            "audio" => format!("<audio controls src=\"{}\"></audio>", src),
            "video" => format!("<video controls src=\"{}\"></video>", src),
            "pdf" => format!(
                "<embed class=\"pdf-embed\" type=\"application/pdf\" src=\"{}\">",
                src
            ),
            _ => unreachable!(),
        })
    };
    let rendered = if IMAGE_EXTS.contains(&ext.as_str()) {
        media("img")
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        media("audio")
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        media("video")
    } else if ext == "pdf" {
        media("pdf")
    } else if crate::diagrams::is_diagram_name(&link.target) {
        embed_diagram(link, opts)
    } else if depth < MAX_EMBED_DEPTH {
        transclude_note(link, opts, depth)
    } else {
        None
    };
    match rendered {
        // Blank lines make pulldown treat the tag as a raw HTML block.
        Some(html) => format!("\n\n{}\n\n", html),
        None => anchor_markdown(link),
    }
}

/// A diagram file; notes may name Excalidraw drawings without their ".md".
fn embed_diagram(link: &wikilink::WikiLink, opts: &RenderOpts) -> Option<String> {
    let path = resolve_media(&link.target, opts).or_else(|| resolve_media(&format!("{}.md", link.target), opts))?;
    let kind = crate::diagrams::kind_of_file(&path)?;
    let source = if crate::diagrams::is_model(kind) { String::new() } else { std::fs::read_to_string(&path).ok()? };
    Some(crate::diagrams::file_placeholder(kind, &path, &source))
}

fn transclude_note(link: &wikilink::WikiLink, opts: &RenderOpts, depth: usize) -> Option<String> {
    let root = opts.vault_root?;
    let idx = vault::get_index(root).ok()?;
    let rel = match vault::resolve_target(&idx, &link.target, None) {
        vault::Resolution::Resolved(r) => r,
        vault::Resolution::Ambiguous(mut c) => {
            c.sort_by_key(|p| p.len());
            c.into_iter().next()?
        }
        vault::Resolution::Broken => return None,
    };
    let abs = root.join(&rel);
    let content = std::fs::read_to_string(&abs).ok()?;
    if let Some(kind) = crate::diagrams::kind_of_file(&abs) {
        return Some(crate::diagrams::file_placeholder(kind, &abs, &content));
    }
    let (_, body) = to_markdown_mcp::obsidian::frontmatter::split(&content);
    let section = note_section(body, link.heading.as_deref());
    let inner_opts = RenderOpts { file_dir: abs.parent(), vault_root: Some(root) };
    // These tasks are in another file than the one shown.
    let inner = render_note(&section, &inner_opts, depth + 1).replace(TASK, "<input type=\"checkbox\" disabled");
    let title = link.heading.as_ref().map(|h| format!("{} › {}", link.target, h)).unwrap_or_else(|| link.target.clone());
    Some(format!(
        "<div class=\"transclusion\"><div class=\"trans-title\"><a href=\"wikilink:{}\">{}</a></div><div class=\"trans-body\">{}</div></div>",
        percent_encode(&link.target),
        escape_html(&title),
        inner
    ))
}

// ---- Markdown → HTML with highlighted code ----

pub fn highlight_code(code: &str, lang: &str) -> String {
    let syntax = syntax::syntax_for_token(lang).unwrap_or_else(syntax::plain_text);
    format!("<pre class=\"code\"><code>{}</code></pre>", syntax::highlight(code, syntax))
}

const MARKDOWN: Options = Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS).union(Options::ENABLE_FOOTNOTES);

/// A task's box. It can only be clicked where its note is shown and can be
/// changed (see `enable_tasks`).
const TASK: &str = "<input type=\"checkbox\" class=\"task\" disabled";

fn enable_tasks(html: String) -> String {
    html.replace(TASK, TASK.trim_end_matches(" disabled"))
}

/// The note with its nth task ticked, or not any more. The tasks are those
/// that are rendered as such: not the examples in code, for instance.
pub fn flip_task(note: &str, index: usize) -> Option<String> {
    let body = to_markdown_mcp::obsidian::frontmatter::split(note).1;
    let start = note.len() - body.len();
    let lines = inline_syntax_lines(body);
    let text = lines.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n");
    let (_, range) = Parser::new_ext(&text, MARKDOWN).into_offset_iter().filter(|(e, _)| matches!(e, Event::TaskListMarker(_))).nth(index)?;
    // A formula of several lines is one item of `lines`, with line breaks in it.
    let mut end = 0;
    let line = lines.iter().find(|(_, line)| {
        end += line.len() + 1;
        end > range.start
    })?.0;
    let from = start + body.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
    let mark = from + ["[ ]", "[x]", "[X]"].iter().filter_map(|m| note[from..].lines().next()?.find(m)).min()? + 1;
    let state = if note[mark..].starts_with(' ') { "x" } else { " " };
    Some(format!("{}{state}{}", &note[..mark], &note[mark + 1..]))
}

fn md_to_html(md: &str) -> String {
    let parser = Parser::new_ext(md, MARKDOWN);

    let mut out = String::with_capacity(md.len() * 2);
    let mut events: Vec<Event> = Vec::new();
    let mut code_lang: Option<String> = None;
    let mut code_buf = String::new();
    for event in parser {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                code_lang = Some(match kind {
                    CodeBlockKind::Fenced(l) => l.to_string(),
                    CodeBlockKind::Indented => String::new(),
                });
                code_buf.clear();
            }
            Event::Text(t) if code_lang.is_some() => code_buf.push_str(&t),
            Event::End(TagEnd::CodeBlock) => {
                let lang = code_lang.take().unwrap_or_default();
                let lang = lang.split_whitespace().next().unwrap_or("");
                let html = if let Some(kind) = crate::diagrams::kind_of_language(lang) {
                    crate::diagrams::placeholder(kind, &code_buf)
                } else if lang == "query" {
                    format!("<div class=\"query-embed\" data-query=\"{}\"></div>", escape_html(code_buf.trim()))
                } else if lang == "math" {
                    format!("<div class=\"math-block\" data-tex=\"{}\"></div>", percent_encode(&escape_html(code_buf.trim())))
                } else {
                    highlight_code(&code_buf, lang)
                };
                events.push(Event::Html(html.into()));
            }
            Event::TaskListMarker(done) => events.push(Event::InlineHtml(format!("{TASK}{}>\n", if done { " checked" } else { "" }).into())),
            e => {
                if code_lang.is_none() {
                    events.push(e);
                }
            }
        }
    }
    html::push_html(&mut out, events.into_iter());
    out
}

// ---- Local media inlining ----

/// Rewrite `src="..."` attributes on media tags: local paths become data:
/// URLs so the webview can display them.
fn inline_local_media(html: &str, opts: &RenderOpts) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(pos) = rest.find("src=\"") {
        let (before, after) = rest.split_at(pos + 5);
        out.push_str(before);
        let Some(end) = after.find('"') else {
            rest = after;
            break;
        };
        let src = &after[..end];
        out.push_str(&resolve_src(src, opts));
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn resolve_src(src: &str, opts: &RenderOpts) -> String {
    if src.starts_with("data:")
        || src.starts_with("http://")
        || src.starts_with("https://")
        || src.starts_with("wikilink:")
    {
        return src.to_string();
    }
    // HTML-unescape the minimal set that can appear in a path attribute.
    let raw = src.replace("&amp;", "&").replace("&quot;", "\"");
    let raw = raw.split('#').next().unwrap_or(&raw);
    let path = PathBuf::from(raw);
    let resolved = if path.is_absolute() {
        path.is_file().then_some(path)
    } else {
        resolve_media(raw, opts)
    };
    let Some(path) = resolved else { return src.to_string() };
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    let cap = if IMAGE_EXTS.contains(&ext.as_str()) { MAX_IMAGE_BYTES } else { MAX_MEDIA_BYTES };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX);
    if size > cap {
        return src.to_string();
    }
    if IMAGE_EXTS.contains(&ext.as_str()) {
        return match pictures::load(&path, &ext) {
            Ok(p) => format!("data:{};base64,{}", p.mime, base64_encode(&p.bytes)),
            Err(_) => src.to_string(),
        };
    }
    match std::fs::read(&path) {
        Ok(bytes) => format!("data:{};base64,{}", mime_for_ext(&ext), base64_encode(&bytes)),
        Err(_) => src.to_string(),
    }
}

// ---- Block splitting (live editor) ----

/// Split source into editable blocks, losslessly: concatenating the returned
/// strings reproduces the input byte-for-byte. A block is a run of non-blank
/// lines (fences, frontmatter, and $$ math kept whole) plus its trailing
/// blank lines.
pub fn split_blocks(src: &str) -> Vec<String> {
    // Split keeping line endings so reassembly is exact.
    let mut lines: Vec<&str> = Vec::new();
    let mut rest = src;
    while !rest.is_empty() {
        match rest.find('\n') {
            Some(i) => {
                lines.push(&rest[..=i]);
                rest = &rest[i + 1..];
            }
            None => {
                lines.push(rest);
                rest = "";
            }
        }
    }
    let is_blank = |l: &str| l.trim().is_empty();
    let mut blocks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    let mut in_content = false; // current holds non-blank content
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if is_blank(line) {
            if in_content || !blocks.is_empty() || !current.is_empty() {
                current.push_str(line);
            } else {
                current.push_str(line); // leading blanks form their own prefix block
            }
            i += 1;
            // A blank after content closes the block once the blank run ends.
            if in_content {
                while i < lines.len() && is_blank(lines[i]) {
                    current.push_str(lines[i]);
                    i += 1;
                }
                blocks.push(std::mem::take(&mut current));
                in_content = false;
            }
            continue;
        }
        // Frontmatter at the very start: keep whole.
        if i == 0 && trimmed.trim_end() == "---" {
            current.push_str(line);
            i += 1;
            while i < lines.len() {
                current.push_str(lines[i]);
                let end = lines[i].trim().trim_end() == "---";
                i += 1;
                if end {
                    break;
                }
            }
            in_content = true;
            continue;
        }
        // Fenced code and $$ math: keep whole until the closing marker.
        let fence = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else if trimmed.trim_end() == "$$" {
            Some("$$")
        } else {
            None
        };
        if let Some(marker) = fence {
            current.push_str(line);
            i += 1;
            while i < lines.len() {
                current.push_str(lines[i]);
                let t = lines[i].trim_start();
                let closes = if marker == "$$" {
                    t.trim_end() == "$$"
                } else {
                    t.starts_with(marker)
                };
                i += 1;
                if closes {
                    break;
                }
            }
            in_content = true;
            continue;
        }
        current.push_str(line);
        in_content = true;
        i += 1;
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    blocks
}

// ---- Entry point ----

/// A page in wikitext, with the pictures that are in its folder or the vault.
pub fn render_wiki(source: &str, title: &str, opts: &RenderOpts) -> String {
    crate::wikitext::to_html(source, title, &|name| {
        let path = [name.to_string(), name.replace(' ', "_"), name.replace('_', " ")].iter().find_map(|n| resolve_media(n, opts))?;
        let ext = path.extension()?.to_string_lossy().to_lowercase();
        IMAGE_EXTS.contains(&ext.as_str()).then(|| resolve_src(&path.to_string_lossy(), opts)).filter(|src| src.starts_with("data:"))
    })
}

/// The text of a file that a LaTeX document names. Only from its folder or the
/// vault: a document from elsewhere must not show other files as its own.
fn latex_part(name: &str, opts: &RenderOpts) -> Option<String> {
    let dir = opts.file_dir?;
    let path = dir.join(name).canonicalize().ok()?;
    let inside = [Some(dir), opts.vault_root].into_iter().flatten().filter_map(|d| d.canonicalize().ok()).any(|d| path.starts_with(d));
    if !inside || !path.is_file() || path.metadata().ok()?.len() > 8 << 20 { return None; }
    Some(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned())
}

/// A LaTeX document or a bibliography as a page; None if it has only definitions.
pub fn render_latex(source: &str, path: &Path, opts: &RenderOpts) -> Option<String> {
    let picture = |name: &str| {
        let path = resolve_media(name, opts)?;
        let ext = path.extension()?.to_string_lossy().to_lowercase();
        IMAGE_EXTS.contains(&ext.as_str()).then(|| resolve_src(&path.to_string_lossy(), opts)).filter(|src| src.starts_with("data:"))
    };
    let files = crate::latex::Files { picture: &picture, text: &|name| latex_part(name, opts) };
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib")) { return Some(crate::latex::bibliography_to_html(source, &files)); }
    crate::latex::to_html(source, &files)
}

/// A DocLang document as a page, with its pictures and its written text.
pub fn render_doclang(source: &str, path: &Path, opts: &RenderOpts) -> Result<crate::doclang::Page, String> {
    crate::doclang::to_html(source, path, &|name| Some(resolve_src(&resolve_media(name, opts)?.to_string_lossy(), opts)).filter(|src| src.starts_with("data:image/") || src.starts_with("data:audio/")))
}

pub fn latex_references(source: &str, opts: &RenderOpts) -> Vec<(String, String)> {
    let named = |mark: &str| source.split(mark).skip(1).filter_map(|r| r.split_once('{')?.1.split_once('}')).flat_map(|(n, _)| n.split(',')).map(|n| n.trim().trim_end_matches(".bib")).collect::<Vec<_>>();
    let mut files = named("\\bibliography");
    files.extend(named("\\addbibresource"));
    let mut seen = std::collections::HashSet::new();
    files.iter().filter(|f| seen.insert(f.to_string())).filter_map(|f| latex_part(&format!("{f}.bib"), opts)).flat_map(|t| crate::bibtex::parse(&t).entries)
        .map(|e| { let title = e.get("title").unwrap_or_default().replace(['{', '}'], ""); (e.key, title) }).take(5000).collect()
}

/// Full pipeline: Obsidian inline syntax → callouts → wikilinks/embeds →
/// Markdown → HTML with highlighted code → local media inlined.
pub fn render_note(md: &str, opts: &RenderOpts, depth: usize) -> String {
    let md = apply_inline_syntax(md);
    let md = render_callouts(&md, opts, depth);
    let md = if opts.vault_root.is_some() {
        expand_wikilinks(&md, opts, depth)
    } else {
        md
    };
    let html = md_to_html(&md);
    inline_local_media(&html, opts)
}

/// A whole note. Its properties are not Markdown: rendered as such, the last
/// one would be a heading, because of the "---" below it.
pub fn render_document(md: &str, opts: &RenderOpts) -> String {
    match to_markdown_mcp::obsidian::frontmatter::split(md) {
        (Some(yaml), body) => format!(
            "<pre class=\"properties\">{}</pre>\n{}",
            crate::syntax::escape_html(yaml.trim()),
            enable_tasks(render_note(body, opts, 0))
        ),
        _ => enable_tasks(render_note(md, opts, 0)),
    }
}

// ---- Per-block render cache (live editor: unchanged sibling blocks reuse
// their rendered HTML instead of re-running the full pipeline) ----

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

static RENDER_CACHE: once_cell::sync::Lazy<Mutex<(std::collections::HashMap<u64, String>, u64)>> =
    once_cell::sync::Lazy::new(|| Mutex::new((std::collections::HashMap::new(), 0)));

#[cfg_attr(not(test), allow(dead_code))]
pub fn render_cache_clear() {
    let mut c = RENDER_CACHE.lock().unwrap();
    c.0.clear();
    c.1 = 0;
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn render_cache_stats() -> (u64, usize) {
    let c = RENDER_CACHE.lock().unwrap();
    (c.1, c.0.len())
}

/// Render a single block's markdown, memoized by content hash. Used by the
/// live editor to avoid re-rendering blocks that haven't changed.
pub fn render_block_cached(text: &str, opts: &RenderOpts) -> String {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    opts.vault_root.map(|p| p.to_path_buf()).hash(&mut h);
    opts.file_dir.map(|p| p.to_path_buf()).hash(&mut h);
    let key = h.finish();
    {
        let mut c = RENDER_CACHE.lock().unwrap();
        if let Some(html) = c.0.get(&key).cloned() {
            c.1 += 1;
            return html;
        }
    }
    let html = enable_tasks(render_note(text, opts, 0));
    let mut c = RENDER_CACHE.lock().unwrap();
    if c.0.len() > 4096 {
        c.0.clear(); // crude bound; blocks are small
    }
    c.0.insert(key, html.clone());
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_that_is_clicked_is_the_task_that_changes() {
        let note = "---\na: b\n---\n```\n- [ ] code\n```\n\n%% - [ ] hidden %%\n\n$$\nx\ny\n$$\n\n1. [ ] one\r\n2. [x] two [ ]\n\n> [!note] T\n> - [ ] three\n\n> - [X] four\n\n* a\n  + [ ] five\n- [/] no task\n";
        let html = render_document(note, &RenderOpts::PLAIN);
        assert_eq!(html.matches("class=\"task\">").count() + html.matches("class=\"task\" checked>").count(), 5, "{html}");
        assert!(!html.contains("disabled"));
        for (i, (was, is)) in [("1. [ ] one\r\n", "1. [x] one\r\n"), ("2. [x] two [ ]", "2. [ ] two [ ]"), ("> - [ ] three", "> - [x] three"), ("> - [X] four", "> - [ ] four"), ("+ [ ] five", "+ [x] five")].iter().enumerate() {
            assert_eq!(flip_task(note, i).unwrap(), note.replace(was, is));
        }
        assert_eq!(flip_task(note, 5), None);
        // Elsewhere, as in a canvas, they cannot be clicked.
        assert!(render_note("- [ ] a", &RenderOpts::PLAIN, 0).contains("disabled"));
    }

    #[test]
    fn highlights_comments_marks_and_math() {
        let html = render_note(
            "keep ==this== and %%not this%% plus $x^2$\n\n```rust\nfn main() {}\n```",
            &RenderOpts::PLAIN,
            0,
        );
        assert!(html.contains("<mark>this</mark>"));
        assert!(!html.contains("not this"));
        assert!(html.contains("math-inline"));
        assert!(html.contains("data-tex=\"x^2\""));
        // Code is class-highlighted, not plain.
        assert!(html.contains("<pre class=\"code\">"), "html: {}", html);
        assert!(html.contains("class=\"source rust\"") || html.contains("keyword"), "html: {}", html);
        // Inline syntax must not fire inside fences.
        let html = render_note("```\n==literal== $a$\n```", &RenderOpts::PLAIN, 0);
        assert!(html.contains("==literal== $a$"));
        let html = render_note("````\n```\n==literal==\n````\n==mark==", &RenderOpts::PLAIN, 0);
        assert!(html.contains("==literal==") && html.contains("<mark>mark</mark>"), "{html}");
        let html = render_note("==![a](data:image/png;base64,aGk==)== [b](https://e.com/?a==b)", &RenderOpts::PLAIN, 0);
        assert!(html.contains("base64,aGk==\"") && html.contains("?a==b") && html.matches("<mark>").count() == 1, "{html}");
    }

    #[test]
    fn inline_tags_become_clickable_but_headings_do_not() {
        let html = render_note("# Heading\n\nAbout #project/alpha here.", &RenderOpts::PLAIN, 0);
        assert!(html.contains("href=\"hashtag:project/alpha\""), "html: {}", html);
        assert!(html.contains("<h1>Heading</h1>"), "html: {}", html);
    }

    #[test]
    fn github_math_fences_and_subroutine_shapes_are_kept() {
        let html = render_note("```math\n\\sqrt{3} < 50%\n```", &RenderOpts::PLAIN, 0);
        assert!(html.contains("<div class=\"math-block\" data-tex=\"\\sqrt{3}%20&lt;%2050%25\">"), "{html}");
        // In a vault, "[[x]]" is a link, but not inside a diagram.
        let dir = tempfile::tempdir().unwrap();
        let opts = RenderOpts { file_dir: None, vault_root: Some(dir.path()) };
        let html = render_note("[[Sub]]\n\n```mermaid\ngraph TD; A[[Sub]]-->B;\n```\n\n[[Last]]", &opts, 0);
        assert!(html.contains("A[[Sub]]--&gt;B") && html.contains("wikilink:Sub") && html.contains("wikilink:Last"), "{html}");
    }

    #[test]
    fn diagram_files_are_embedded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.d2"), "a -> b\n\nb -> c").unwrap();
        let opts = RenderOpts { file_dir: Some(dir.path()), vault_root: Some(dir.path()) };
        let html = render_note("![[a.d2]]\n\nafter", &opts, 0);
        assert!(html.contains("data-diagram=\"d2\"") && html.contains("a -&gt; b\n\nb -&gt; c</pre>") && html.contains("<p>after"), "{html}");
    }

    #[test]
    fn mermaid_fences_become_diagrams() {
        let html = render_note("```mermaid\ngraph TD; A-->B;\n```", &RenderOpts::PLAIN, 0);
        assert!(html.contains("<pre class=\"diagram\" data-diagram=\"mermaid\">"));
        assert!(html.contains("A--&gt;B"));
    }

    #[test]
    fn callouts_render_styled_and_folded() {
        let md = "> [!note] Heads up\n> Body line\n\n> [!tip]- Folded\n> Hidden";
        let html = render_note(md, &RenderOpts::PLAIN, 0);
        assert!(html.contains("callout callout-note"));
        assert!(html.contains("Heads up"));
        assert!(html.contains("<details class=\"callout callout-tip\">"));
        assert!(html.contains("<summary>Folded</summary>"));
    }

    fn vault() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mini_vault")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn image_embeds_inline_as_data_urls() {
        let root = vault();
        let opts = RenderOpts { file_dir: Some(&root), vault_root: Some(&root) };
        let html = render_note("![[pixel.png]]", &opts, 0);
        assert!(html.contains("data:image/png;base64,"), "html: {}", html);
        // Standard markdown relative image inlines too.
        let html = render_note("![alt](attachments/pixel.png)", &opts, 0);
        assert!(html.contains("data:image/png;base64,"), "html: {}", html);
        // Missing image degrades to the original src.
        let html = render_note("![alt](nope.png)", &opts, 0);
        assert!(html.contains("nope.png"));
    }

    #[test]
    fn tiff_images_render_as_png() {
        let dir = tempfile::tempdir().unwrap();
        let opts = RenderOpts { file_dir: Some(dir.path()), vault_root: Some(dir.path()) };
        for name in ["sample.tiff", "sample.tif"] {
            image::RgbImage::new(2, 2).save_with_format(dir.path().join(name), image::ImageFormat::Tiff).unwrap();
            let html = render_note(&format!("![[{name}]]"), &opts, 0);
            assert!(html.contains("data:image/png;base64,"), "{html}");
        }
    }

    #[test]
    fn note_embeds_transclude_inline() {
        let root = vault();
        let opts = RenderOpts { file_dir: Some(&root), vault_root: Some(&root) };
        let html = render_note("Intro\n\n![[Note B]]\n", &opts, 0);
        assert!(html.contains("class=\"transclusion\""), "html: {}", html);
        assert!(html.contains("trans-title"));
        // Non-embed wikilinks stay anchors.
        let html = render_note("See [[Note B|second]]", &opts, 0);
        assert!(html.contains("href=\"wikilink:Note%20B\""));
    }

    #[test]
    fn render_block_cache_hits() {
        render_cache_clear();
        let opts = RenderOpts { file_dir: None, vault_root: None };
        let html1 = render_block_cached("**hi**", &opts);
        let (hits0, _) = render_cache_stats();
        let html2 = render_block_cached("**hi**", &opts);
        let (hits1, _) = render_cache_stats();
        assert_eq!(html1, html2);
        assert_eq!(hits1, hits0 + 1);
    }

    #[test]
    fn multiline_math_blocks_render() {
        let html = render_note("before\n\n$$\n\\int_0^1 x\n$$\n\nafter", &RenderOpts::PLAIN, 0);
        assert!(html.contains("math-block"), "html: {}", html);
        assert!(html.contains("int_0^1"), "html: {}", html);
    }

    #[test]
    fn split_blocks_is_lossless_everywhere() {
        // Synthetic edge cases.
        let cases = [
            "",
            "no trailing newline",
            "\n\nleading blanks\n",
            "---\ntitle: x\n---\nbody\n\npara two\n",
            "a\n\n```rust\ncode\n\nwith blank\n```\n\nb\n",
            "$$\nx^2\n$$\n",
            "unclosed fence\n```\nnever ends\n",
            "one\n\n\n\nmany blanks\n\n",
        ];
        for c in cases {
            assert_eq!(split_blocks(c).concat(), c, "case: {:?}", c);
        }
        // Every fixture note round-trips byte-exactly.
        let vault = vault();
        for entry in std::fs::read_dir(&vault).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let src = std::fs::read_to_string(&p).unwrap();
            assert_eq!(split_blocks(&src).concat(), src, "file: {}", p.display());
            // And blocks are usefully granular, not one giant block.
            if src.lines().count() > 10 {
                assert!(split_blocks(&src).len() > 2, "file: {}", p.display());
            }
        }
    }

    #[test]
    fn syntax_css_covers_both_themes() {
        let css = syntax_css();
        assert!(css.contains(":root[data-theme=\"light\"] ."));
        assert!(css.contains(":root[data-theme=\"sepia\"] ."));
        assert!(css.contains(":root[data-theme=\"dark\"] ."));
        assert!(css.contains(":root[data-theme=\"system\"] ."));
        // Light rules must never apply unscoped — their deep JSON selectors
        // would outrank any dark-theme selector by specificity.
        assert!(!css.contains("\n:root ."));
    }
}
