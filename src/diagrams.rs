//! Which code blocks and files are diagrams. The frontend draws them
//! (ui/js/diagrams.js); here they only become placeholders with their source.

use crate::syntax::escape_html;
use std::path::Path;

/// Larger files open as text.
const MAX_TEXT: u64 = 8 << 20;

/// The kind of diagram for a code block's language.
pub fn kind_of_language(lang: &str) -> Option<&'static str> {
    Some(match lang.to_lowercase().as_str() {
        "mermaid" | "mmd" => "mermaid",
        "plantuml" | "puml" | "uml" => "plantuml",
        "dot" | "graphviz" | "gv" => "dot",
        "d2" => "d2",
        "excalidraw" => "excalidraw",
        "geojson" => "geojson",
        "topojson" => "topojson",
        "stl" => "stl",
        "abc" => "abc",
        "musicxml" => "musicxml",
        _ => return None,
    })
}

/// The kind of diagram for a file, by its name and, where names are shared
/// with other formats, by its content.
pub fn kind_of_file(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let kind = match name.rsplit_once('.')?.1 {
        "mermaid" | "mmd" => "mermaid",
        "plantuml" | "puml" | "pu" | "iuml" | "wsd" => "plantuml",
        "gv" => "dot",
        // Also the extension of Word templates.
        "dot" if is_dot(&head(path)) => "dot",
        "d2" => "d2",
        "excalidraw" => "excalidraw",
        // Drawings of Obsidian's Excalidraw plugin.
        "md" if name.ends_with(".excalidraw.md") || is_excalidraw_note(&head(path)) => "excalidraw",
        "geojson" => "geojson",
        "topojson" => "topojson",
        "gpx" => "gpx",
        "kml" => "kml",
        "kmz" => return Some("kml"), // compressed
        // Also scripts of GameMaker, and descriptions of coordinate systems.
        "gml" if head(path).trim_start_matches('\u{feff}').trim_start().starts_with('<') => "gml",
        "wkt" if is_wkt_geometry(&head(path)) => "wkt",
        "abc" => "abc",
        "musicxml" => "musicxml",
        "mxl" => return Some("musicxml"), // compressed
        "stl" => return Some("stl"), // may be binary
        "gltf" | "glb" | "dae" | "fbx" | "3ds" | "3mf" | "gcode" | "step" | "stp" | "iges" | "igs" => return Some("model"),
        // Also what compilers make.
        "obj" if !head(path).contains('\0') => return Some("model"),
        "ply" if head(path).starts_with("ply") => return Some("model"),
        "dxf" => "dxf",
        _ => return None,
    };
    (std::fs::metadata(path).ok()?.len() <= MAX_TEXT).then_some(kind)
}

/// Models are read by the frontend: they may be large and binary.
pub fn is_model(kind: &str) -> bool {
    matches!(kind, "stl" | "model")
}

/// Whether an embed such as "![[plan.d2]]" names a diagram.
pub fn is_diagram_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    ["mermaid", "mmd", "plantuml", "puml", "pu", "iuml", "wsd", "gv", "dot", "d2", "excalidraw", "geojson", "topojson", "gpx", "kml", "kmz", "gml", "wkt", "stl", "obj", "gltf", "glb", "dae", "fbx", "3ds", "3mf", "ply", "gcode", "step", "stp", "iges", "igs", "dxf", "abc", "musicxml"].contains(&ext.as_str())
}

/// For a file the user chose to open as a diagram.
pub fn guess_kind(path: &Path) -> &'static str {
    let start = head(path);
    kind_of_file(path).unwrap_or_else(|| {
        let text = start.trim_start();
        if text.starts_with("@start") {
            "plantuml"
        } else if text.starts_with("X:") {
            "abc"
        } else if text.contains("<score-partwise") || text.contains("<score-timewise") {
            "musicxml"
        } else if is_dot(text) {
            "dot"
        } else if text.starts_with('{') {
            if text.contains("\"excalidraw\"") { "excalidraw" } else if text.contains("\"Topology\"") { "topojson" } else { "geojson" }
        } else {
            "mermaid"
        }
    })
}

fn head(path: &Path) -> String {
    use std::io::Read;
    let mut start = Vec::new();
    let _ = std::fs::File::open(path).and_then(|f| f.take(2000).read_to_end(&mut start));
    String::from_utf8_lossy(&start).into_owned()
}

fn is_wkt_geometry(text: &str) -> bool {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}').to_ascii_uppercase();
    let text = text.split_once(';').filter(|(srid, _)| srid.starts_with("SRID=")).map_or(&*text, |(_, rest)| rest.trim_start());
    ["POINT", "LINESTRING", "POLYGON", "MULTI", "GEOMETRYCOLLECTION", "CIRCULARSTRING", "COMPOUNDCURVE", "CURVEPOLYGON", "TRIANGLE", "TIN", "POLYHEDRALSURFACE"].iter().any(|word| text.starts_with(word))
}

/// Whether a text is Graphviz: comments, then "digraph name {" or similar.
fn is_dot(text: &str) -> bool {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        let end = if rest.starts_with("//") || rest.starts_with('#') {
            rest.find('\n').map(|i| i + 1)
        } else if rest.starts_with("/*") {
            rest.find("*/").map(|i| i + 2)
        } else {
            break;
        };
        let Some(end) = end else { return false };
        rest = rest[end..].trim_start();
    }
    let before = rest.split('{').next().unwrap_or("").to_lowercase();
    rest.contains('{') && matches!(before.split_whitespace().find(|w| *w != "strict"), Some("graph" | "digraph"))
}

fn is_excalidraw_note(text: &str) -> bool {
    text.starts_with("---") && text.split("\n---").next().is_some_and(|yaml| yaml.contains("\nexcalidraw-plugin:"))
}

pub fn placeholder(kind: &str, source: &str) -> String {
    format!("<pre class=\"diagram\" data-diagram=\"{kind}\">{}</pre>", escape_html(source))
}

/// The placeholder for a file. Models are only named.
pub fn file_placeholder(kind: &str, path: &Path, source: &str) -> String {
    let source = if is_model(kind) { "" } else { source };
    format!(
        "<pre class=\"diagram\" data-diagram=\"{kind}\" data-file=\"{}\">{}</pre>",
        escape_html(&path.to_string_lossy()),
        escape_html(source)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_recognized_by_name_and_content() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text, kind) in [
            ("a.puml", "@startuml", Some("plantuml")),
            ("a.dot", "// x\nstrict digraph G {a->b}", Some("dot")),
            ("b.dot", "/* c */ graph{a--b}", Some("dot")),
            ("c.dot", "{\\rtf1 graph {", None),
            ("d.dot", "PK\u{3}\u{4}", None),
            ("e.gv", "", Some("dot")),
            ("f.excalidraw.md", "---\n", Some("excalidraw")),
            ("g.md", "---\ntags: [x]\nexcalidraw-plugin: parsed\n---\n", Some("excalidraw")),
            ("h.md", "---\ntitle: x\n---\nexcalidraw-plugin: no", None),
            ("i.stl", "\u{1}", Some("stl")),
            ("j.json", "{}", None),
            ("k.obj", "v 0 0 0", Some("model")),
            ("l.obj", "\u{1}\0", None),
            ("m.STEP", "ISO-10303-21;", Some("model")),
            ("n.ply", "ply\nformat", Some("model")),
            ("o.ply", "x", None),
            ("p.dxf", "0\nEOF", Some("dxf")),
            ("q.gpx", "<gpx/>", Some("gpx")),
            ("r.gml", "<?xml?><gml:Point/>", Some("gml")),
            ("s.gml", "var x = 1;", None),
            ("t.wkt", "SRID=4326; point (1 2)", Some("wkt")),
            ("u.wkt", "PROJCS[\"x\"]", None),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, text).unwrap();
            assert_eq!(kind_of_file(&file), kind, "{name}");
        }
        let file = dir.path().join("k.txt");
        for (text, kind) in [("@startuml", "plantuml"), ("digraph {}", "dot"), ("X:1\nK:C\nC", "abc"), ("<?xml?><score-partwise>", "musicxml"), ("{\"type\":\"Topology\"}", "topojson"), ("graph TD\nA-->B", "mermaid")] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(guess_kind(&file), kind, "{text}");
        }
    }
}
