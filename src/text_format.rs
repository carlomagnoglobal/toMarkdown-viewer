//! What a .txt file holds: Markdown, wikitext, a table, or just text. Only
//! clear signs count, as plain text is never wrong.

use once_cell::sync::Lazy;
use fancy_regex::Regex;
use std::path::Path;

/// As much of the file as is looked at.
const HEAD: u64 = 64 << 10;

/// "markdown", "wiki", "tex" or "csv"; None for plain text.
pub fn of_file(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    if !crate::file_types::looks_like_text(&head) { return None; }
    if head.len() as u64 == HEAD { head.truncate(head.iter().rposition(|b| *b == b'\n')?); }
    guess(&crate::file_types::decode_text(head).0)
}

pub fn guess(text: &str) -> Option<&'static str> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if is_packed_code(&text) { return None; }
    if LATEX.is_match(&text).unwrap_or(false) { return Some("tex"); }
    if separator(&text).is_some() { return Some("csv"); }
    let (body, fenced) = without_fences(&text);
    let score = |signs: &[(Regex, u32)]| signs.iter().filter(|(r, _)| r.is_match(&body).unwrap_or(false)).map(|(_, n)| n).sum::<u32>();
    let (markdown, wiki) = (score(&MARKDOWN) + if fenced { 2 } else { 0 }, score(&WIKI));
    match markdown.cmp(&wiki) {
        std::cmp::Ordering::Greater if markdown >= 3 => Some("markdown"),
        std::cmp::Ordering::Less if wiki >= 3 => Some("wiki"),
        _ => None,
    }
}

/// Scripts of web pages, saved as text: very long lines with few spaces.
fn is_packed_code(text: &str) -> bool {
    text.lines().any(|l| l.len() > 1000 && l.bytes().filter(|b| *b == b' ').count() * 12 < l.len())
}

fn signs(list: &[(&str, u32)]) -> Vec<(Regex, u32)> { list.iter().map(|(r, n)| (Regex::new(r).unwrap(), *n)).collect() }

// Three points are needed, so one sign alone is seldom enough.
static MARKDOWN: Lazy<Vec<(Regex, u32)>> = Lazy::new(|| signs(&[
    (r"\A---\n(?:[\w-]+:.*\n|[ \t]+.*\n|- .*\n)+---\n", 3),
    // A heading has an empty line around it; a comment of a program often not.
    (r"(?m)(?:\A|\n\n)#{1,6} \S.*\n\n", 1),
    (r"(?m)(?:\A|\n\n)#{2,6} \S.*$", 1),
    (r"(?m)^\|?[ \t]*:?-{3,}:?[ \t]*\|[ \t:|-]*$", 3),
    (r"\[[^\]\n]+\]\((?:https?://|[\w./#-])[^)\s]*\)", 2),
    (r"(?<![\w*])\*\*[^\s*][^*\n]*\*\*(?![\w*])", 2),
    (r"(?m)^[ \t]*[-*+] \[[ xX]\] ", 2),
    (r"(?m)^[-*+] \S.*\n[-*+] \S", 1),
    (r"(?<!`)`[^`\n]+`(?!`)", 1),
]));
// After comments only: other texts can have an example of it.
static LATEX: Lazy<Regex> = Lazy::new(|| Regex::new(r"\A(?:\s*(?:%.*)?\n)*\s*\\(?:documentclass|documentstyle|begin\{document\})").unwrap());
static WIKI: Lazy<Vec<(Regex, u32)>> = Lazy::new(|| signs(&[
    (r"(?i)\A\s*#redirec\w* ?\[\[", 3),
    (r"(?m)^\{\|.*\n(?:.*\n)*?\|\}", 3),
    (r"(?m)^(={2,6})[^=\n].*[^=\n]\1[ \t]*$", 1),
    (r"(?<!')'''[^'\n]+'''(?!')", 2),
    (r"(?i)\[\[(?:category|categoría|file|image|archivo|imagen):", 2),
    (r"\[\[[^\[\]\n]+\]\]", 1),
    (r"(?i)<ref[ >/]|<references", 2),
    (r"\{\{[^{}\n|]+\n?\|", 1),
    (r"\[https?://\S+ [^\]\n]+\]", 1),
]));

/// The text outside of ``` blocks, and whether there were any.
fn without_fences(text: &str) -> (String, bool) {
    let (mut out, mut inside, mut any) = (String::with_capacity(text.len()), false, false);
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") { any |= inside; inside = !inside; } else if !inside { out.push_str(line); }
    }
    (out, any)
}

/// What separates the columns, if every line has the same number of them.
pub fn separator(text: &str) -> Option<u8> {
    [b'\t', b';', b','].into_iter().find(|&mark| {
        let mut reader = csv::ReaderBuilder::new().delimiter(mark).has_headers(false).flexible(true).from_reader(text.as_bytes());
        let rows: Vec<csv::StringRecord> = reader.records().take(200).map_while(Result::ok).collect();
        let Some(width) = rows.first().map(|r| r.len()) else { return false };
        // Two lines with a comma in each can be a sentence.
        if width < 2 || rows.len() < if mark == b'\t' { 2 } else { 3 } || rows.iter().any(|r| r.len() != width) { return false; }
        // The first line names the columns; indented text has nothing there.
        if rows[0].iter().any(|c| c.trim().is_empty() || c.len() > 80) { return false; }
        let cells = || rows.iter().flat_map(|r| r.iter());
        let spaced = cells().filter(|c| c.starts_with(' ')).count();
        let long = cells().filter(|c| c.split_whitespace().count() > 12).count();
        mark == b'\t' || (long * 10 < rows.len() * width && (spaced == 0 || width > 2) && (width > 2 || cells().all(|c| c.split_whitespace().count() < 6)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_a_text_file_holds() {
        for (text, kind) in [
            ("# Title\n\nSome **bold** text.\n", Some("markdown")),
            ("---\ntitle: x\n---\ntext\n", Some("markdown")),
            ("Intro\n\n| a | b |\n|---|---|\n| 1 | 2 |\n", Some("markdown")),
            ("# Plan\n\n- [ ] one\n- [x] two\n", Some("markdown")),
            ("# A\n\n```\n'''x''' [[Category:a]]\n== b ==\n```\n", Some("markdown")),
            ("'''Sample''' is\n\n== Part ==\n* a\n", Some("wiki")),
            ("{| class=\"wikitable\"\n|-\n| a || b\n|}\n", Some("wiki")),
            ("#REDIRECT [[Other]]", Some("wiki")),
            ("name,age\nAna,3\nLuis,4\n", Some("csv")),
            ("name\tage\r\nAna\t3\r\n", Some("csv")),
            ("a;b;c\n1;\"x;y\";3\n4;;6\n", Some("csv")),
            ("% a comment\n\n\\documentclass[a4paper]{article}\n\\begin{document}\n", Some("tex")),
            ("Write \\documentclass{article} first.", None),
            // Plain text.
            ("", None),
            ("Dear all,\nThank you, and goodbye.\nYours,\n", None),
            ("Yes, I will\nNo, I will not go there\nWell, that is all\n", None),
            ("\tindented\n\ttext\n", None),
            ("# comment\nkey = value\n# another\nother = 1\n", None),
            ("- milk\n- bread\n", None),
            ("def f():\n    '''Text.'''\n    return a[1](2)\n", None),
            ("=====\nTitle\n=====\nText * with ** signs\n", None),
            ("one line", None),
            (&format!("# a\n\n**b**\n\n{}", "var a=b[c](d);".repeat(90)), None),
        ] {
            assert_eq!(guess(text), kind, "{text:?}");
        }
    }

    /// For looking at real files: TXT_FOLDER=… cargo test real_files -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_files() {
        fn visit(dir: &Path) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let (path, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
                if name.starts_with('.') || name == "node_modules" { continue; }
                if path.is_dir() { visit(&path); } else if name.ends_with(".txt") { println!("{:?} {}", of_file(&path), path.display()); }
            }
        }
        visit(Path::new(&std::env::var("TXT_FOLDER").unwrap()));
    }
}
