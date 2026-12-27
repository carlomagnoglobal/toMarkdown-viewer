//! The tag, property and token graphs of a vault. Tags and properties are
//! read with the rules of the vault search, so a node and the search opened
//! from it agree.

use crate::vault_metrics::in_parallel;
use crate::{vault_search, word_graph::tokenizer::STOPWORDS};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use to_markdown_mcp::obsidian::vault::{get_index, VaultIndex};
use to_markdown_mcp::pipeline::LARGE_FILE_BYTES;

const MAX_TOKENS: usize = 100;
const LINKS_PER_TOKEN: usize = 3;

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Note, Tag, Property, Value, Token, Topic }

#[derive(Serialize, Debug)]
pub struct Node {
    id: usize,
    kind: Kind,
    label: String,
    /// The path of a note, or the property a value belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    of: Option<String>,
    /// Notes with this tag, property or value; how often a token is used.
    count: usize,
    /// The notes with a token, as positions in `Graph::notes`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<usize>,
}

#[derive(Serialize, Debug)]
pub struct Link { source: usize, target: usize, weight: usize }

#[derive(Serialize, Default, Debug)]
pub struct Graph {
    nodes: Vec<Node>,
    links: Vec<Link>,
    /// Paths of the notes that `Node::notes` refers to.
    notes: Vec<String>,
}

impl Graph {
    fn add(&mut self, kind: Kind, label: &str, of: Option<&str>, count: usize) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node { id, kind, label: label.to_string(), of: of.map(String::from), count, notes: Vec::new() });
        id
    }
    fn link(&mut self, source: usize, target: usize) { self.links.push(Link { source, target, weight: 1 }); }
}

fn index(root: &Path) -> Result<std::sync::Arc<VaultIndex>, String> { get_index(root).map_err(|e| e.to_string()) }

/// The notes of the vault with their text, sorted by path. Unreadable ones are left out.
fn notes<'a>(root: &'a Path, idx: &'a VaultIndex) -> impl Iterator<Item = (&'a str, &'a str, String)> {
    let sorted: BTreeMap<_, _> = idx.notes.iter().collect();
    sorted.into_iter().filter_map(move |(path, note)| {
        let (text, _) = crate::read_text_lossless(&root.join(path)).ok()?;
        Some((path.as_str(), note.title.as_str(), text))
    })
}

/// Tags linked to the notes that have them, and nested tags to their parents.
pub fn tags(root: &Path) -> Result<Graph, String> {
    let idx = index(root)?;
    let mut graph = Graph::default();
    let mut tags: BTreeMap<String, usize> = BTreeMap::new(); // lower case → node
    for (path, title, text) in notes(root, &idx) {
        let own: BTreeMap<String, String> = vault_search::note_tags(&text).into_iter().map(|t| (t.to_lowercase(), t)).collect();
        if own.is_empty() { continue; }
        let note = graph.add(Kind::Note, title, Some(path), 0);
        let mut counted = BTreeSet::new();
        for tag in own.into_values() {
            // `a/b/c` is also counted for `a/b` and `a`, as the search does.
            let mut parent = None;
            let ends = tag.match_indices('/').map(|(i, _)| i).chain([tag.len()]);
            for name in ends.map(|end| &tag[..end]).filter(|n| !n.is_empty()) {
                let id = *tags.entry(name.to_lowercase()).or_insert_with(|| {
                    let id = graph.add(Kind::Tag, &format!("#{name}"), None, 0);
                    if let Some(parent) = parent { graph.link(parent, id); }
                    id
                });
                if counted.insert(id) { graph.nodes[id].count += 1; }
                parent = Some(id);
            }
            if let Some(tag) = parent { graph.link(tag, note); }
        }
    }
    Ok(graph)
}

/// Properties linked to their values, and values to the notes that share them.
/// A note whose value nobody shares is linked to the property itself: a node
/// for every date or title would hide what the notes have in common.
pub fn properties(root: &Path) -> Result<Graph, String> {
    #[derive(Default)]
    struct Property { name: String, notes: BTreeSet<usize>, values: BTreeMap<String, (String, BTreeSet<usize>)> }

    let idx = index(root)?;
    let mut graph = Graph::default();
    let mut found: BTreeMap<String, Property> = BTreeMap::new(); // by lower case name
    for (path, title, text) in notes(root, &idx) {
        let mut own = vault_search::note_properties(&text);
        // Tags have a graph of their own.
        own.retain(|(name, _)| !matches!(name.to_lowercase().as_str(), "tags" | "tag"));
        if own.is_empty() { continue; }
        let note = graph.add(Kind::Note, title, Some(path), 0);
        for (name, values) in own {
            let property = found.entry(name.to_lowercase()).or_default();
            if property.name.is_empty() { property.name = name; }
            property.notes.insert(note);
            for value in values.into_iter().filter(|v| !v.trim().is_empty()) {
                property.values.entry(value.to_lowercase()).or_insert_with(|| (value, BTreeSet::new())).1.insert(note);
            }
        }
    }
    for Property { name, notes: mut unshared, values } in found.into_values() {
        let property = graph.add(Kind::Property, &name, None, unshared.len());
        for (value, notes) in values.into_values().filter(|(_, notes)| notes.len() > 1) {
            let id = graph.add(Kind::Value, &value, Some(&name), notes.len());
            graph.link(property, id);
            for note in notes {
                graph.link(id, note);
                unshared.remove(&note);
            }
        }
        for note in unshared { graph.link(property, note); }
    }
    Ok(graph)
}

/// Whether a token says something: no punctuation, numbers, stopwords or
/// single letters (but a single character can be a word in Chinese).
fn is_telling(token: &str) -> bool {
    let word = token.trim().to_lowercase();
    word.chars().any(char::is_alphabetic) && word.len() > 1 && !STOPWORDS.contains(&word.as_str())
}

/// The most used AI tokens of the notes, linked when one follows the other.
/// `run` and `progress`: see `vault_metrics::analyze`.
pub fn tokens(root: &Path, run: u64, progress: impl Fn(usize, usize) + Sync) -> Result<Graph, String> {
    let idx = index(root)?;
    let mut paths: Vec<String> = idx.notes.keys().cloned().collect();
    paths.sort();
    let bpe = tiktoken_rs::o200k_base_singleton();
    let parts = in_parallel(paths.len(), run, progress, |i, out: &mut Vec<(usize, Vec<u32>)>| {
        let path = root.join(&paths[i]);
        if std::fs::metadata(&path).map_or(true, |m| m.len() > LARGE_FILE_BYTES) { return; }
        let Ok((text, _)) = crate::read_text_lossless(&path) else { return };
        // The tokenizer panics on some extreme input; skip only that note.
        let encoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bpe.encode_with_special_tokens(&text)));
        out.extend(encoded.ok().map(|tokens| (i, tokens)));
    })?;
    let texts: Vec<(usize, Vec<u32>)> = parts.into_iter().flatten().collect();

    let mut counts: HashMap<u32, usize> = HashMap::new();
    for &token in texts.iter().flat_map(|(_, tokens)| tokens) { *counts.entry(token).or_default() += 1; }
    let mut ranked: Vec<(u32, usize)> = counts.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let mut graph = Graph::default();
    let mut node_of: HashMap<u32, usize> = HashMap::new();
    // A token that is only a part of a character has no text.
    let telling = ranked.into_iter().filter_map(|(t, n)| Some((t, n, bpe.decode(&[t]).ok().filter(|s| is_telling(s))?)));
    for (token, count, text) in telling.take(MAX_TOKENS) {
        node_of.insert(token, graph.add(Kind::Token, &crate::vault_metrics::visible(&text), None, count));
    }

    let mut pairs: HashMap<(usize, usize), usize> = HashMap::new();
    let mut used: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); graph.nodes.len()];
    for (note, tokens) in &texts {
        let mut before = None;
        for token in tokens {
            let node = node_of.get(token).copied();
            if let Some(b) = node {
                used[b].insert(*note);
                if let Some(a) = before.filter(|a| *a != b) { *pairs.entry((a, b)).or_default() += 1; }
            }
            before = node;
        }
    }
    for (node, notes) in graph.nodes.iter_mut().zip(used) { node.notes = notes.into_iter().collect(); }

    // The strongest links of each token, so the graph stays readable.
    let mut pairs: Vec<_> = pairs.into_iter().filter(|(_, n)| *n > 1).collect();
    pairs.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut degree = vec![0; graph.nodes.len()];
    for ((source, target), weight) in pairs {
        if degree[source] >= LINKS_PER_TOKEN && degree[target] >= LINKS_PER_TOKEN { continue; }
        degree[source] += 1;
        degree[target] += 1;
        graph.links.push(Link { source, target, weight });
    }
    graph.notes = paths;
    Ok(graph)
}

/// Subjects, named by their most typical words, with the notes about them.
pub fn topics(root: &Path) -> Graph {
    let corpus = crate::corpus::get(root);
    let topics = corpus.topics();
    let mut graph = Graph { notes: corpus.notes.iter().map(|n| n.path.clone()).collect(), ..Graph::default() };
    for t in &topics {
        let id = graph.add(Kind::Topic, &t.name, None, t.notes.len());
        graph.nodes[id].notes = t.notes.clone();
    }
    for (id, t) in topics.iter().enumerate() {
        for (other, _) in &t.near {
            // Once, though both can name the other.
            if id < *other || !topics[*other].near.iter().any(|(o, _)| *o == id) { graph.link(id, *other); }
        }
        for n in &t.notes {
            let path = &corpus.notes[*n].path;
            let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md");
            let note = graph.add(Kind::Note, title, Some(path), 0);
            graph.link(id, note);
        }
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files { std::fs::write(dir.path().join(name), text).unwrap(); }
        dir
    }
    fn links(g: &Graph) -> BTreeSet<(&str, &str)> {
        g.links.iter().map(|l| (g.nodes[l.source].label.as_str(), g.nodes[l.target].label.as_str())).collect()
    }
    fn count(g: &Graph, label: &str) -> usize { g.nodes.iter().find(|n| n.label == label).unwrap().count }

    #[test]
    fn tags_link_notes_and_parent_tags() {
        let v = vault(&[
            ("a.md", "---\ntags: [Work/Plan, home]\n---\n#work and `#code` #home"),
            ("b.md", "text #work/plan"),
            ("c.md", "no tags"),
        ]);
        let g = tags(v.path()).unwrap();
        // Which spelling of a tag is shown does not matter.
        let found: BTreeSet<_> = links(&g).into_iter().map(|(a, b)| (a.to_lowercase(), b.to_lowercase())).collect();
        let expected = [("#home", "a"), ("#work", "a"), ("#work", "#work/plan"), ("#work/plan", "a"), ("#work/plan", "b")];
        assert_eq!(found, expected.map(|(a, b)| (a.to_string(), b.to_string())).into());
        assert_eq!(g.links.len(), 5);
        assert_eq!(count(&g, "#home"), 1);
        assert!(g.nodes.iter().filter(|n| n.kind == Kind::Tag && n.label != "#home").all(|n| n.count == 2));
    }

    #[test]
    fn properties_link_shared_values() {
        let v = vault(&[
            ("a.md", "---\nstatus: Draft\ndate: 2026-01-01\ntags: [x]\n---\n"),
            ("b.md", "---\nStatus: draft\ndate: 2026-01-02\n---\n"),
            ("c.md", "---\nstatus:\nauthor: {name: Z}\n---\n"),
            ("d.md", "---\ntags: [x]\n---\n"),
        ]);
        let g = properties(v.path()).unwrap();
        assert_eq!(links(&g), BTreeSet::from([
            ("status", "Draft"), ("Draft", "a"), ("Draft", "b"), ("status", "c"),
            ("date", "a"), ("date", "b"), ("author", "c"),
        ]));
        assert_eq!(count(&g, "status"), 3);
        assert_eq!(g.nodes.iter().find(|n| n.kind == Kind::Value).unwrap().of.as_deref(), Some("status"));
    }

    #[test]
    fn telling_tokens() {
        for (token, telling) in [(" graph", true), ("Vault", true), ("日", true), (" the", false), ("s", false), ("),", false), ("2026", false), ("\n\n", false)] {
            assert_eq!(is_telling(token), telling, "{token:?}");
        }
    }
}
