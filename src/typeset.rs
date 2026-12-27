//! LaTeX to PDF, with the TeX that is installed.

use crate::books::{installed, run, WorkDir};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Problem { pub file: String, pub line: usize, pub text: String }

/// What the last run of each document reported.
static PROBLEMS: Mutex<Option<HashMap<PathBuf, Vec<Problem>>>> = Mutex::new(None);

pub fn problems(path: &Path) -> Vec<Problem> {
    PROBLEMS.lock().unwrap().as_ref().and_then(|all| all.get(path).cloned()).unwrap_or_default()
}

fn tool(name: &str) -> Option<PathBuf> { installed(&[name, &format!("{name}.exe"), &format!("/Library/TeX/texbin/{name}")]) }

/// "% !TEX root = main.tex" and the like, in the first lines.
fn magic(source: &str, key: &str) -> Option<String> {
    source.lines().take(20).filter_map(|l| l.trim().strip_prefix('%')).find_map(|l| {
        let l = l.trim().strip_prefix("!T")?.get(2..)?.trim_start();
        let (name, value) = l.split_once('=')?;
        name.trim().eq_ignore_ascii_case(key).then(|| value.trim().to_string())
    })
}

fn without_comments(source: &str) -> String {
    source.lines().map(|l| {
        let end = l.char_indices().find(|(i, c)| *c == '%' && l[..*i].chars().rev().take_while(|c| *c == '\\').count() % 2 == 0).map_or(l.len(), |(i, _)| i);
        &l[..end]
    }).collect::<Vec<_>>().join("\n")
}

/// The programs that can typeset it, the best first.
fn engines(source: &str) -> Vec<&'static str> {
    let asked = magic(source, "program").or_else(|| magic(source, "TS-program")).unwrap_or_default().to_lowercase();
    let text = without_comments(source);
    if !text.contains("\\documentclass") && !text.contains("\\documentstyle") { return vec!["pdftex"]; }
    let has = |names: &[&str]| names.iter().any(|n| text.contains(n));
    // LuaLaTeX last where there is a choice: its documents can hold programs.
    if asked.contains("lua") || has(&["\\directlua", "{luacode}", "{luatexja", "\\usepackage{luacode"]) { vec!["lualatex"] }
    else if asked.contains("xe") || has(&["{fontspec}", "{unicode-math}", "{polyglossia}", "{xeCJK}", "\\setmainfont"]) { vec!["xelatex", "lualatex"] }
    else { vec!["pdflatex", "xelatex", "lualatex"] }
}

const INSTALL: &str = "on Ubuntu: sudo apt install texlive-latex-recommended texlive-latex-extra texlive-fonts-recommended cm-super";

/// The Ubuntu package with a missing file.
fn package_of(file: &str) -> &'static str {
    let name = file.rsplit_once('.').map_or(file, |(n, _)| n);
    match name {
        "tikz" | "pgf" | "pgfplots" | "tikz-cd" | "circuitikz" => "texlive-pictures",
        "siunitx" | "algorithm" | "algorithmic" | "algorithm2e" | "algpseudocode" | "physics" | "mhchem" => "texlive-science",
        "biblatex" => "texlive-bibtex-extra biber",
        "IEEEtran" | "elsarticle" | "revtex4-2" | "acmart" | "llncs" => "texlive-publishers",
        "xcolor" | "booktabs" | "listings" | "beamer" | "fontspec" | "caption" | "subcaption" | "microtype" | "geometry" | "fancyvrb" | "parskip" | "ulem" | "mathtools" | "setspace" | "cleveref@" | "scrartcl" | "scrreprt" | "scrbook" | "memoir" | "float@" | "unicode-math" => "texlive-latex-recommended",
        "spanish" => "texlive-lang-spanish",
        "french" => "texlive-lang-french",
        "ngerman" | "german" => "texlive-lang-german",
        "portuguese" | "brazil" => "texlive-lang-portuguese",
        "italian" => "texlive-lang-italian",
        _ => "texlive-latex-extra",
    }
}

/// The mistakes in a log written with -file-line-error.
fn mistakes(log: &str) -> Vec<Problem> {
    let mut found: Vec<Problem> = Vec::new();
    let lines: Vec<&str> = log.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let (file, number, text) = if let Some(text) = line.strip_prefix("! ") { ("", 0, text) } else {
            // "./main.tex:12: Undefined control sequence." The log cuts lines at 79 signs.
            let Some((file, number, text)) = line.char_indices().filter(|(_, c)| *c == ':').find_map(|(at, _)| {
                let (number, text) = line[at + 1..].split_once(": ")?;
                Some((&line[..at], number.parse::<usize>().ok()?, text))
            }) else { continue };
            if file.is_empty() || !file.contains('.') { continue; }
            (file, number, text)
        };
        let mut text = text.trim().trim_start_matches("LaTeX Error: ").to_string();
        if text.starts_with("==>") || text.contains("Emergency stop") && !found.is_empty() { continue; }
        // The name of an unknown command is at the end of the next line but one.
        if text.starts_with("Undefined control sequence") {
            if let Some(name) = lines.get(i + 1).and_then(|l| l.rfind('\\').map(|at| l[at..].trim())) { text = format!("Unknown command {name}"); }
        }
        if let Some(name) = text.split_once("File `").and_then(|(_, r)| r.split_once("' not found")).map(|(n, _)| n.to_string()) {
            if [".sty", ".cls", ".ldf", ".def"].iter().any(|e| name.ends_with(e)) {
                text = format!("This document needs {name}, which is not installed (on Ubuntu: sudo apt install {})", package_of(&name));
            }
        } else if let Some(language) = text.split_once("Unknown option '").and_then(|(_, r)| r.split_once('\'')).map(|(n, _)| n).filter(|_| text.contains("babel")) {
            text = format!("The language {language} is not installed (on Ubuntu: sudo apt install {})", package_of(language));
        }
        let problem = Problem { file: file.trim_start_matches("./").into(), line: number, text };
        if !found.contains(&problem) { found.push(problem); }
        if found.len() >= 100 { break; }
    }
    found
}

/// A complaint in the log of BibTeX or of Biber.
fn bibliography_mistake(line: &str) -> Option<String> {
    if let Some(text) = line.strip_prefix("Warning--") { return Some(text.into()); }
    if line.starts_with("I couldn't open") { return Some(line.into()); }
    // "[85] Utils.pm:468> ERROR - Cannot find 'refs.bib'!"
    let text = line.split_once("> WARN - ").or_else(|| line.split_once("> ERROR - "))?.1;
    // Biber names its own copy of the .bib file, which means nothing to the reader.
    Some(match text.split_once("BibTeX subsystem: ").and_then(|(_, rest)| rest.split_once(", line ")) {
        Some((_, rest)) => format!("a .bib file, line {rest}"),
        None => text.into(),
    })
}

pub fn latex_to_pdf(opened: &Path) -> Result<Vec<u8>, String> {
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| e.to_string());
    let (mut path, mut source) = (opened.to_path_buf(), read(opened)?);
    if let Some(root) = magic(&source, "root") {
        path = opened.parent().unwrap_or(Path::new(".")).join(root);
        source = read(&path).map_err(|_| format!("LaTeX: the main document {} was not found", path.display()))?;
    }
    let text = without_comments(&source);
    if !text.contains("\\documentclass") && !text.contains("\\documentstyle") && !text.contains("\\bye") {
        return Err("LaTeX: this is a part of a document, so it has no PDF of its own. To see it, open the main document, or name it in the first line: % !TEX root = main.tex".into());
    }
    let names = engines(&source);
    let engine = names.iter().find_map(|n| tool(n)).ok_or_else(|| format!("Showing this document as PDF needs {} ({}), which is not installed",
        names[0], match names[0] { "lualatex" => "on Ubuntu: sudo apt install texlive-luatex", "xelatex" => "on Ubuntu: sudo apt install texlive-xetex", _ => INSTALL }))?;
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let folder = std::fs::canonicalize(folder).map_err(|e| e.to_string())?;
    let work = WorkDir::new()?;
    // TeX writes a file for each \include, in a folder of the same name.
    for part in text.split("\\include{").skip(1).filter_map(|p| p.split_once('}')) {
        let part = Path::new(part.0.trim());
        if let Some(parent) = part.parent().filter(|p| p.components().all(|c| matches!(c, std::path::Component::Normal(_)))) { let _ = std::fs::create_dir_all(work.0.join(parent)); }
    }
    let end = Instant::now() + Duration::from_secs(150);
    let left = || end.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
    // The bibliography programs work in the other folder.
    let separator = if cfg!(windows) { ";" } else { ":" };
    let search = format!("{}{separator}", folder.display());
    let log_of = |ext: &str| std::fs::read(work.0.join(format!("document.{ext}"))).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut notes = Vec::new();
    for pass in 0..5 {
        let mut command = Command::new(&engine);
        command.current_dir(&folder)
            .args(["-no-shell-escape", "-interaction=nonstopmode", "-file-line-error", "-jobname=document"])
            .arg(format!("-output-directory={}", work.0.display()))
            .env("max_print_line", "1000")
            .arg(path.file_name().unwrap_or_default());
        run(&mut command, left()).map_err(|_| "LaTeX: typesetting took too long and was stopped".to_string())?;
        if !work.0.join("document.pdf").is_file() { break; }
        let mut again = pass == 0 && (log_of("aux").contains("\\@writefile") || log_of("aux").contains("\\newlabel"));
        if pass == 0 {
            let mut helper = |name: &str, arg: &str| {
                let Some(program) = tool(name) else { notes.push(Problem { file: String::new(), line: 0, text: format!("The bibliography or index needs {name}, which is not installed (on Ubuntu: sudo apt install {})", if name == "biber" { "biber" } else { "texlive-binaries" }) }); return };
                let mut command = Command::new(program);
                command.current_dir(&work.0).arg(arg).env("BIBINPUTS", &search).env("BSTINPUTS", &search);
                let _ = run(&mut command, left());
            };
            if work.0.join("document.bcf").is_file() { helper("biber", "document"); again = true; }
            else if log_of("aux").contains("\\bibdata") { helper("bibtex", "document"); again = true; }
            if std::fs::metadata(work.0.join("document.idx")).is_ok_and(|m| m.len() > 0) { helper("makeindex", "document.idx"); again = true; }
        }
        let log = log_of("log");
        // The bibliography is read in the second run, and its numbers in the third.
        if !(again || log.contains("Rerun to get") || log.contains("Rerun LaTeX") || log.contains("There were undefined citations") && pass < 2 && work.0.join("document.bbl").is_file()) { break; }
    }
    let mut found = mistakes(&log_of("log"));
    for line in log_of("blg").lines() {
        if let Some(text) = bibliography_mistake(line) { notes.push(Problem { file: String::new(), line: 0, text: format!("Bibliography: {text}") }); }
    }
    found.append(&mut notes);
    // Parts are named as seen from the main document.
    for p in &mut found { if !p.file.is_empty() { p.file = folder.join(&p.file).to_string_lossy().into_owned(); } }
    let reason = found.first().map(|p| if p.line > 0 { format!("line {}{}: {}", p.line, if Path::new(&p.file).file_name() == path.file_name() { String::new() } else { format!(" of {}", Path::new(&p.file).file_name().unwrap_or_default().to_string_lossy()) }, p.text) } else { p.text.clone() });
    let mut all = PROBLEMS.lock().unwrap();
    let all = all.get_or_insert_with(HashMap::new);
    if all.len() > 50 { all.clear(); }
    all.insert(opened.to_path_buf(), found);
    // Documents with mistakes still give a PDF, only with some parts missing.
    std::fs::read(work.0.join("document.pdf")).map_err(|_| format!("LaTeX: {}", reason.unwrap_or("the document has no pages".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices() {
        assert_eq!(engines("\\documentclass{article}")[0], "pdflatex");
        assert_eq!(engines("\\documentclass{article}\n\\usepackage{fontspec}")[0], "xelatex");
        assert_eq!(engines("\\documentclass{article}\n%\\usepackage{fontspec}")[0], "pdflatex");
        assert_eq!(engines("% !TeX program = lualatex\n\\documentclass{article}"), ["lualatex"]);
        assert_eq!(engines("Hello \\bye"), ["pdftex"]);
        assert_eq!(magic("% !TEX root = ../main.tex\n", "root").as_deref(), Some("../main.tex"));
        assert_eq!(magic("% é!", "root"), None);
    }

    #[test]
    fn bibliography() {
        assert_eq!(bibliography_mistake("Warning--empty year in knuth").as_deref(), Some("empty year in knuth"));
        assert_eq!(bibliography_mistake("[95] Utils.pm:468> ERROR - Cannot find 'no.bib'!").as_deref(), Some("Cannot find 'no.bib'!"));
        assert_eq!(bibliography_mistake("[85] Utils.pm:468> ERROR - BibTeX subsystem: /tmp/x/a.utf8, line 2, syntax error").as_deref(), Some("a .bib file, line 2, syntax error"));
        assert_eq!(bibliography_mistake("[98] Biber.pm:134> INFO - WARNINGS: 1"), None);
    }

    #[test]
    fn errors() {
        let log = "(./a.tex\n./a.tex:4: Undefined control sequence.\nl.4 Text \\foo\n             more\n./a.tex:7: LaTeX Error: File `tikz.sty' not found.\nOverfull \\hbox at lines 3--4\n! Emergency stop.\n12:30: no\n";
        let found = mistakes(log);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0], Problem { file: "a.tex".into(), line: 4, text: "Unknown command \\foo".into() });
        assert!(found[1].text.contains("texlive-pictures"));
    }
}
