//! Moves files and folders to another folder of the vault, and renames them.
//!
//! Everything is planned and checked before anything changes: the items and
//! the folder must be inside the vault, nothing is replaced, and the links
//! that the move would break are known. If a step fails, the earlier ones are
//! taken back. The last move can be undone.

use crate::vault_search::code_ranges;
use crate::EXCLUDED_DIRS;
use fancy_regex::{Captures, Regex};
use once_cell::sync::Lazy;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Serialize, Debug, Default, Clone)]
pub struct Report {
    /// Old and new path, as the frontend writes them.
    pub moved: Vec<(String, String)>,
    /// Links updated, and the notes they are in.
    links: usize,
    notes: usize,
    /// Notes whose links should change but could not.
    skipped: Vec<String>,
}

#[derive(Debug)]
struct Edit {
    from: PathBuf,
    to: PathBuf,
    old: Vec<u8>,
    new: Vec<u8>,
}

#[derive(Debug)]
struct Plan {
    root: PathBuf,
    moves: Vec<(PathBuf, PathBuf)>,
    edits: Vec<Edit>,
    folder: PathBuf,
    report: Report,
}

/// The last move, for `undo`.
static LAST: Mutex<Option<Plan>> = Mutex::new(None);

// ---- Checks ----

fn hidden(name: &str) -> bool { name.starts_with('.') || EXCLUDED_DIRS.contains(&name) }

/// The folder with this path in the vault. It may not exist yet if `create`.
fn check_folder(root: &Path, folder: &str, create: bool) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for name in folder.split('/').filter(|n| !n.is_empty()) {
        if name == ".." || hidden(name) || name.contains(['\\', '\0']) || name.trim() != name {
            return Err(format!("“{name}” cannot be used as a folder here"));
        }
        path.push(name);
    }
    let mut existing = path.as_path();
    while std::fs::symlink_metadata(existing).is_err() {
        existing = existing.parent().ok_or("The folder is not in the vault")?;
    }
    if existing != path && !create { return Err(format!("The folder “{folder}” does not exist")); }
    // Links are followed here, so they cannot lead out of the vault.
    let real = existing.canonicalize().map_err(|e| format!("The folder “{folder}” cannot be opened: {e}"))?;
    if !real.starts_with(root) { return Err(format!("“{folder}” leads to a place outside the vault")); }
    if !real.is_dir() { return Err(format!("“{folder}” is not a folder")); }
    Ok(real.join(path.strip_prefix(existing).unwrap_or(Path::new(""))))
}

/// An item's real path: links in its folder's path are followed, but if it is
/// a link itself, the link is meant. `stays`: it keeps its folder.
fn check_item(root: &Path, item: &str, stays: bool) -> Result<PathBuf, String> {
    let path = Path::new(item);
    let shown = path.file_name().ok_or("The whole vault cannot be moved or renamed")?.to_string_lossy().into_owned();
    if path.components().any(|c| c == Component::ParentDir) { return Err(format!("“{item}” is not a path in the vault")); }
    let meta = std::fs::symlink_metadata(path).map_err(|_| format!("“{shown}” does not exist any more"))?;
    let parent = path.parent().and_then(|p| p.canonicalize().ok()).ok_or_else(|| format!("“{shown}” cannot be opened"))?;
    let real = parent.join(path.file_name().unwrap());
    if real == root || root.starts_with(&real) { return Err("The whole vault cannot be moved or renamed".into()); }
    let Ok(rel) = real.strip_prefix(root) else { return Err(format!("“{shown}” is outside the vault")) };
    if rel.components().any(|c| hidden(&c.as_os_str().to_string_lossy())) {
        return Err(format!("“{shown}” belongs to an app's own files and is protected"));
    }
    if !stays && meta.is_symlink() && std::fs::read_link(&real).is_ok_and(|t| t.is_relative()) {
        return Err(format!("“{shown}” is a link that would stop working in another folder"));
    }
    Ok(real)
}

// ---- Links ----

/// Which file a link's text means, by Obsidian's rules.
struct Names {
    paths: HashMap<String, String>,
    names: HashMap<String, Vec<String>>,
}

fn folder_of(rel: &str) -> &str { rel.rsplit_once('/').map_or("", |(f, _)| f) }
fn is_note(rel: &str) -> bool {
    let rel = rel.to_lowercase();
    rel.ends_with(".md") || rel.ends_with(".markdown")
}

impl Names {
    fn new<'a>(files: impl Iterator<Item = &'a String>) -> Self {
        let mut all = Names { paths: HashMap::new(), names: HashMap::new() };
        for rel in files {
            let lower = rel.to_lowercase();
            all.names.entry(lower.rsplit('/').next().unwrap_or(&lower).to_string()).or_default().push(rel.clone());
            all.paths.insert(lower, rel.clone());
        }
        all
    }
    fn find(&self, target: &str, from: &str) -> Option<&str> {
        let target = target.to_lowercase();
        // A note's extension may be left out.
        [format!("{target}.md"), target.clone(), format!("{target}.markdown")].iter().find_map(|t| self.find_file(t, from))
    }
    /// Whether the text is the whole path, or only a name. Obsidian also
    /// accepts the end of a path; this app does not.
    fn is_whole(&self, target: &str) -> bool {
        let target = target.to_lowercase();
        !target.contains('/') || [".md", "", ".markdown"].iter().any(|e| self.paths.contains_key(&format!("{target}{e}")))
    }
    fn find_file(&self, target: &str, from: &str) -> Option<&str> {
        let same = folder_of(from);
        if target.contains('/') {
            let near = join_rel(same, target);
            if !target.starts_with('.') {
                if let Some(p) = self.paths.get(target.trim_start_matches('/')) { return Some(p); }
            }
            if let Some(p) = near.and_then(|n| self.paths.get(&n.to_lowercase())) { return Some(p); }
        }
        let end = format!("/{}", target.trim_start_matches('/'));
        let named = self.names.get(target.rsplit('/').next()?)?.iter().filter(|p| !target.contains('/') || p.to_lowercase().ends_with(&end));
        named.min_by_key(|p| (folder_of(p) != same, p.matches('/').count(), p.len(), p.as_str())).map(String::as_str)
    }
}

/// `folder` / `path` without "." and "..". Nothing if it leaves the vault.
fn join_rel(folder: &str, path: &str) -> Option<String> {
    let mut out: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => { out.pop()?; }
            p => out.push(p),
        }
    }
    Some(out.join("/"))
}

pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => { out.pop(); }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// How to get from a folder to a file, with "/".
fn relative(folder: &Path, to: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (folder.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts = vec!["..".to_string(); a.len() - same];
    parts.extend(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

struct Links<'a> {
    root: &'a Path,
    moves: &'a [(PathBuf, PathBuf)],
    before: Names,
    after: Names,
    /// Files and folders of the vault.
    known: HashSet<PathBuf>,
}

static WIKILINK: Lazy<Regex> = Lazy::new(|| Regex::new(r"!?\[\[([^\[\]|#^\\\n]+)[^\[\]\n]*\]\]").unwrap());
static LINK: Lazy<Regex> = Lazy::new(|| Regex::new(
    r#"(?m)\]\([ \t]*(?:<([^<>\n]*)>|([^\s()<>]+(?:\([^\s()]*\)[^\s()]*)*))|^ {0,3}\[[^\]\n]+\]:[ \t]*(?:<([^<>\n]*)>|(\S+))|<[A-Za-z][^<>]*?\s(?:src|href)\s*=\s*(?:"([^"\n]*)"|'([^'\n]*)')"#).unwrap());
static SCHEME: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:[A-Za-z][A-Za-z0-9+.\-]*:|//|#|\?)").unwrap());
static CANVAS_FILE: Lazy<Regex> = Lazy::new(|| Regex::new(r#""(file|text)"\s*:\s*("(?:[^"\\]|\\.)*")"#).unwrap());

#[derive(Default)]
struct Changes { edits: Vec<(Range<usize>, String)>, impossible: bool }

impl Changes {
    fn apply(mut self, text: &str) -> Option<(String, usize)> {
        if self.edits.is_empty() { return None; }
        self.edits.sort_by_key(|e| e.0.start);
        let (mut out, mut at, mut count) = (String::with_capacity(text.len() + 64), 0, 0);
        for (range, new) in self.edits {
            if range.start < at { continue; }
            out.push_str(&text[at..range.start]);
            out.push_str(&new);
            at = range.end;
            count += 1;
        }
        out.push_str(&text[at..]);
        Some((out, count))
    }
}

impl Links<'_> {
    fn moved(&self, path: &Path) -> PathBuf {
        self.moves.iter().find_map(|(a, b)| path.strip_prefix(a).ok().map(|rest| if rest.as_os_str().is_empty() { b.clone() } else { b.join(rest) }))
            .unwrap_or_else(|| path.to_path_buf())
    }
    fn moved_rel(&self, rel: &str) -> String {
        self.moved(&self.root.join(rel)).strip_prefix(self.root).map_or_else(|_| rel.to_string(), slashes)
    }
    fn exists(&self, path: &Path) -> bool { self.known.contains(path) || std::fs::symlink_metadata(path).is_ok() }

    /// The changes in a note's text so that its links lead to the same files.
    fn in_note(&self, text: &str, rel: &str) -> Changes {
        let mut changes = Changes::default();
        let to = self.moved_rel(rel);
        for m in WIKILINK.captures_iter(text).flatten() {
            let target = m.get(1).unwrap();
            let name = target.as_str().trim();
            if name.is_empty() || SCHEME.is_match(name).unwrap_or(true) { continue; }
            let Some(file) = self.before.find(name, rel) else { continue };
            let wanted = self.moved_rel(file);
            if self.after.find(name, &to) == Some(wanted.as_str()) && (self.after.is_whole(name) || !self.before.is_whole(name)) { continue; }
            let extension = is_note(name) || !is_note(&wanted);
            let full = if extension { wanted.as_str() } else { wanted.rsplit_once('.').map_or(wanted.as_str(), |(stem, _)| stem) };
            let short = full.rsplit('/').next().unwrap_or(full);
            let fits = |t: &&str| self.after.find(t, &to) == Some(wanted.as_str());
            let new = [short, full].into_iter().skip(name.contains('/') as usize).find(fits);
            match new.filter(|n| !n.contains(['[', ']', '|', '#', '^', '\\', '"'])) {
                Some(new) => changes.edits.push((target.range(), new.to_string())),
                None => changes.impossible = true,
            }
        }
        for m in LINK.captures_iter(text).flatten() { self.link(&m, rel, &to, &mut changes); }
        if !changes.edits.is_empty() || changes.impossible {
            let code = code_ranges(text);
            let before = changes.edits.len();
            changes.edits.retain(|(r, _)| !code.iter().any(|c| c.start <= r.start && r.end <= c.end));
            if before > 0 && changes.edits.is_empty() { changes.impossible = false; }
        }
        changes
    }

    /// `[text](path)`, `[name]: path`, `<img src="path">`
    fn link(&self, m: &Captures<'_, str>, rel: &str, to: &str, changes: &mut Changes) {
        let Some((group, found)) = (1..=6).find_map(|i| m.get(i).map(|f| (i, f))) else { return };
        let html = group >= 5;
        let source = if html { found.as_str().replace("&amp;", "&") } else { found.as_str().to_string() };
        if SCHEME.is_match(&source).unwrap_or(true) { return; }
        let (path, rest) = source.split_at(source.find(['#', '?']).unwrap_or(source.len()));
        let decoded = crate::percent_decode(path);
        if decoded.is_empty() || decoded.contains('\0') { return; }
        let folder = |rel: &str| self.root.join(folder_of(rel));

        // As the viewer looks for it: from the note, then from the vault.
        #[derive(PartialEq)]
        enum Kind { Relative, Vault, Absolute }
        let mut options = Vec::new();
        if let Some(inside) = decoded.strip_prefix('/') {
            if Path::new(&decoded).starts_with(self.root) { options.push((Kind::Absolute, normalize(Path::new(&decoded)))); }
            else { options.push((Kind::Vault, normalize(&self.root.join(inside)))); }
        } else {
            options.push((Kind::Relative, normalize(&folder(rel).join(&decoded))));
            options.push((Kind::Vault, normalize(&self.root.join(&decoded))));
        }
        let with_md = |p: &Path| PathBuf::from(format!("{}.md", p.display()));
        let Some((kind, target, short)) = options.into_iter().find_map(|(kind, p)| {
            if self.exists(&p) { Some((kind, p, false)) } else if self.exists(&with_md(&p)) { Some((kind, with_md(&p), true)) } else { None }
        }) else { return };

        let wanted = self.moved(&target);
        let now = if kind == Kind::Relative { normalize(&folder(to).join(&decoded)) } else { target.clone() };
        let now = if short && kind == Kind::Relative { with_md(&now) } else { now };
        if now == wanted { return; }
        let mut new = match kind {
            Kind::Relative => relative(&folder(to), &wanted),
            Kind::Absolute => wanted.to_string_lossy().replace('\\', "/"),
            Kind::Vault => wanted.strip_prefix(self.root).map(slashes).unwrap_or_default(),
        };
        if kind == Kind::Vault && decoded.starts_with('/') { new.insert(0, '/'); }
        if short { new.truncate(new.len() - 3); }
        if decoded.ends_with('/') { new.push('/'); }
        let in_brackets = matches!(group, 1 | 3);
        let mut written = String::new();
        for c in new.chars() {
            if matches!(c, '%' | '#' | '?' | '<' | '>' | '"' | '\'' | '\\') || c.is_control() || (!in_brackets && !html && matches!(c, ' ' | '(' | ')')) {
                written.push_str(&format!("%{:02X}", c as u32));
            } else if html && c == '&' {
                written.push_str("&amp;");
            } else {
                written.push(c);
            }
        }
        written.push_str(&if html { rest.replace('&', "&amp;") } else { rest.to_string() });
        changes.edits.push((found.range(), written));
    }

    fn in_canvas(&self, json: &str, rel: &str) -> Changes {
        let mut changes = Changes::default();
        for m in CANVAS_FILE.captures_iter(json).flatten() {
            let value = m.get(2).unwrap();
            let Ok(text) = serde_json::from_str::<String>(value.as_str()) else { continue };
            let new = if &m[1] == "file" {
                self.before.paths.get(&text.to_lowercase()).map(|f| (f, self.moved_rel(f))).filter(|(f, new)| *f != new).map(|(_, new)| new)
            } else {
                let card = self.in_note(&text, rel);
                changes.impossible |= card.impossible;
                card.apply(&text).map(|c| c.0)
            };
            if let Some(new) = new { changes.edits.push((value.range(), serde_json::to_string(&new).unwrap_or_default())); }
        }
        changes
    }
}

fn slashes(path: &Path) -> String { path.to_string_lossy().replace('\\', "/") }

// ---- The plan ----

fn plan(shown_root: &Path, items: &[String], folder: &str, create: bool) -> Result<Plan, String> {
    let root = shown_root.canonicalize().map_err(|_| "The vault cannot be opened")?;
    let target = check_folder(&root, folder, create)?;
    let mut sources = items.iter().map(|i| check_item(&root, i, false).map(|p| (p, i))).collect::<Result<Vec<_>, _>>()?;
    // What is inside a moved folder moves with it.
    sources.sort();
    sources.dedup_by(|b, a| b.0.starts_with(&a.0));
    for (from, _) in &sources {
        if target.starts_with(from) { return Err(format!("The folder “{}” cannot be moved into itself", name_of(from))); }
    }
    sources.retain(|(from, _)| from.parent() != Some(&target));
    if sources.is_empty() { return Err("Already in this folder".into()); }

    let (mut taken, mut names) = (Vec::new(), HashSet::new());
    let (mut moves, mut report) = (Vec::new(), Report::default());
    let shown_folder = folder.split('/').filter(|n| !n.is_empty()).fold(shown_root.to_path_buf(), |p, n| p.join(n));
    for (from, shown) in &sources {
        let name = name_of(from);
        let to = target.join(from.file_name().unwrap());
        if std::fs::symlink_metadata(&to).is_ok() || !names.insert(name.clone()) { taken.push(name.clone()); }
        report.moved.push((shown.to_string(), slashes(&shown_folder.join(from.file_name().unwrap()))));
        moves.push((from.clone(), to));
    }
    if !taken.is_empty() {
        let more = if taken.len() > 5 { format!(" and {} more", taken.len() - 5) } else { String::new() };
        let list = taken.iter().take(5).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ");
        return Err(format!("The folder already has {list}{more}. Nothing is replaced: rename it first."));
    }

    let mut plan = Plan { root, moves, edits: Vec::new(), folder: target, report };
    plan_links(&mut plan)?;
    Ok(plan)
}

/// `links`: also update the links in the vault's notes.
fn plan_rename(shown_root: &Path, item: &str, name: &str, links: bool) -> Result<Plan, String> {
    let root = shown_root.canonicalize().map_err(|_| "The folder cannot be opened")?;
    let from = check_item(&root, item, true)?;
    let name = name.trim();
    if name.is_empty() { return Err("The name is empty".into()); }
    let reserved: &[char] = if cfg!(windows) { &['/', '\\', '<', '>', ':', '"', '|', '?', '*'] } else { &['/', '\\'] };
    if let Some(c) = name.chars().find(|c| c.is_control() || reserved.contains(c)) {
        return Err(if c.is_control() { "A name cannot have line breaks or control characters".into() } else { format!("A name cannot have “{c}”") });
    }
    if hidden(name) || (cfg!(windows) && name.ends_with('.')) { return Err(format!("“{name}” cannot be used: the app hides files and folders with such names")); }
    if name == name_of(&from) { return Err("This is its name already".into()); }
    let to = from.with_file_name(name);
    if std::fs::symlink_metadata(&to).is_ok() && !only_case_differs(&from, &to) { return Err(format!("“{name}” already exists in this folder. Nothing is replaced.")); }
    let folder = from.parent().unwrap_or(&root).to_path_buf();
    let report = Report { moved: vec![(item.to_string(), slashes(&Path::new(item).with_file_name(name)))], ..Default::default() };
    let mut plan = Plan { root, moves: vec![(from, to)], edits: Vec::new(), folder, report };
    if links { plan_links(&mut plan)?; }
    Ok(plan)
}

/// Whether `to` is the same file as `from`, written with other capitals, on a
/// disk that does not tell them apart.
fn only_case_differs(from: &Path, to: &Path) -> bool {
    let (a, b) = (name_of(from), name_of(to));
    a != b && a.to_lowercase() == b.to_lowercase() && from.parent() == to.parent()
        && from.parent().and_then(|p| std::fs::read_dir(p).ok()).is_some_and(|mut all| !all.any(|e| e.is_ok_and(|e| e.file_name() == b.as_str())))
}

fn name_of(path: &Path) -> String { path.file_name().unwrap_or_default().to_string_lossy().into_owned() }

fn plan_links(plan: &mut Plan) -> Result<(), String> {
    let root = plan.root.clone();
    let (mut files, mut known) = (Vec::new(), HashSet::new());
    let shown = |e: &walkdir::DirEntry| e.depth() == 0 || !hidden(&e.file_name().to_string_lossy());
    for entry in walkdir::WalkDir::new(&root).into_iter().filter_entry(shown).flatten() {
        known.insert(entry.path().to_path_buf());
        if entry.path().is_file() {
            if let Ok(rel) = entry.path().strip_prefix(&root) { files.push((slashes(rel), entry.path_is_symlink())); }
        }
    }
    let mut links = Links { root: &root, moves: &plan.moves, before: Names::new(files.iter().map(|f| &f.0)), after: Names::new([].iter()), known };
    let after: Vec<String> = files.iter().map(|f| links.moved_rel(&f.0)).collect();
    links.after = Names::new(after.iter());

    let next = AtomicUsize::new(0);
    let work = || {
        let mut out = Vec::new();
        while let Some((rel, link)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let canvas = rel.to_lowercase().ends_with(".canvas");
            // The file a link leads to is in the list itself, or not in the vault.
            if *link || !(canvas || is_note(rel)) { continue; }
            let from = root.join(rel);
            let Ok(text) = std::fs::read(&from).map_err(|_| ()).and_then(|b| String::from_utf8(b).map_err(|_| ())) else { continue };
            let changes = if canvas { links.in_canvas(&text, rel) } else { links.in_note(&text, rel) };
            let impossible = changes.impossible;
            let changed = changes.apply(&text);
            let locked = changed.is_some() && std::fs::metadata(&from).map_or(true, |m| m.permissions().readonly());
            if impossible || locked { out.push((Err(rel.clone()), 0)); }
            if let (Some((new, count)), false) = (changed, locked) {
                out.push((Ok(Edit { to: links.moved(&from), from, old: text.into_bytes(), new: new.into_bytes() }), count));
            }
        }
        out
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let results = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        workers.into_iter().map(|w| w.join()).collect::<Result<Vec<_>, _>>()
    }).map_err(|_| "The links in the vault could not be read")?;
    for (result, count) in results.into_iter().flatten() {
        match result {
            Ok(edit) => { plan.edits.push(edit); plan.report.links += count; }
            Err(rel) => plan.report.skipped.push(rel),
        }
    }
    plan.edits.sort_by(|a, b| a.from.cmp(&b.from));
    plan.report.skipped.sort();
    plan.report.notes = plan.edits.len();
    Ok(())
}

// ---- Doing it ----

/// Rename, unless something has the new name.
fn rename_new(from: &Path, to: &Path) -> Result<(), String> {
    let explain = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("“{}” is already in that folder", name_of(to)),
        std::io::ErrorKind::CrossesDevices => format!("“{}” is on another disk than that folder", name_of(from)),
        std::io::ErrorKind::PermissionDenied => format!("There is no permission to move “{}”", name_of(from)),
        _ => format!("“{}”: {e}", name_of(from)),
    };
    if only_case_differs(from, to) { return std::fs::rename(from, to).map_err(explain); }
    // Checked by the system in the same step where it can, so that a file
    // that appears at this moment is safe too.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::{fs::{renameat_with, RenameFlags, CWD}, io::Errno};
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {} // not on this file system
            Err(e) => return Err(explain(e.into())),
        }
    }
    if std::fs::symlink_metadata(to).is_ok() { return Err(explain(std::io::ErrorKind::AlreadyExists.into())); }
    std::fs::rename(from, to).map_err(explain)
}

/// The file has its old or its new content, never a part of it.
fn write_whole(path: &Path, content: &[u8]) -> Result<(), String> {
    let tmp = path.with_file_name(format!(".{}.tomarkdown.tmp", name_of(path)));
    let write = || -> std::io::Result<()> {
        let permissions = std::fs::metadata(path)?.permissions();
        let _ = std::fs::remove_file(&tmp);
        let mut file = std::fs::File::options().write(true).create_new(true).open(&tmp)?;
        file.write_all(content)?;
        file.set_permissions(permissions)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("The links in “{}” could not be updated: {e}", name_of(path))
    })
}

/// All of it or nothing.
fn carry_out(moves: &[(PathBuf, PathBuf)], edits: &[Edit]) -> Result<(), String> {
    for edit in edits {
        if std::fs::read(&edit.from).ok().as_deref() != Some(&edit.old[..]) {
            return Err(format!("“{}” was just changed by another program. Try again.", name_of(&edit.from)));
        }
    }
    let (mut moved, mut written) = (0, 0);
    let result = moves.iter().try_for_each(|(from, to)| rename_new(from, to).map(|()| moved += 1))
        .and_then(|()| edits.iter().try_for_each(|e| write_whole(&e.to, &e.new).map(|()| written += 1)));
    let Err(error) = result else { return Ok(()) };
    let mut left = Vec::new();
    for e in edits[..written].iter().rev() { left.extend(write_whole(&e.to, &e.old).err()); }
    for (from, to) in moves[..moved].iter().rev() { left.extend(rename_new(to, from).err()); }
    if left.is_empty() { Err(format!("Nothing was changed. {error}")) } else { Err(format!("{error}. Not everything could be put back: {}", left.join("; "))) }
}

/// Copies of the notes that will change, outside the vault.
fn back_up(plan: &Plan, backups: &Path) -> Result<(), String> {
    let base = backups.join(format!("{}-move", chrono::Local::now().format("%Y%m%d-%H%M%S%3f")));
    for edit in &plan.edits {
        let copy = base.join(edit.from.strip_prefix(&plan.root).map_err(|e| e.to_string())?);
        let folder = copy.parent().unwrap_or(&base);
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&copy, &edit.old)).map_err(|e| format!("Nothing was changed. The notes could not be backed up first: {e}"))?;
    }
    Ok(())
}

/// The folders that do not exist yet, outermost first.
fn create_folders(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut missing: Vec<PathBuf> = folder.ancestors().take_while(|p| !p.exists()).map(Path::to_path_buf).collect();
    missing.reverse();
    for (i, path) in missing.iter().enumerate() {
        if let Err(e) = std::fs::create_dir(path) {
            remove_folders(&missing[..i]);
            return Err(format!("The folder “{}” could not be created: {e}", name_of(path)));
        }
    }
    Ok(missing)
}
/// Only if they are empty.
fn remove_folders(folders: &[PathBuf]) {
    for path in folders.iter().rev() { let _ = std::fs::remove_dir(path); }
}

/// Folders that the last move created.
static CREATED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// What a move would do. Changes nothing.
pub fn preview(root: &Path, items: &[String], folder: &str, create: bool) -> Result<Report, String> {
    plan(root, items, folder, create).map(|p| p.report)
}

pub fn move_items(root: &Path, items: &[String], folder: &str, create: bool, backups: &Path) -> Result<Report, String> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner()); // one move at a time
    let plan = plan(root, items, folder, create)?;
    back_up(&plan, backups)?;
    let created = create_folders(&plan.folder)?;
    if let Err(e) = carry_out(&plan.moves, &plan.edits) {
        remove_folders(&created);
        return Err(e);
    }
    let report = plan.report.clone();
    *CREATED.lock().unwrap_or_else(|e| e.into_inner()) = created;
    *last = Some(plan);
    Ok(report)
}

/// Give a file or folder another name in its folder.
pub fn rename(root: &Path, item: &str, name: &str, links: bool, backups: &Path) -> Result<Report, String> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let plan = plan_rename(root, item, name, links)?;
    back_up(&plan, backups)?;
    carry_out(&plan.moves, &plan.edits)?;
    let report = plan.report.clone();
    CREATED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *last = Some(plan);
    Ok(report)
}

/// Take the last move or renaming back. Notes that were edited since then keep their text.
pub fn undo(root: &Path) -> Result<Report, String> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let root = root.canonicalize().map_err(|_| "The vault cannot be opened")?;
    let Some(plan) = last.as_ref().filter(|p| p.root == root) else { return Err("There is nothing to undo".into()) };
    let moves: Vec<(PathBuf, PathBuf)> = plan.moves.iter().rev().map(|(a, b)| (b.clone(), a.clone())).collect();
    let (mut edits, mut skipped) = (Vec::new(), Vec::new());
    for e in &plan.edits {
        if std::fs::read(&e.to).ok().as_deref() == Some(&e.new[..]) {
            edits.push(Edit { from: e.to.clone(), to: e.from.clone(), old: e.new.clone(), new: e.old.clone() });
        } else {
            skipped.push(e.from.strip_prefix(&root).map(slashes).unwrap_or_default());
        }
    }
    carry_out(&moves, &edits)?;
    let moved = plan.report.moved.iter().map(|(a, b)| (b.clone(), a.clone())).collect();
    remove_folders(&std::mem::take(&mut *CREATED.lock().unwrap_or_else(|e| e.into_inner())));
    *last = None;
    Ok(Report { moved, links: 0, notes: edits.len(), skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the last change can be undone, so these tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    struct Vault { dir: tempfile::TempDir }
    impl Vault {
        fn new(files: &[(&str, &str)]) -> Self {
            let v = Vault { dir: tempfile::tempdir().unwrap() };
            std::fs::create_dir(v.root()).unwrap();
            for (name, text) in files { v.write(name, text); }
            v
        }
        fn root(&self) -> PathBuf { self.dir.path().join("vault") }
        fn path(&self, rel: &str) -> String { self.root().join(rel).to_string_lossy().into_owned() }
        fn write(&self, rel: &str, text: &str) {
            let path = self.root().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn read(&self, rel: &str) -> String { std::fs::read_to_string(self.root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}")) }
        fn go(&self, items: &[&str], folder: &str) -> Result<Report, String> { self.go_new(items, folder, false) }
        fn go_new(&self, items: &[&str], folder: &str, create: bool) -> Result<Report, String> {
            let items: Vec<String> = items.iter().map(|i| self.path(i)).collect();
            let plan = plan(&self.root(), &items, folder, create)?;
            back_up(&plan, &self.dir.path().join("backups"))?;
            let created = create_folders(&plan.folder)?;
            carry_out(&plan.moves, &plan.edits).inspect_err(|_| remove_folders(&created))?;
            Ok(plan.report)
        }
        /// Every file and its text.
        fn all(&self) -> Vec<(String, String)> {
            let mut all: Vec<_> = walkdir::WalkDir::new(self.root()).into_iter().flatten().filter(|e| e.depth() > 0)
                .map(|e| (slashes(e.path().strip_prefix(self.root()).unwrap()), std::fs::read_to_string(e.path()).unwrap_or_default())).collect();
            all.sort();
            all
        }
    }

    #[test]
    fn moves_files_and_folders_together() {
        let v = Vault::new(&[("a.md", "a"), ("x/b.pdf", "b"), ("x/deep/c.md", "c"), ("x/deep/.keep", "k"), ("to/z.md", "z")]);
        // "x/deep/c.md" is inside "x/deep", which is moved too.
        let r = v.go(&["a.md", "x/deep", "x/deep/c.md", "x/b.pdf"], "to").unwrap();
        assert_eq!(r.moved.len(), 3);
        assert_eq!(v.all().iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["to", "to/a.md", "to/b.pdf", "to/deep", "to/deep/.keep", "to/deep/c.md", "to/z.md", "x"]);
        assert!(r.moved.contains(&(v.path("x/deep"), v.path("to/deep"))));
        v.go(&["to/deep"], "").unwrap();
        assert_eq!(v.read("deep/c.md"), "c");
    }

    #[test]
    fn renames_with_links_and_undo() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let v = Vault::new(&[
            ("Old.md", "[[Old]] me"), ("n/a.md", "[[Old|x]] ![[Old#Part]] [t](../Old.md) `[[Old]]` [[docs/b]] ![p](../docs/p.png)"),
            ("docs/b.md", "[up](../Old.md) [[c]]"), ("docs/c.md", ""), ("docs/p.png", "p"), ("plan.canvas", r#"{"file":"docs/b.md"}"#), ("other.md", "o"),
        ]);
        let before = v.all();
        let go = |item: &str, name: &str| rename(&v.root(), &v.path(item), name, true, &v.dir.path().join("backups"));
        let r = go("Old.md", "New name.md").unwrap();
        assert_eq!(r.moved, [(v.path("Old.md"), v.path("New name.md"))]);
        assert_eq!(v.read("n/a.md"), "[[New name|x]] ![[New name#Part]] [t](../New%20name.md) `[[Old]]` [[docs/b]] ![p](../docs/p.png)");
        assert_eq!((v.read("New name.md"), v.read("docs/b.md")), ("[[New name]] me".into(), "[up](../New%20name.md) [[c]]".into()));
        undo(&v.root()).unwrap();
        assert_eq!(v.all(), before);

        go("docs", "papers").unwrap();
        assert!(v.read("n/a.md").contains("[[papers/b]] ![p](../papers/p.png)"), "{}", v.read("n/a.md"));
        assert_eq!((v.read("plan.canvas"), v.read("papers/b.md")), (r#"{"file":"papers/b.md"}"#.into(), "[up](../Old.md) [[c]]".into()));
        undo(&v.root()).unwrap();
        assert_eq!(v.all(), before);

        for (item, name, why) in [
            ("Old.md", "other.md", "already exists"), ("Old.md", "docs", "already exists"), ("Old.md", " ", "empty"), ("Old.md", "a/b.md", "cannot have"), ("Old.md", "..", "cannot be used"),
            ("Old.md", ".x", "cannot be used"), ("docs", "node_modules", "cannot be used"), ("Old.md", "Old.md", "already"), ("Old.md", "a\nb", "line breaks"), ("none.md", "x.md", "not exist"), ("", "x", "whole vault"),
        ] {
            let e = go(item, name).unwrap_err();
            assert!(e.contains(why), "{item} → {name}: {e}");
        }
        assert_eq!(v.all(), before);
        // Only the capitals.
        go("Old.md", "OLD.md").unwrap();
        assert_eq!(v.read("OLD.md"), "[[Old]] me");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("other.md", v.root().join("link.md")).unwrap();
            go("link.md", "link2.md").unwrap();
            assert_eq!((v.read("link2.md"), v.read("other.md")), ("o".into(), "o".into()));
        }
    }

    #[test]
    fn refuses_what_is_not_safe() {
        let v = Vault::new(&[("a.md", "a"), ("x/a.md", "other"), ("x/y/b.md", "b"), ("z/b.md", "b2"), (".obsidian/app.json", "{}"), ("to/keep.md", "k")]);
        std::fs::create_dir(v.dir.path().join("outside")).unwrap();
        std::fs::write(v.dir.path().join("outside/secret.md"), "s").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(v.dir.path().join("outside"), v.root().join("door")).unwrap();
            std::os::unix::fs::symlink("a.md", v.root().join("short.md")).unwrap();
        }
        let before = v.all();
        let outside = v.dir.path().join("outside/secret.md").to_string_lossy().into_owned();
        for (items, folder, create, why) in [
            (vec![v.path("a.md")], "x", false, "already has “a.md”"),
            (vec![v.path("x/y/b.md"), v.path("z/b.md")], "to", false, "already has “b.md”"),
            (vec![v.path("x")], "x/y", false, "into itself"), (vec![v.path("x")], "x", false, "into itself"),
            (vec![v.path("x")], "x/new", true, "into itself"), (vec![v.path("a.md")], "", false, "Already in"),
            (vec![v.path("a.md")], "../outside", false, "cannot be used"), (vec![v.path("a.md")], "to/../../outside", true, "cannot be used"),
            (vec![v.path("a.md")], ".obsidian", false, "cannot be used"), (vec![v.path("a.md")], "node_modules", true, "cannot be used"),
            (vec![v.path("a.md")], "none", false, "does not exist"), (vec![v.path("a.md")], "x/a.md", false, "not a folder"), (vec![v.path("a.md")], "x/a.md/b", true, "not a folder"),
            (vec![outside.clone()], "to", false, "outside the vault"), (vec![v.path("../outside/secret.md")], "to", false, "not a path"),
            (vec![v.path("")], "to", false, "whole vault"), (vec![v.path(".obsidian/app.json")], "to", false, "protected"), (vec![v.path(".obsidian")], "to", false, "protected"),
            (vec![v.path("gone.md")], "to", false, "does not exist"), (vec!["/".into()], "to", false, "whole vault"), (vec![v.dir.path().to_string_lossy().into_owned()], "to", false, "whole vault"),
            #[cfg(unix)]
            (vec![v.path("a.md")], "door", false, "outside the vault"),
            #[cfg(unix)]
            (vec![v.path("a.md")], "door/new", true, "outside the vault"),
            #[cfg(unix)]
            (vec![v.path("door/secret.md")], "to", false, "outside the vault"),
            #[cfg(unix)]
            (vec![v.path("short.md")], "to", false, "stop working"),
        ] {
            let error = plan(&v.root(), &items, folder, create).unwrap_err();
            assert!(error.contains(why), "{items:?} → {folder}: {error}");
        }
        // One bad item stops the good ones too.
        assert!(v.go(&["z/b.md", "a.md"], "x").is_err());
        assert_eq!(v.all(), before);
        assert_eq!(std::fs::read_dir(v.dir.path().join("outside")).unwrap().count(), 1);
        // The link itself moves, not what it leads to.
        #[cfg(unix)]
        {
            v.go(&["door"], "to").unwrap();
            assert!(v.root().join("to/door").is_symlink() && v.dir.path().join("outside/secret.md").exists());
        }
    }

    #[test]
    fn links_keep_leading_to_the_same_files() {
        let v = Vault::new(&[
            ("home.md", "[[Note]] [[proj/Note|N]] [[proj/Note.md#H]] ![[proj/img/p 1.png]] ![[p 1.png]]\n[md](proj/Note.md#H) ![i](proj/img/p%201.png \"t\") [a](<proj/img/p 1.png>) [s](proj/Note)\n[r]: proj/Note.md\n<img src=\"proj/img/p 1.png\" width=2>\n[web](https://a.b/proj/Note.md) [d](proj/) | t [[proj/Note\\|x]] |\n\n`[[proj/Note]]`\n\n```\n[md](proj/Note.md)\n```\n"),
            ("proj/Note.md", "[up](../home.md) ![i](img/p%201.png) [[home]] [o](other.md) [[proj/other]] [abs](/home.md) [no](missing.md) [x](#H)\r\n"),
            ("proj/other.md", "[n](Note.md) [[Note]]"),
            ("proj/img/p 1.png", "png"),
            ("board.canvas", r#"{"nodes":[{"type":"file","file":"proj/Note.md"},{"type":"text","text":"see [[proj/Note]]\n\"q\""},{"type":"file","file":"home.md"}]}"#),
            ("to/x.md", ""),
        ]);
        let r = v.go(&["proj/Note.md"], "to").unwrap();
        assert_eq!(v.read("home.md"), "[[Note]] [[to/Note|N]] [[to/Note.md#H]] ![[proj/img/p 1.png]] ![[p 1.png]]\n[md](to/Note.md#H) ![i](proj/img/p%201.png \"t\") [a](<proj/img/p 1.png>) [s](to/Note)\n[r]: to/Note.md\n<img src=\"proj/img/p 1.png\" width=2>\n[web](https://a.b/proj/Note.md) [d](proj/) | t [[to/Note\\|x]] |\n\n`[[proj/Note]]`\n\n```\n[md](proj/Note.md)\n```\n");
        assert_eq!(v.read("to/Note.md"), "[up](../home.md) ![i](../proj/img/p%201.png) [[home]] [o](../proj/other.md) [[proj/other]] [abs](/home.md) [no](missing.md) [x](#H)\r\n");
        assert_eq!(v.read("proj/other.md"), "[n](../to/Note.md) [[Note]]");
        assert_eq!(v.read("board.canvas"), r#"{"nodes":[{"type":"file","file":"to/Note.md"},{"type":"text","text":"see [[to/Note]]\n\"q\""},{"type":"file","file":"home.md"}]}"#);
        assert_eq!((r.notes, r.links, r.skipped.len()), (4, 11, 0));
        // The whole folder: links inside it stay as they are.
        v.go(&["proj"], "to").unwrap();
        assert_eq!(v.read("to/proj/other.md"), "[n](../Note.md) [[Note]]");
        assert!(v.read("home.md").contains("![i](to/proj/img/p%201.png \"t\") [a](<to/proj/img/p 1.png>)") && v.read("home.md").contains("[d](to/proj/)") && v.read("home.md").contains("![[to/proj/img/p 1.png]] ![[p 1.png]]"), "{}", v.read("home.md"));
        assert!(v.read("to/Note.md").contains("![i](proj/img/p%201.png)") && v.read("to/Note.md").contains("[[to/proj/other]]"));
    }

    #[test]
    fn notes_with_the_same_name_are_told_apart() {
        let v = Vault::new(&[("a/N.md", "in a"), ("b/N.md", "in b"), ("a/i.md", "[[N]]"), ("c/j.md", "[[a/N]]"), ("d/k.md", "[[N]]"), ("d/N.md", "in d")]);
        v.go(&["a/i.md"], "b").unwrap();
        assert_eq!(v.read("b/i.md"), "[[a/N]]"); // not b/N.md, which is nearer now
        v.go(&["d/N.md"], "c").unwrap();
        assert_eq!(v.read("d/k.md"), "[[c/N]]");
        assert_eq!(v.read("c/j.md"), "[[a/N]]");
        let v = Vault::new(&[("a/N.md", ""), ("x.md", "---\nup: \"[[a/N]]\"\n---\n[[a/N]] [[sub/none]]"), ("t (1) #2/q.md", "")]);
        v.go(&["a/N.md"], "t (1) #2").unwrap();
        // "#" cannot be in a link's name, so the note is reported.
        assert_eq!(v.read("x.md"), "---\nup: \"[[a/N]]\"\n---\n[[a/N]] [[sub/none]]");
    }

    #[test]
    fn a_failure_takes_everything_back() {
        let v = Vault::new(&[("a.md", "[b](b.md)"), ("b.md", "[[a]]"), ("i.md", "[a](a.md)"), ("to/x.md", "")]);
        let before = v.all();
        let items = [v.path("a.md"), v.path("b.md")];
        // Something takes a name after the check.
        let p = plan(&v.root(), &items, "to", false).unwrap();
        v.write("to/b.md", "new");
        assert!(carry_out(&p.moves, &p.edits).unwrap_err().starts_with("Nothing was changed"));
        assert_eq!(v.read("to/b.md"), "new");
        std::fs::remove_file(v.root().join("to/b.md")).unwrap();
        assert_eq!(v.all(), before);
        // A note cannot be written: its temporary file's name is taken by a folder.
        let p = plan(&v.root(), &items, "to", false).unwrap();
        assert!(p.edits.iter().any(|e| e.to.ends_with("i.md")));
        v.write(".i.md.tomarkdown.tmp/x", "");
        assert!(carry_out(&p.moves, &p.edits).unwrap_err().starts_with("Nothing was changed"));
        std::fs::remove_dir_all(v.root().join(".i.md.tomarkdown.tmp")).unwrap();
        assert_eq!(v.all(), before);
        // A note changed after the check.
        let p = plan(&v.root(), &items, "to", false).unwrap();
        v.write("i.md", "[a](a.md) more");
        assert!(carry_out(&p.moves, &p.edits).unwrap_err().contains("another program"));
        assert_eq!(v.read("i.md"), "[a](a.md) more");
        assert!(v.root().join("a.md").exists());
    }

    #[test]
    fn backs_up_creates_folders_and_undoes() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let v = Vault::new(&[("a.md", "x"), ("i.md", "[a](a.md)"), ("j.md", "[a](a.md)")]);
        let before = v.all();
        let backups = v.dir.path().join("backups");
        assert!(preview(&v.root(), &[v.path("a.md")], "new/deep", true).unwrap().links == 2 && v.all() == before);
        let r = move_items(&v.root(), &[v.path("a.md")], "new/deep", true, &backups).unwrap();
        assert_eq!((v.read("new/deep/a.md").as_str(), v.read("i.md").as_str(), r.links), ("x", "[a](new/deep/a.md)", 2));
        let copies: Vec<_> = walkdir::WalkDir::new(&backups).into_iter().flatten().filter(|e| e.path().is_file()).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
        assert_eq!(copies, ["[a](a.md)", "[a](a.md)"]);
        assert!(undo(v.dir.path()).is_err()); // another folder
        assert_eq!(undo(&v.root()).unwrap().moved, [(v.path("new/deep/a.md"), v.path("a.md"))]);
        assert_eq!(v.all(), before); // the new folders too
        assert!(undo(&v.root()).is_err());

        move_items(&v.root(), &[v.path("a.md")], "new", true, &backups).unwrap();
        v.write("i.md", "edited [a](new/a.md)");
        v.write("new/other.md", "o");
        assert_eq!(undo(&v.root()).unwrap().skipped, ["i.md"]);
        assert_eq!((v.read("i.md").as_str(), v.read("j.md").as_str(), v.read("new/other.md").as_str()), ("edited [a](new/a.md)", "[a](a.md)", "o"));

        // The old place is taken: nothing changes.
        move_items(&v.root(), &[v.path("a.md")], "new", false, &backups).unwrap();
        v.write("a.md", "another");
        assert!(undo(&v.root()).is_err());
        assert_eq!((v.read("a.md").as_str(), v.read("new/a.md").as_str(), v.read("j.md").as_str()), ("another", "x", "[a](new/a.md)"));
    }

    /// `MOVE_VAULT=/some/vault MOVE_ITEM=folder cargo test preview_a_vault -- --ignored --nocapture`; changes nothing.
    #[test]
    #[ignore]
    fn preview_a_vault() {
        let root = PathBuf::from(std::env::var("MOVE_VAULT").unwrap());
        let start = std::time::Instant::now();
        let r = preview(&root, &[root.join(std::env::var("MOVE_ITEM").unwrap()).to_string_lossy().into_owned()], "Moved here", true).unwrap();
        println!("{} ms, {} links in {} notes, skipped {:?}", start.elapsed().as_millis(), r.links, r.notes, r.skipped);
    }
}
