//! Syntax highlighting shared by notes, the code viewer and the editor.

use once_cell::sync::Lazy;
use std::path::Path;
use crate::extra_syntaxes::EXTRA;
use syntect::html::{line_tokens_to_classed_spans, ClassStyle};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Larger files, and single lines of minified code, are shown without colors:
/// highlighting them would block for seconds.
const MAX_HIGHLIGHT_BYTES: usize = 512 * 1024;
const MAX_HIGHLIGHT_LINE: usize = 5_000;

/// syntect's defaults lack common languages (TypeScript, TOML, Dockerfile,
/// Kotlin, PowerShell, ...); two-face bundles them.
pub static SYNTAXES: Lazy<SyntaxSet> = Lazy::new(two_face::syntax::extra_newlines);

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Highlight as class-based spans (colors come from `syntax_css`, so code
/// follows the app theme). The text content equals `code` exactly.
pub fn highlight(code: &str, syntax: Syntax) -> String {
    if code.len() > MAX_HIGHLIGHT_BYTES {
        return escape_html(code);
    }
    let mut state = ParseState::new(syntax.1);
    let mut scopes = ScopeStack::new();
    let (mut out, mut open) = (String::with_capacity(code.len() * 2), 0);
    for line in LinesWithEndings::from(code) {
        if line.len() > MAX_HIGHLIGHT_LINE {
            out += &escape_html(line);
            continue;
        }
        let Ok(ops) = state.parse_line(line, syntax.0) else { return escape_html(code) };
        let Ok((html, change)) = line_tokens_to_classed_spans(line, ops.as_slice(), ClassStyle::Spaced, &mut scopes) else { return escape_html(code) };
        out += &html;
        open += change;
    }
    out + &"</span>".repeat(open.max(0) as usize)
}

/// A syntax, with the set it belongs to.
pub type Syntax = (&'static SyntaxSet, &'static SyntaxReference);

/// By extension or name, such as the language of a code block.
pub fn syntax_for_token(token: &str) -> Option<Syntax> {
    // Types that are written as another one.
    let token = match token.to_ascii_lowercase().as_str() {
        "jsonld" | "jsonl" | "ndjson" | "webmanifest" | "har" | "json5" | "jsonc" => "json",
        "zsh-theme" => "zsh",
        _ => token,
    };
    let set: &'static SyntaxSet = &SYNTAXES;
    set.find_syntax_by_token(token).map(|s| (set, s)).or_else(|| {
        let set: &'static SyntaxSet = &EXTRA;
        set.find_syntax_by_token(token).map(|s| (set, s))
    })
}

pub fn plain_text() -> Syntax {
    (&SYNTAXES, SYNTAXES.find_syntax_plain_text())
}

/// Best syntax for a file: extension, file name (Dockerfile, Makefile),
/// detected language, then first line (shebang).
pub fn syntax_for_file(path: &Path, language: &str, code: &str) -> Syntax {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    [ext, name, language]
        .into_iter()
        .filter(|token| !token.is_empty())
        .find_map(syntax_for_token)
        .or_else(|| SYNTAXES.find_syntax_by_first_line(code.lines().next().unwrap_or_default()).map(|s| (&*SYNTAXES, s)))
        .unwrap_or_else(plain_text)
}
