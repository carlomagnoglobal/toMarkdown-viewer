//! Syntax highlighting shared by notes, the code viewer and the editor.

use once_cell::sync::Lazy;
use std::path::Path;
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Larger or minified code is shown without colors: highlighting it would
/// block for seconds.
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
pub fn highlight(code: &str, syntax: &SyntaxReference) -> String {
    if code.len() > MAX_HIGHLIGHT_BYTES || code.lines().any(|l| l.len() > MAX_HIGHLIGHT_LINE) {
        return escape_html(code);
    }
    let mut gen = ClassedHTMLGenerator::new_with_class_style(syntax, &SYNTAXES, ClassStyle::Spaced);
    for line in LinesWithEndings::from(code) {
        if gen.parse_html_for_line_which_includes_newline(line).is_err() {
            return escape_html(code);
        }
    }
    gen.finalize()
}

/// Best syntax for a file: extension, file name (Dockerfile, Makefile),
/// detected language, then first line (shebang).
pub fn syntax_for_file(path: &Path, language: &str, code: &str) -> &'static SyntaxReference {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    [ext, name, language]
        .into_iter()
        .filter(|token| !token.is_empty())
        .find_map(|token| SYNTAXES.find_syntax_by_token(token))
        .or_else(|| SYNTAXES.find_syntax_by_first_line(code.lines().next().unwrap_or_default()))
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text())
}
