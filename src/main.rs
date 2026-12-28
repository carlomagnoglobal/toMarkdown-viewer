//! Desktop viewer for toMarkdownMCP: file tree + rendered Markdown pane.
//! All conversion/vault logic comes from the `to_markdown_mcp` library; this
//! crate only adds Tauri commands and Markdown→HTML rendering for the webview.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::collections::HashMap;

use notify::Watcher;
use serde::Serialize;
use tauri::Emitter;
use tauri_plugin_dialog::DialogExt;

use to_markdown_mcp::obsidian::{tools as vault_tools, vault as obsidian_vault};
use to_markdown_mcp::pipeline::convert_any_to_markdown;

mod clipboard_ops;
mod archives;
mod blend;
mod columns;
mod data_tree;
mod notebooks;
mod programs;
mod records;
mod books;
mod corpus;
mod prose;
mod wikitext;
mod latex;
mod bibtex;
mod typeset;
mod text_format;
mod text_analysis;
mod tables;
mod config;
mod export;
mod extra_syntaxes;
mod file_types;
mod fonts;
mod image_zoom;
mod logging;
mod media;
mod number_format;
mod render;
mod rtf;
mod slides;
mod state;
mod subtitles;
mod diagrams;
mod doclang;
mod syntax;
mod vault;
mod move_items;
mod pictures;
mod vault_graphs;
mod vault_metrics;
mod vault_search;
mod viewers;
mod word_graph;
mod commands;
use render::{render_note, RenderOpts};
use file_types::FileType;
use viewers::{CodeViewer, ImageViewer, HexViewer, FileViewer};
use state::{VaultViewerState, UserPreferences, TabMode, ZoomBehavior};
use image_zoom::ZoomCalculator;

#[derive(Serialize)]
struct TreeNode {
    name: String,
    path: String,
    is_dir: bool,
    children: Vec<TreeNode>,
}

const EXCLUDED_DIRS: &[&str] = &[
    "node_modules", "target", ".git", "__pycache__", ".venv", "dist", "build",
    ".obsidian", ".tomarkdown",
];

fn build_tree(dir: &Path, depth: usize) -> Vec<TreeNode> {
    if depth > 12 {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut nodes: Vec<TreeNode> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || EXCLUDED_DIRS.contains(&name.as_str()) {
                return None;
            }
            let is_dir = path.is_dir();
            Some(TreeNode {
                children: if is_dir { build_tree(&path, depth + 1) } else { Vec::new() },
                name,
                path: path.to_string_lossy().into_owned(),
                is_dir,
            })
        })
        .collect();
    // Directories first, then case-insensitive by name — like a file manager.
    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    nodes
}

#[tauri::command]
async fn list_tree(root: String) -> Result<Vec<TreeNode>, String> {
    let path = PathBuf::from(&root);
    if !path.is_dir() {
        return Err(format!("Not a directory: {}", root));
    }
    Ok(build_tree(&path, 0))
}

#[derive(Serialize)]
struct Rendered {
    title: String,
    html: String,
    words: usize,
    chars: usize,
    read_minutes: usize,
    /// "markdown", "wiki", "tex", "doclang", "canvas", "code", "image", "hex", "rtf", "html", "ebook",
    /// "comic", "playlist", "subtitle", "pdf", "postscript", "dvi", "djvu", "djvutext", "latexpdf", "word", "slides", "table",
    /// "csv", "zip", "font", "science", "mail", "calendar", "contacts" or "media".
    kind: &'static str,
    /// Whether the source can be edited and saved without losing data.
    editable: bool,
    size: u64,
    /// See `file_stamp`.
    stamp: String,
}


/// Render a file with the viewer matching its type, or with `open_as`: the
/// user's choice for this extension (see `behavior_of` for the names).
#[tauri::command]
async fn open_file(path: String, vault_root: Option<String>, open_as: Option<String>) -> Result<Rendered, String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("Not a file: {}", path));
    }
    let meta = std::fs::metadata(&p).map_err(|e| e.to_string())?;
    let size = meta.len();
    let stamp = stamp_of(&meta);
    let can_edit = !meta.permissions().readonly() && size <= to_markdown_mcp::pipeline::LARGE_FILE_BYTES;
    let rendered = |html: String, text: &str, kind: &'static str, editable: bool| {
        let words = text.split_whitespace().count();
        Rendered {
            title: p.file_name().and_then(|n| n.to_str()).unwrap_or("Untitled").to_string(),
            html,
            words,
            chars: text.len(),
            read_minutes: words.div_ceil(200), // Rough: ~200 words per minute
            kind,
            editable,
            size,
            stamp: stamp.clone(),
        }
    };
    let opts = RenderOpts {
        file_dir: p.parent(),
        vault_root: vault_root.as_deref().map(Path::new),
    };

    let behavior = open_as.as_deref().filter(|b| *b != "auto").or_else(|| behavior_of(&p));
    match behavior {
        Some("rtf") => {
            let doc = rtf::parse(&std::fs::read(&p).map_err(|e| e.to_string())?)?;
            let html = format!("<div class=\"rtf-page\">{}</div>", doc.html);
            return Ok(rendered(html, &doc.text, "rtf", can_edit));
        }
        Some("html") => {
            let (source, utf8) = read_text_lossless(&p)?;
            return Ok(rendered(String::new(), &source, "html", can_edit && utf8));
        }
        Some("csv") => {
            let (source, utf8) = read_text_lossless(&p)?;
            return Ok(rendered(String::new(), &source, "csv", can_edit && utf8));
        }
        Some("wiki") => {
            let (source, utf8) = read_text_lossless(&p)?;
            return Ok(rendered(render::render_wiki(&source, &page_title(&p), &opts), &source, "wiki", can_edit && utf8));
        }
        Some("tex") => {
            let (source, utf8) = read_text_lossless(&p)?;
            // Files with only definitions are shown as source.
            if let Some(html) = render::render_latex(&source, &p, &opts) {
                return Ok(rendered(html, &source, "tex", can_edit && utf8));
            }
        }
        Some("doclang") => {
            let (source, utf8) = read_text_lossless(&p)?;
            let can_edit = can_edit && utf8 && source.len() as u64 <= to_markdown_mcp::pipeline::LARGE_FILE_BYTES;
            return Ok(match render::render_doclang(&source, &p, &opts) {
                Ok(page) => rendered(page.html, &page.text, "doclang", can_edit),
                // With a mistake in the XML there is no page, only the source.
                Err(e) => {
                    let html = format!("<div class=\"xml-error\">This document has a mistake, so it is shown as text. {}</div>{}", syntax::escape_html(&e), render::highlight_code(&source, "xml"));
                    rendered(html, &source, "doclang", can_edit)
                }
            });
        }
        Some("diagram") => {
            let kind = diagrams::guess_kind(&p);
            if let ext @ ("mxl" | "kmz") = &*file_types::extension_of(&p) {
                let source = if ext == "mxl" { media::compressed_score(&p)? } else { zipped_kml(&p)? };
                return Ok(rendered(diagrams::file_placeholder(kind, &p, &source), &source, "diagram", false));
            }
            let (source, utf8) = if diagrams::is_model(kind) { (String::new(), false) } else { read_text_lossless(&p)? };
            return Ok(rendered(diagrams::file_placeholder(kind, &p, &source), &source, "diagram", can_edit && utf8));
        }
        Some("playlist") => {
            let (source, utf8) = read_text_lossless(&p)?;
            return Ok(rendered(String::new(), &source, "playlist", can_edit && utf8));
        }
        Some(kind @ ("mail" | "calendar" | "contacts")) => {
            // Mailboxes can be very large, and Outlook's messages are no text.
            let bytes = if ["mbox", "mbx"].contains(&&*file_types::extension_of(&p)) || size > 4 << 20 { Vec::new() } else { std::fs::read(&p).map_err(|e| e.to_string())? };
            let is_text = !bytes.is_empty() && !bytes.contains(&0);
            let (source, utf8) = if is_text { subtitles::decode(&bytes) } else { Default::default() };
            let kind = match kind { "mail" => "mail", "calendar" => "calendar", _ => "contacts" };
            return Ok(rendered(String::new(), &source, kind, can_edit && utf8));
        }
        Some("subtitle") => {
            let (source, utf8) = subtitles::decode(&std::fs::read(&p).map_err(|e| e.to_string())?);
            return Ok(rendered(String::new(), &source, "subtitle", can_edit && utf8));
        }
        // The frontend loads these itself.
        Some("table") => return Ok(rendered(String::new(), "", "table", false)),
        Some("zip") => return Ok(rendered(String::new(), "", "zip", false)),
        Some("data") => return Ok(rendered(String::new(), "", "data", false)),
        Some("science") => return Ok(rendered(String::new(), "", "science", false)),
        Some("font") => return Ok(rendered(String::new(), "", "font", false)),
        Some("media") => return Ok(rendered(String::new(), "", "media", false)),
        Some("ebook") => return Ok(rendered(String::new(), "", "ebook", false)),
        Some("comic") => return Ok(rendered(String::new(), "", "comic", false)),
        Some("pdf") => return Ok(rendered(String::new(), "", "pdf", false)),
        Some("postscript") => return Ok(rendered(String::new(), "", "postscript", false)),
        Some("dvi") => return Ok(rendered(String::new(), "", "dvi", false)),
        Some("djvu" | "djvutext") => return Ok(rendered(String::new(), "", books::djvu_type(&p).unwrap_or("djvu"), false)),
        Some("latexpdf") => return Ok(rendered(String::new(), "", "latexpdf", false)),
        Some("word") => return Ok(rendered(String::new(), "", "word", false)),
        Some("slides") => return Ok(rendered(String::new(), "", "slides", false)),
        _ => {}
    }

    // Obsidian canvas files render via the JsonCanvas→Markdown converter.
    if behavior.is_none() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("canvas")) {
        let value = vault_tools::convert_canvas(&p).map_err(|e| e.to_string())?;
        let md = value["markdown"].as_str().unwrap_or_default();
        return Ok(rendered(render_note(md, &opts, 0), md, "canvas", can_edit));
    }

    if behavior == Some("notebook") {
        let (source, _) = read_text_lossless(&p)?;
        if let Some(md) = notebooks::to_markdown(&source) {
            return Ok(rendered(render_note(&md, &opts, 0), &md, "notebook", false));
        }
    }

    let detected = file_types::detect_file_type_with_content(&p).map_err(|e| e.to_string())?;
    let file_type = match behavior {
        Some("markdown") => FileType::Markdown,
        Some("hex") => FileType::Hex,
        Some("image") => FileType::Image { format: file_types::extension_of(&p) },
        Some("code" | "text" | "xml" | "latex" | "tex") if !matches!(detected, FileType::Code { .. }) => FileType::Code { language: file_types::extension_of(&p) },
        _ => detected,
    };
    match file_type {
        FileType::Markdown => {
            let (md, utf8) = read_text_lossless(&p)?;
            Ok(rendered(render::render_document(&md, &opts), &md, "markdown", can_edit && utf8))
        }
        FileType::Code { language } => {
            let (content, utf8) = read_text_lossless(&p)?;
            let language = if doclang::is_package(&p) { "xml".to_string() } else { language };
            let html = CodeViewer::new(p.clone(), language, content.clone(), false)
                .and_then(|v| v.render())
                .map_err(|e| e.to_string())?;
            Ok(rendered(html, &content, "code", can_edit && utf8))
        }
        FileType::Image { format } => {
            let picture = {
                let (p, format) = (p.clone(), format.clone());
                blocking(move || pictures::load_checked(&p, &format)).await
            };
            let html = match picture {
                Ok(picture) => {
                    let (width, height) = picture.size.unwrap_or((0, 0));
                    let html = ImageViewer::new(p.clone(), format.clone(), width, height)
                        .and_then(|v| v.showing(&picture.mime, picture.bytes.clone()).render())
                        .map_err(|e| e.to_string())?;
                    // The webview shows what it can, which may be nothing.
                    if format == "blend" {
                        format!("<div class=\"picture-warning note\">This is the preview saved in the file. Open it in Blender to see its model.</div>{html}")
                    } else if picture.damaged {
                        format!("<div class=\"picture-warning\" role=\"alert\">This image is damaged. It may look blank or incomplete.</div>{html}")
                    } else {
                        html
                    }
                }
                // The frontend adds what else can be done with the file.
                Err(e) => format!("<div class=\"viewer-note picture-failed\"><p>{}</p></div>", syntax::escape_html(&e)),
            };
            Ok(rendered(html, "", "image", false))
        }
        // The frontend asks how to show binary files (see view_binary).
        FileType::Hex => Ok(rendered(String::new(), "", "hex", false)),
    }
}

/// Whether a file begins with the headers of an e-mail.
fn is_message_text(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    let _ = std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut start));
    let start = String::from_utf8_lossy(&start);
    let is_header = |l: &str| l.split_once(':').is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic()));
    let known = |l: &str| ["from:", "subject:", "date:", "received:", "message-id:"].iter().any(|h| l.to_ascii_lowercase().starts_with(h));
    start.lines().next().is_some_and(is_header) && start.lines().take_while(|l| !l.trim().is_empty()).filter(|l| known(l)).count() >= 2
}

/// The map in a compressed KML file (.kmz): its first .kml.
fn zipped_kml(path: &Path) -> Result<String, String> {
    use std::io::Read;
    const DAMAGED: &str = "This KMZ file is damaged or incomplete.";
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| DAMAGED)?;
    let name = zip.file_names().filter(|n| n.to_lowercase().ends_with(".kml")).min_by_key(|n| (n.matches('/').count(), *n != "doc.kml")).ok_or("This KMZ file has no map in it.")?.to_string();
    let mut data = Vec::new();
    zip.by_name(&name).map_err(|_| DAMAGED)?.take(64 << 20).read_to_end(&mut data).map_err(|_| DAMAGED)?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// How a file is opened unless the user chose otherwise. None: as Markdown,
/// code, image or hex, depending on its content.
fn behavior_of(p: &Path) -> Option<&'static str> {
    use std::io::Read;
    let starts_with = |magic: &[u8]| {
        let mut start = Vec::new();
        let _ = std::fs::File::open(p).and_then(|f| f.take(magic.len() as u64).read_to_end(&mut start));
        start == magic
    };
    if diagrams::kind_of_file(p).is_some() {
        return Some("diagram");
    }
    if tables::packed_records(p).is_some() && starts_with(b"\x1f\x8b") {
        return Some("table");
    }
    let head = || {
        let mut start = Vec::new();
        let _ = std::fs::File::open(p).and_then(|f| f.take(4096).read_to_end(&mut start));
        start
    };
    Some(match file_types::extension_of(p).as_str() {
        "rtf" => "rtf",
        "txt" | "text" => return text_format::of_file(p),
        "tex" | "ltx" | "latex" | "bib" if file_types::looks_like_text(&head()) => "tex",
        "dclg" | "dclx" if doclang::is_package(p) || file_types::looks_like_text(&head()) => "doclang",
        "xml" if doclang::is_doclang(&file_types::decode_text(head()).0) => "doclang",
        // ".mw" is also a worksheet of Maple, in XML.
        ext if wikitext::EXTENSIONS.contains(&ext) => {
            let head = head();
            if !file_types::looks_like_text(&head) || (ext == "mw" && String::from_utf8_lossy(&head).trim_start_matches('\u{feff}').trim_start().starts_with("<?xml")) { return None; }
            "wiki"
        }
        // Web archives hold a page; the frontend takes it out.
        "html" | "htm" | "xhtml" | "mht" | "mhtm" | "mhtml" => "html",
        // Many programs save RTF under Word's names.
        "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" => {
            if starts_with(b"{\\rtf") { "rtf" } else { "word" }
        }
        "odt" | "ott" => "word",
        "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "ppsm" | "potx" | "potm" | "odp" | "otp" | "fodp" => "slides",
        // Also translations and private keys, which are text.
        "pot" if starts_with(b"\xd0\xcf\x11\xe0") => "slides",
        "key" if starts_with(b"PK") => "slides",
        "numbers" if starts_with(b"PK") => "table",
        "djvu" | "djv" => match books::djvu_type(p) {
            Some(kind) => kind,
            None => return None,
        },
        "xlsx" | "xlsm" | "xlsb" | "xls" | "xltx" | "xltm" | "xlt" | "ods" | "ots" | "fods" | "parquet" | "orc" | "avro" | "arrow" | "arrows" | "feather" | "ipc" | "npy" | "npz" => "table",
        "seq" if starts_with(b"SEQ") => "table",
        "db" | "db3" | "sqlite" | "sqlite3" if starts_with(tables::SQLITE_MAGIC) => "table",
        ext if records::EXTENSIONS.contains(&ext) => "csv",
        "ipynb" => "notebook",
        // These can also be text: scripts for the linker, and lists of packages.
        "so" | "pkg" if archives::kind_of(p).is_none() && file_types::looks_like_text(&head()) => return None,
        ext if archives::EXTENSIONS.contains(&ext) => "zip",
        ext if data_tree::recognizes(ext, &head()) => "data",
        ext if media::EXTENSIONS.contains(&ext) => "media",
        "m3u" | "m3u8" | "pls" => "playlist",
        ext if subtitles::EXTENSIONS.contains(&ext) => "subtitle",
        // Their extensions are also used for other things.
        ext @ ("smi" | "sami" | "scc" | "xml") => {
            let mut start = Vec::new();
            let _ = std::fs::File::open(p).and_then(|f| f.take(4096).read_to_end(&mut start));
            if !subtitles::is_subtitle_content(ext, &start) { return None; }
            "subtitle"
        }
        "dvi" => "dvi",
        "svg" => "image",
        "blend" => "image", // its preview
        "ttf" | "otf" | "woff" | "woff2" => "font",
        "h5" | "hdf5" | "he5" | "nc4" | "cdl" | "fits" | "fts" => "science",
        // Also instructions for machines, and what sport watches record.
        "nc" if starts_with(b"CDF") || starts_with(b"\x89HDF") || starts_with(b"netcdf") => "science",
        "fit" if starts_with(b"SIMPLE") => "science",
        "eml" | "emlx" | "mbox" | "oft" => "mail",
        "mbx" if starts_with(b"From ") => "mail",
        // Also descriptions of messages between programs.
        "msg" if starts_with(b"\xd0\xcf\x11\xe0") || is_message_text(p) => "mail",
        "ics" | "ical" | "ifb" | "vcs" => "calendar",
        "vcf" if !starts_with(b"##fileformat=VCF") => "contacts", // also gene variants
        "vcard" => "contacts",
        "epub" | "kepub" | "azw" | "azw3" | "azw4" | "kfx" | "mobi" | "prc" | "fb2" | "fbz" | "chm" => "ebook",
        "cbz" | "cbr" | "cb7" | "cbt" => "comic",
        "pdf" => "pdf",
        "ps" | "eps" => "postscript",
        // Programs often have no extension, and libraries end in a version.
        _ if !file_types::looks_like_text(&head()) && archives::is_program(p) => "zip",
        _ => return None,
    })
}

#[derive(Serialize)]
struct RtfSource {
    /// The file's text as `save_document` compares it.
    source: String,
    html: String,
    head: rtf::RtfHead,
}

#[tauri::command]
async fn read_rtf(path: String) -> Result<RtfSource, String> {
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let doc = rtf::parse(&bytes)?;
    Ok(RtfSource {
        source: String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
        html: doc.html,
        head: doc.head,
    })
}

/// Like `read_rtf`, for text that is not in a file (edits to restore).
#[tauri::command]
async fn parse_rtf(source: String) -> Result<RtfSource, String> {
    let doc = rtf::parse(source.as_bytes())?;
    Ok(RtfSource { html: doc.html, head: doc.head, source })
}

async fn blocking_bytes(
    work: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
) -> Result<tauri::ipc::Response, String> {
    let bytes = tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

/// A document's bytes for the PDF and e-book readers. `convert`: the kind to
/// turn into PDF, or "ebook" (to EPUB).
#[tauri::command]
async fn read_document(path: String, convert: Option<String>) -> Result<tauri::ipc::Response, String> {
    blocking_bytes(move || {
        let p = Path::new(&path);
        match convert.as_deref() {
            Some("postscript") => books::postscript_to_pdf(p),
            Some("dvi") => books::dvi_to_pdf(p),
            Some("latexpdf") => typeset::latex_to_pdf(p),
            Some("word") => books::office_to_pdf(p),
            Some("slides") => slides::to_pdf(p),
            Some("djvu") => books::djvu_to_pdf(p),
            Some("ebook") => books::ebook_to_epub(p),
            _ => std::fs::read(p).map_err(|e| e.to_string()),
        }
    })
    .await
}

/// Nothing if the font's tables cannot be read.
#[tauri::command]
async fn font_info(path: String) -> Result<Option<fonts::FontInfo>, String> {
    blocking(move || Ok(fonts::info(&std::fs::read(&path).map_err(|e| e.to_string())?))).await
}

/// The size of a video or audio file, or why it cannot be played.
#[tauri::command]
async fn media_check(path: String) -> Result<u64, String> {
    blocking(move || media::check(Path::new(&path))).await
}

#[tauri::command]
async fn playlist_tracks(path: String) -> Result<Vec<media::Track>, String> {
    blocking(move || {
        let p = Path::new(&path);
        Ok(media::playlist(p, &read_text_lossless(p)?.0))
    })
    .await
}

#[tauri::command]
async fn read_subtitles(path: String) -> Result<subtitles::Subtitles, String> {
    blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        subtitles::parse(&file_types::extension_of(Path::new(&path)), &subtitles::decode(&bytes).0)
    })
    .await
}

/// The text in a file that its viewer cannot show; empty if there is none.
#[tauri::command]
async fn found_text(path: String) -> Result<String, String> {
    blocking(move || books::found_text(Path::new(&path))).await
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

/// A page of rows of a spreadsheet, CSV file, database or Parquet file.
#[tauri::command]
async fn read_table(path: String, sheet: usize, offset: u64, limit: u64, filter: String) -> Result<tables::Table, String> {
    let page = tables::Page { sheet, offset, limit: limit.min(5000), filter: filter.to_lowercase() };
    blocking(move || tables::read(Path::new(&path), &page)).await
}

/// What is left to show of slides that do not convert or are blank.
#[tauri::command]
async fn slides_rest(path: String) -> Result<slides::Rest, String> {
    blocking(move || Ok(slides::rest(Path::new(&path)))).await
}

/// What is in an archive, or what a program's headers say.
#[tauri::command]
async fn archive_report(path: String) -> Result<archives::Report, String> {
    blocking(move || archives::report(Path::new(&path))).await
}

#[tauri::command]
async fn archive_view(path: String, name: String) -> Result<PathBuf, String> {
    blocking(move || archives::view(Path::new(&path), &name)).await
}

#[tauri::command]
async fn archive_extract(path: String) -> Result<PathBuf, String> {
    blocking(move || archives::extract(Path::new(&path))).await
}

/// Binary data (CBOR, pickles, …) as a tree.
#[tauri::command]
async fn read_data(path: String) -> Result<data_tree::Data, String> {
    blocking(move || data_tree::read(Path::new(&path))).await
}

#[tauri::command]
async fn comic_pages(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || books::comic_pages(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Whether the end of a book or comic that opened is missing.
#[tauri::command]
async fn is_cut_off(path: String) -> bool {
    blocking(move || Ok(books::is_cut_off(Path::new(&path)))).await.unwrap_or(false)
}

#[tauri::command]
async fn comic_page(path: String, name: String) -> Result<tauri::ipc::Response, String> {
    blocking_bytes(move || books::comic_page(Path::new(&path), &name)).await
}

/// Let web pages load pictures and styles from the folder of `path`.
#[tauri::command]
fn allow_page_assets(app: tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri::Manager;
    let dir = Path::new(&path).parent().ok_or("Not a file path")?;
    app.asset_protocol_scope().allow_directory(dir, true).map_err(|e| e.to_string())
}

/// Quit; the frontend calls this once edits are saved.
#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

/// Create a file; never overwrites one.
#[tauri::command]
fn new_file(path: String, content: String) -> Result<(), String> {
    use std::io::Write;
    let p = Path::new(&path);
    let bytes = if doclang::saves_as_package(p) && !p.exists() { doclang::package_with(p, &content)? } else { content.into_bytes() };
    std::fs::File::create_new(p)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "A file with this name already exists".to_string() } else { e.to_string() })
}

/// The bytes of a text file, or of the document in a DocLang package.
fn read_text_bytes(p: &Path) -> Result<Vec<u8>, String> {
    if doclang::is_package(p) { doclang::read_package(p) } else { std::fs::read(p).map_err(|e| e.to_string()) }
}

/// Read a text file. Text that is not UTF-8 is decoded for display; the
/// flag is false then, since saving would change its encoding.
fn read_text_lossless(p: &Path) -> Result<(String, bool), String> {
    Ok(file_types::decode_text(read_text_bytes(p)?))
}

/// Highlighted HTML for the source editor; its text equals `source`.
#[tauri::command]
async fn highlight_source(source: String, path: String) -> String {
    let p = Path::new(&path);
    let language = match file_types::detect_file_type(p) {
        FileType::Code { language } => language,
        _ => String::new(),
    };
    syntax::highlight(&source, syntax::syntax_for_file(p, &language, &source))
}

/// Open a file with the system's default application.
#[tauri::command]
fn open_external(path: String) -> Result<(), String> {
    if !Path::new(&path).is_file() {
        return Err(format!("Not a file: {}", path));
    }
    open_with_system(&path)
}

/// Open a link from a document in the browser or mail program.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !["http://", "https://", "mailto:"].iter().any(|p| url.to_ascii_lowercase().starts_with(p)) {
        return Err(format!("Not a web link: {url}"));
    }
    open_with_system(&url)
}

fn open_with_system(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let child = std::process::Command::new("open").arg(target).spawn();
    #[cfg(target_os = "linux")]
    let child = std::process::Command::new("xdg-open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let child = std::process::Command::new("explorer").arg(target).spawn();
    let mut child = child.map_err(|e| e.to_string())?;
    // Reap it in the background; some openers stay alive with the app.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// View binary file in specified format
/// Supports: "hex" (hex dump), "text" (raw UTF-8), "base64"
#[tauri::command]
async fn view_binary(path: String, format: String) -> Result<Rendered, String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("Not a file: {}", path));
    }

    let size = std::fs::metadata(&p).map(|m| m.len()).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    std::fs::File::open(&p)
        .and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, viewers::hex::MAX_DISPLAY_BYTES as u64), &mut bytes))
        .map_err(|e| e.to_string())?;
    let viewer = HexViewer::new_from_bytes(p.clone(), bytes, size)
        .map_err(|e| e.to_string())?;

    let html = match format.as_str() {
        "hex" => viewer.render_hex_html(),
        "text" => viewer.render_text_html(),
        "base64" => viewer.render_base64_html(),
        _ => viewer.render_hex_html(), // default to hex
    };

    Ok(Rendered {
        title: p.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Binary")
            .to_string(),
        html,
        words: 0,
        chars: 0,
        read_minutes: 0,
        kind: "hex",
        editable: false,
        size,
        stamp: String::new(),
    })
}

/// Live watchers: one for the open folder tree, one for the parent of the
/// open file (editors replace files on save, so the file itself would lose
/// its inode). Setting a new watcher drops and replaces the previous one.
#[derive(Default)]
struct WatchState {
    tree: Mutex<Option<notify::RecommendedWatcher>>,
    file: Mutex<Option<notify::RecommendedWatcher>>,
}

/// Whether a changed path matters to the open vault. Folders the sidebar does
/// not list (.git, node_modules) can change constantly.
fn is_vault_change(root: &Path, path: &Path) -> bool {
    !path.strip_prefix(root).unwrap_or(path).components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        name.starts_with('.') || EXCLUDED_DIRS.contains(&name.as_ref())
    })
}

fn make_watcher(
    app: tauri::AppHandle,
    event_name: &'static str,
    target: &Path,
    mode: notify::RecursiveMode,
) -> Result<notify::RecommendedWatcher, String> {
    let vault = (mode == notify::RecursiveMode::Recursive).then(|| target.to_path_buf());
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            // Only content-affecting events; skip pure access notifications.
            if matches!(
                event.kind,
                notify::EventKind::Create(_) | notify::EventKind::Modify(_) | notify::EventKind::Remove(_)
            ) {
                // The app's own word index lives in the vault; reading it
                // creates and removes SQLite side files.
                let paths: Vec<String> = event
                    .paths
                    .iter()
                    .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(word_graph::db::DB_FILE_NAME)))
                    .filter(|p| vault.as_ref().is_none_or(|root| is_vault_change(root, p)))
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                if paths.is_empty() {
                    return;
                }
                let _ = app.emit(event_name, paths);
            }
        }
    })
    .map_err(|e| e.to_string())?;
    watcher.watch(target, mode).map_err(|e| e.to_string())?;
    Ok(watcher)
}

#[tauri::command]
fn watch_tree(
    app: tauri::AppHandle,
    state: tauri::State<WatchState>,
    root: String,
) -> Result<(), String> {
    let watcher = make_watcher(app, "tree-changed", Path::new(&root), notify::RecursiveMode::Recursive)?;
    *state.tree.lock().unwrap() = Some(watcher);
    Ok(())
}

#[tauri::command]
fn watch_file(
    app: tauri::AppHandle,
    state: tauri::State<WatchState>,
    path: String,
) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let parent = p.parent().unwrap_or(Path::new(".")).to_path_buf();
    let watcher = make_watcher(app, "file-changed", &parent, notify::RecursiveMode::NonRecursive)?;
    *state.file.lock().unwrap() = Some(watcher);
    Ok(())
}

/// Save a standalone styled HTML export of the current document.
#[tauri::command]
async fn export_html(
    app: tauri::AppHandle,
    title: String,
    body_html: String,
    css: String,
) -> Result<Option<String>, String> {
    let Some(dest) = app
        .dialog()
        .file()
        .set_file_name(format!("{}.html", title.trim_end_matches(".md")))
        .add_filter("HTML", &["html"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = dest.into_path().map_err(|e| e.to_string())?;
    let doc = format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n{}\n</style>\n</head>\n<body>\n<main class=\"content\">\n{}\n</main>\n</body>\n</html>\n",
        title, css, body_html
    );
    std::fs::write(&path, doc).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

/// Save a picture of a diagram where the user chooses. `data`: the text of an
/// SVG file, or a PNG file as base64.
#[tauri::command]
async fn save_picture(app: tauri::AppHandle, name: String, extension: String, data: String) -> Result<Option<String>, String> {
    let bytes = match extension.as_str() {
        "svg" => data.into_bytes(),
        "png" => base64_decode(&data).ok_or("Invalid picture data")?,
        _ => return Err("Unknown picture format".to_string()),
    };
    let Some(dest) = app
        .dialog()
        .file()
        .set_file_name(format!("{name}.{extension}"))
        .add_filter(extension.to_uppercase(), &[&extension])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = dest.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

/// Show an attachment of a message. `data`: base64.
#[tauri::command]
async fn attachment_view(name: String, data: String) -> Result<PathBuf, String> {
    blocking(move || tables::attachment_view(&name, &base64_decode(&data).ok_or("Invalid data")?)).await
}

/// Save an attachment of a message where the user chooses. `data`: base64.
#[tauri::command]
async fn save_attachment(app: tauri::AppHandle, name: String, data: String) -> Result<Option<String>, String> {
    let bytes = base64_decode(&data).ok_or("Invalid data")?;
    let Some(dest) = app.dialog().file().set_file_name(tables::safe_name(&name)).blocking_save_file() else { return Ok(None) };
    let path = dest.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

/// Vault-relative path of `abs` under `root`, if it is inside the vault.
fn vault_rel(root: &str, abs: &str) -> Option<String> {
    let root = PathBuf::from(root).canonicalize().ok()?;
    let abs = PathBuf::from(abs).canonicalize().ok()?;
    abs.strip_prefix(&root).ok().map(|p| p.to_string_lossy().into_owned())
}

/// Everything the note panel needs for the open file: properties
/// (frontmatter), tags, headings, outgoing links, backlinks, Dataview fields.
#[tauri::command]
fn note_info(root: String, path: String) -> Result<serde_json::Value, String> {
    let rel = vault_rel(&root, &path).ok_or("File is outside the vault")?;
    let rootp = Path::new(&root);
    let note = vault_tools::get_note(rootp, &rel, false, 0).map_err(|e| e.to_string())?;
    let backlinks = vault_tools::get_backlinks(rootp, &rel).map_err(|e| e.to_string())?;
    let fields = vault_tools::extract_dataview_fields(rootp, Some(&rel), None).unwrap_or_default();
    Ok(serde_json::json!({ "note": note, "backlinks": backlinks, "fields": fields }))
}

#[tauri::command]
async fn vault_overview(root: String) -> Result<serde_json::Value, String> {
    vault_tools::vault_index(Path::new(&root), true).map_err(|e| e.to_string())
}

#[tauri::command]
async fn vault_search(root: String, query: String, options: vault_search::Options) -> Result<vault_search::Results, String> {
    blocking(move || vault_search::search(Path::new(&root), &query, &options)).await
}

#[tauri::command]
async fn vault_tasks(root: String) -> Result<serde_json::Value, String> {
    vault_tools::list_tasks(Path::new(&root), None, None).map_err(|e| e.to_string())
}

/// Resolve a wikilink target to an absolute path, using Obsidian's
/// shortest-path rules relative to the note the click came from.
#[tauri::command]
fn resolve_wikilink(root: String, target: String, from: String) -> Result<String, String> {
    let idx = obsidian_vault::get_index(Path::new(&root)).map_err(|e| e.to_string())?;
    let from_rel = vault_rel(&root, &from);
    match obsidian_vault::resolve_target(&idx, &target, from_rel.as_deref()) {
        obsidian_vault::Resolution::Resolved(rel) => Ok(Path::new(&root).join(rel).to_string_lossy().into_owned()),
        obsidian_vault::Resolution::Ambiguous(mut candidates) => {
            // Obsidian opens the first shortest-path candidate.
            candidates.sort_by_key(|c| c.len());
            candidates
                .first()
                .map(|rel| Path::new(&root).join(rel).to_string_lossy().into_owned())
                .ok_or_else(|| format!("Ambiguous link with no candidates: {}", target))
        }
        obsidian_vault::Resolution::Broken => Err(format!("Broken link: {}", target)),
    }
}

/// The file a standard Markdown link (`[text](../b.md#part)`) in the note `from`
/// leads to. Like Obsidian, `/` is the vault, `.md` may be left out, and a
/// file that is not at that place is looked up by name in the vault.
#[tauri::command]
fn resolve_link(root: Option<String>, href: String, from: String) -> Result<String, String> {
    let path = href.split('#').next().unwrap_or_default();
    let missing = || format!("The linked file was not found: {}", percent_decode(path));
    let is_url = path.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:"));
    // A name may contain `?`, although it should be written as `%3F`.
    for path in [path, path.split('?').next().unwrap_or_default()] {
        let mut places = Vec::new();
        if is_url {
            places.extend(url::Url::parse(path).ok().and_then(|u| u.to_file_path().ok()));
        } else {
            let decoded = percent_decode(path);
            if decoded.is_empty() {
                return Err(missing());
            }
            if let (Some(root), Some(inside)) = (&root, decoded.strip_prefix('/')) {
                places.push(Path::new(root).join(inside));
            }
            // An absolute path replaces the folder.
            places.push(Path::new(&from).parent().unwrap_or(Path::new("")).join(&decoded));
        }
        for place in places {
            let mut with_md = place.clone().into_os_string();
            with_md.push(".md");
            if let Some(file) = [place, with_md.into()].iter().map(|p| move_items::normalize(p)).find(|p| p.is_file()) {
                return Ok(file.to_string_lossy().into_owned());
            }
        }
    }
    if let Some(page) = (!is_url).then(|| wikitext::find_page(Path::new(&from), root.as_deref().map(Path::new), &percent_decode(path))).flatten() {
        return Ok(page.to_string_lossy().into_owned());
    }
    match root {
        Some(root) if !is_url => resolve_wikilink(root, percent_decode(path), from).map_err(|_| missing()),
        _ => Err(missing()),
    }
}

/// Whether the window may load `url`. Anything of the app's own address but
/// its page does not exist, and would leave the window blank.
fn may_navigate(url: &tauri::Url) -> bool {
    let of_app = url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost");
    url.scheme() != "file" && (!of_app || matches!(url.path(), "" | "/" | "/index.html"))
}

/// Notes that `body` links to with standard Markdown links (`[text](../b.md)`),
/// as vault-relative paths. `from` is the vault-relative path of the note.
fn markdown_link_targets(idx: &obsidian_vault::VaultIndex, from: &str, body: &str) -> Vec<String> {
    let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
    let mut targets = Vec::new();
    for rest in body.split("](").skip(1) {
        let href = match rest.strip_prefix('<') {
            Some(quoted) => quoted.split('>').next(),
            None => rest.split([')', ' ', '\n']).next(),
        }
        .unwrap_or_default();
        let href = href.split(['#', '?']).next().unwrap_or_default();
        if href.is_empty() || href.contains("://") {
            continue;
        }
        let href = percent_decode(href);
        let mut parts: Vec<&str> = if href.starts_with('/') { Vec::new() } else { dir.split('/').collect() };
        for part in href.split('/') {
            match part {
                "." => {}
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        parts.retain(|p| !p.is_empty());
        let target = parts.join("/");
        if idx.notes.contains_key(&target) {
            targets.push(target);
        }
    }
    targets
}

/// Nodes and links for the vault graph view. `focus` narrows to the direct
/// neighborhood of one note (local graph).
#[tauri::command]
async fn graph_data(root: String, focus: Option<String>) -> Result<serde_json::Value, String> {
    use std::collections::{BTreeSet, HashMap};

    let focus_rel = match focus.as_deref() {
        Some(f) => Some(vault_rel(&root, f).ok_or("The open file is not inside this vault")?),
        None => None,
    };
    let idx = obsidian_vault::get_index(Path::new(&root)).map_err(|e| e.to_string())?;
    // A set, so notes linking to each other repeatedly get a single edge.
    let mut edges: BTreeSet<(String, String)> = BTreeSet::new();
    for (from, links) in &idx.links {
        for link in links {
            if let obsidian_vault::Resolution::Resolved(to) = obsidian_vault::resolve_target(&idx, &link.target, Some(from)) {
                edges.insert((from.clone(), to));
            }
        }
        if let Ok(body) = std::fs::read_to_string(Path::new(&root).join(from)) {
            for to in markdown_link_targets(&idx, from, &body) {
                edges.insert((from.clone(), to));
            }
        }
    }
    edges.retain(|(a, b)| a != b && focus_rel.as_ref().is_none_or(|center| a == center || b == center));

    let mut degree: HashMap<&str, usize> = HashMap::new();
    for (a, b) in &edges {
        *degree.entry(a).or_default() += 1;
        *degree.entry(b).or_default() += 1;
    }
    let mut node_set: BTreeSet<&str> = degree.keys().copied().collect();
    match &focus_rel {
        Some(center) => {
            node_set.insert(center);
        }
        // The global graph also shows unlinked notes.
        None => node_set.extend(idx.notes.keys().map(String::as_str)),
    }
    let nodes: Vec<serde_json::Value> = node_set
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p,
                "title": idx.notes.get(*p).map_or(*p, |n| n.title.as_str()),
                "links": degree.get(p).copied().unwrap_or(0),
            })
        })
        .collect();
    let links: Vec<serde_json::Value> = edges
        .iter()
        .map(|(a, b)| serde_json::json!({ "source": a, "target": b }))
        .collect();
    Ok(serde_json::json!({ "nodes": nodes, "links": links }))
}

#[tauri::command]
async fn tag_graph(root: String) -> Result<vault_graphs::Graph, String> {
    blocking(move || vault_graphs::tags(Path::new(&root))).await
}

#[tauri::command]
async fn topic_graph(root: String) -> Result<vault_graphs::Graph, String> {
    blocking(move || Ok(vault_graphs::topics(Path::new(&root)))).await
}

#[tauri::command]
async fn property_graph(root: String) -> Result<vault_graphs::Graph, String> {
    blocking(move || vault_graphs::properties(Path::new(&root))).await
}

/// Stopped like `vault_metrics`, and reports its progress the same way.
#[tauri::command]
async fn token_graph(app: tauri::AppHandle, root: String) -> Result<vault_graphs::Graph, String> {
    let run = vault_metrics::cancel();
    blocking(move || {
        vault_graphs::tokens(Path::new(&root), run, |done, total| {
            let _ = app.emit("vault-metrics-progress", (done, total));
        })
    })
    .await
}

/// A ranked wikilink-completion candidate.
#[derive(serde::Serialize, Debug)]
struct WikiMatch {
    label: String,
    path: String,
}

/// Rank vault notes against `prefix`: 0 = title-prefix (or empty prefix), 1 =
/// title-substring, 2 = alias-substring; case-insensitive, ties alphabetical.
fn wikilink_matches(root: &Path, prefix: &str) -> Result<Vec<WikiMatch>, String> {
    let idx = obsidian_vault::get_index(root).map_err(|e| e.to_string())?;
    let q = prefix.to_lowercase();
    let mut ranked: Vec<(u8, String, String)> = Vec::new();
    for n in idx.notes.values() {
        let t = n.title.to_lowercase();
        let rank = if q.is_empty() || t.starts_with(&q) {
            0
        } else if t.contains(&q) {
            1
        } else if n.aliases.iter().any(|a| a.to_lowercase().contains(&q)) {
            2
        } else {
            continue;
        };
        ranked.push((rank, n.title.clone(), n.path.clone()));
    }
    ranked.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(ranked
        .into_iter()
        .take(20)
        .map(|(_, label, path)| WikiMatch { label, path })
        .collect())
}

/// Top 20 vault-note completions for a wikilink query, ranked by relevance.
#[tauri::command]
fn wikilink_complete(root: String, prefix: String) -> Result<Vec<WikiMatch>, String> {
    wikilink_matches(Path::new(&root), &prefix)
}

/// Titles + aliases for the quick switcher's fuzzy matching.
#[tauri::command]
fn quick_list(root: String) -> Result<serde_json::Value, String> {
    let idx = obsidian_vault::get_index(Path::new(&root)).map_err(|e| e.to_string())?;
    let mut items: Vec<serde_json::Value> = idx
        .notes
        .values()
        .map(|n| serde_json::json!({ "path": n.path, "title": n.title, "aliases": n.aliases }))
        .collect();
    items.sort_by(|a, b| a["title"].as_str().cmp(&b["title"].as_str()));
    Ok(serde_json::json!(items))
}

// ---- Editing commands (Phase 8) ----

/// Raw source for the editor, capped at the structured-conversion limit.
#[tauri::command]
fn read_source(path: String) -> Result<String, String> {
    let p = PathBuf::from(&path);
    let size = std::fs::metadata(&p).map(|m| m.len()).map_err(|e| e.to_string())?;
    if size > to_markdown_mcp::pipeline::LARGE_FILE_BYTES {
        return Err("File too large to edit here".to_string());
    }
    // Text fields only hold "\n"; save_file restores Windows line endings.
    let bytes = read_text_bytes(&p)?;
    if bytes.len() as u64 > to_markdown_mcp::pipeline::LARGE_FILE_BYTES { return Err("File too large to edit here".to_string()); }
    String::from_utf8(bytes).map(|s| s.replace("\r\n", "\n")).map_err(|_| "This text is not in UTF-8, so it cannot be edited here".to_string())
}

/// Atomic save: write a temp file next to the target, then rename over it.
/// Keeps the file's permissions, symlink and line-ending style. Invalidates
/// the vault index so links/backlinks stay fresh.
#[tauri::command]
fn save_file(path: String, content: String, vault_root: Option<String>) -> Result<(), String> {
    use std::io::{BufRead, Write};

    // Renaming over a symlink would replace the link instead of its target.
    let p = std::fs::canonicalize(&path).unwrap_or_else(|_| PathBuf::from(&path));
    let mut content = content.replace("\r\n", "\n");
    let mut permissions = None;
    if let Ok(existing) = std::fs::File::open(&p) {
        let perms = existing.metadata().map_err(|e| e.to_string())?.permissions();
        if perms.readonly() {
            return Err("the file is read-only".to_string());
        }
        permissions = Some(perms);
        let mut first_line = Vec::new();
        if doclang::is_package(&p) {
            first_line = doclang::read_package(&p)?.split_inclusive(|b| *b == b'\n').next().unwrap_or_default().to_vec();
        } else {
            let _ = std::io::BufReader::new(existing).read_until(b'\n', &mut first_line);
        }
        if first_line.ends_with(b"\r\n") {
            content = content.replace('\n', "\r\n");
        }
    }
    let bytes = if doclang::saves_as_package(&p) { doclang::package_with(&p, &content)? } else { content.into_bytes() };
    let name = p.file_name().ok_or("Not a file path")?.to_string_lossy();
    let tmp = p.with_file_name(format!(".{name}.tomarkdown.tmp"));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        if let Some(perms) = permissions {
            f.set_permissions(perms)?;
        }
        std::fs::rename(&tmp, &p)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    if let Some(root) = vault_root {
        obsidian_vault::invalidate(Path::new(&root));
    }
    Ok(())
}

/// Changes whenever the file is written: how open tabs notice other programs.
fn stamp_of(meta: &std::fs::Metadata) -> String {
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    format!("{}:{}", modified.map_or(0, |d| d.as_nanos()), meta.len())
}

#[tauri::command]
fn file_stamp(path: String) -> Result<String, String> {
    std::fs::metadata(&path).map(|m| stamp_of(&m)).map_err(|e| e.to_string())
}

/// Error of `save_document` when another program changed the file.
const CHANGED_ON_DISK: &str = "CHANGED_ON_DISK";

/// Save an editor's text, unless the file no longer holds `expected`, the
/// text the edits are based on. Returns the new `file_stamp`.
#[tauri::command]
fn save_document(
    path: String,
    content: String,
    expected: String,
    vault_root: Option<String>,
) -> Result<String, String> {
    match read_text_bytes(Path::new(&path)) {
        Ok(bytes) if String::from_utf8_lossy(&bytes).replace("\r\n", "\n") != expected => {
            return Err(CHANGED_ON_DISK.to_string());
        }
        // A deleted file is written again, which keeps the edits.
        _ => save_file(path.clone(), content, vault_root)?,
    }
    file_stamp(path)
}

/// Keep a version of a document that is about to be replaced. It is stored in
/// the app's data folder, not in the vault. Returns the backup's path.
#[tauri::command]
fn backup_text(app: tauri::AppHandle, path: String, content: String) -> Result<String, String> {
    let mut file = backup_target(&app, &path)?;
    // The text of a package's document is not a package.
    if doclang::saves_as_package(Path::new(&path)) { file.as_mut_os_string().push(".dclg"); }
    std::fs::write(&file, content).map_err(|e| e.to_string())?;
    Ok(file.display().to_string())
}

/// Back up a file unchanged, before an editor that rewrites it saves.
#[tauri::command]
fn backup_file(app: tauri::AppHandle, path: String) -> Result<String, String> {
    let file = backup_target(&app, &path)?;
    std::fs::copy(&path, &file).map_err(|e| e.to_string())?;
    Ok(file.display().to_string())
}

fn backup_target(app: &tauri::AppHandle, path: &str) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("edit-backups");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = Path::new(path).file_name().ok_or("Not a file path")?.to_string_lossy();
    Ok(dir.join(format!("{}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S%3f"), name)))
}

/// Render markdown for the edit-mode live preview (same pipeline as open_file).
#[tauri::command]
fn render_markdown(md: String, vault_root: Option<String>, file_path: Option<String>) -> String {
    let file_dir = file_path.as_deref().and_then(|p| Path::new(p).parent().map(Path::to_path_buf));
    let opts = RenderOpts {
        file_dir: file_dir.as_deref(),
        vault_root: vault_root.as_deref().map(Path::new),
    };
    render::render_document(&md, &opts)
}

/// The name of a wiki page, from its file.
fn page_title(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().replace('_', " ")).unwrap_or_default()
}

/// Wikitext for the preview next to its source.
#[tauri::command]
async fn render_wiki(source: String, vault_root: Option<String>, file_path: String) -> String {
    let path = Path::new(&file_path);
    let opts = RenderOpts { file_dir: path.parent(), vault_root: vault_root.as_deref().map(Path::new) };
    render::render_wiki(&source, &page_title(path), &opts)
}

/// LaTeX, or a bibliography, for the preview next to its source.
#[tauri::command]
async fn render_latex(source: String, vault_root: Option<String>, file_path: String) -> Result<String, String> {
    blocking(move || {
        let path = Path::new(&file_path);
        let opts = RenderOpts { file_dir: path.parent(), vault_root: vault_root.as_deref().map(Path::new) };
        Ok(render::render_latex(&source, path, &opts).unwrap_or_default())
    })
    .await
}

/// A DocLang document for the preview next to its source.
#[tauri::command]
async fn render_doclang(source: String, vault_root: Option<String>, file_path: String) -> Result<String, String> {
    blocking(move || {
        let path = Path::new(&file_path);
        let opts = RenderOpts { file_dir: path.parent(), vault_root: vault_root.as_deref().map(Path::new) };
        render::render_doclang(&source, path, &opts).map(|page| page.html)
    })
    .await
}

/// Where a DocLang document does not follow the format's rules.
#[tauri::command]
async fn doclang_problems(source: String) -> Result<Vec<doclang::Problem>, String> { blocking(move || Ok(doclang::problems(&source))).await }

/// What TeX reported when it last made the PDF of a document.
#[tauri::command]
fn latex_problems(path: String) -> Vec<typeset::Problem> { typeset::problems(Path::new(&path)) }

/// The keys of the references in the bibliographies of a document, with their titles.
#[tauri::command]
async fn latex_references(source: String, vault_root: Option<String>, file_path: String) -> Result<Vec<(String, String)>, String> {
    blocking(move || {
        let path = Path::new(&file_path);
        let opts = RenderOpts { file_dir: path.parent(), vault_root: vault_root.as_deref().map(Path::new) };
        Ok(render::latex_references(&source, &opts))
    })
    .await
}

/// Split a document into lossless blocks and render each — the live editor's
/// data model. Rejoining the returned texts reproduces the document exactly.
#[tauri::command]
async fn render_blocks(
    md: String,
    vault_root: Option<String>,
    file_path: Option<String>,
) -> Vec<serde_json::Value> {
    let file_dir = file_path.as_deref().and_then(|p| Path::new(p).parent().map(Path::to_path_buf));
    let opts = RenderOpts {
        file_dir: file_dir.as_deref(),
        vault_root: vault_root.as_deref().map(Path::new),
    };
    render::split_blocks(&md)
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            // Only the first block can hold the note's properties.
            let html = if i == 0 { render::render_document(&text, &opts) } else { render::render_block_cached(&text, &opts) };
            serde_json::json!({ "text": text, "html": html })
        })
        .collect()
}

/// Class-based syntect CSS for both themes; injected once by the frontend.
#[tauri::command]
fn syntax_css() -> String {
    render::syntax_css()
}

/// Toggle the nth checkbox task in a file (0-indexed, document order),
/// matching how the rendered preview orders its checkboxes.
#[tauri::command]
fn toggle_task(path: String, index: usize, vault_root: Option<String>) -> Result<(), String> {
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let out = render::flip_task(&content, index).ok_or_else(|| format!("No task #{index} in {path}"))?;
    save_file(path, out, vault_root)
}

/// The same for a text that is being edited.
#[tauri::command]
fn flip_task(text: String, index: usize) -> Option<String> {
    render::flip_task(&text, index)
}

/// Create a note (optionally from a template / as today's daily note) and
/// return its absolute path.
#[tauri::command]
fn create_note(root: String, title: Option<String>, daily: bool, template: Option<String>) -> Result<String, String> {
    let v = vault_tools::create_note_from_template(Path::new(&root), title.as_deref(), template.as_deref(), daily)
        .map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(Path::new(&root));
    let rel = v["created"].as_str().ok_or("create returned no path")?;
    Ok(Path::new(&root).join(rel).to_string_lossy().into_owned())
}

/// Replace the YAML frontmatter block of a note with the given YAML text
/// (empty string removes it), leaving the body untouched.
#[tauri::command]
fn set_frontmatter(path: String, yaml: String, vault_root: Option<String>) -> Result<(), String> {
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let (_, body) = to_markdown_mcp::obsidian::frontmatter::split(&content);
    let yaml = yaml.trim();
    let new_content = if yaml.is_empty() {
        body.to_string()
    } else {
        // Validate before writing so a typo can't corrupt the note.
        serde_yaml::from_str::<serde_yaml::Value>(yaml).map_err(|e| format!("Invalid YAML: {}", e))?;
        format!("---\n{}\n---\n{}", yaml, body)
    };
    save_file(path, new_content, vault_root)
}

/// Resolve (and create) the vault's configured attachment folder.
fn attachment_dir(root: &Path) -> Result<PathBuf, String> {
    let cfg = to_markdown_mcp::obsidian::config::read_config(root).unwrap_or_default();
    let folder = cfg.attachment_folder.unwrap_or_default();
    let dir = if folder.is_empty() || folder == "/" {
        root.to_path_buf()
    } else {
        root.join(folder.trim_start_matches("./"))
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Save a pasted image into the vault's attachment folder and return the
/// wikilink embed text to insert.
#[tauri::command]
fn paste_image(root: String, base64_data: String, extension: String) -> Result<String, String> {
    let bytes = base64_decode(&base64_data).ok_or("Invalid base64 image data")?;
    let dir = attachment_dir(Path::new(&root))?;
    let name = format!("Pasted image {}.{}", chrono_stamp(), extension);
    std::fs::write(dir.join(&name), bytes).map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(Path::new(&root));
    Ok(format!("![[{}]]", name))
}

#[derive(serde::Serialize, Debug)]
struct StoredAttachment {
    name: String,
    embed: String,
}

use pictures::EXTENSIONS as IMAGE_EXTS;

/// Find a filename of the form `stem.ext` (or `stem N.ext` for `N >= 2`) that
/// does not already exist in `dir`.
fn dedupe_in(dir: &Path, stem: &str, ext: &str) -> String {
    let mut name = if ext.is_empty() { stem.to_string() } else { format!("{}.{}", stem, ext) };
    let mut n = 2;
    while dir.join(&name).exists() {
        name = if ext.is_empty() { format!("{} {}", stem, n) } else { format!("{} {}.{}", stem, n, ext) };
        n += 1;
    }
    name
}

fn store_attachment_impl(root: &Path, src: &Path) -> Result<StoredAttachment, String> {
    if !src.is_file() {
        return Err(format!("File not found: {}", src.display()));
    }
    let dir = attachment_dir(root)?;
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = dedupe_in(&dir, &stem, &ext);
    std::fs::copy(src, dir.join(&name)).map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(root);
    let embed = if IMAGE_EXTS.contains(&ext.as_str()) { format!("![[{}]]", name) } else { format!("[[{}]]", name) };
    Ok(StoredAttachment { name, embed })
}

#[tauri::command]
fn store_attachment(root: String, src_path: String) -> Result<StoredAttachment, String> {
    store_attachment_impl(Path::new(&root), Path::new(&src_path))
}

/// Derive a filename for a downloaded URL, falling back to a timestamped
/// name and a content-type-derived extension when the URL path is
/// uninformative.
/// Minimal percent-decoding for URL path segments (%20 → space, etc.).
/// Invalid sequences are kept literally; only valid UTF-8 results are used.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16)),
                bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16)),
            ) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn ext_for_content_type(content_type: Option<&str>) -> Option<&'static str> {
    match content_type.map(|c| c.split(';').next().unwrap_or(c).trim()) {
        Some("image/jpeg") => Some("jpg"),
        Some("image/png") => Some("png"),
        Some("image/gif") => Some("gif"),
        Some("image/webp") => Some("webp"),
        Some("image/svg+xml") => Some("svg"),
        Some("image/bmp") => Some("bmp"),
        Some("application/pdf") => Some("pdf"),
        _ => None,
    }
}

async fn fetch_url_bytes(url: &str) -> Result<(Vec<u8>, Option<String>, Option<String>), String> {
    let resp = reqwest::Client::new()
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let content_type = resp.headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let server_name = resp.headers()
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.split("filename=")
                .nth(1)
                .map(|f| f.trim_matches(|c| c == '"' || c == '\'' || c == ';').to_string())
        });

    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    Ok((bytes.to_vec(), content_type, server_name))
}

fn url_attachment_name(url: &str, content_type: Option<&str>, server_name: Option<&str>) -> String {
    // Content-Disposition filename is the authoritative original name.
    if let Some(n) = server_name {
        let n = n.trim();
        if !n.is_empty() {
            return n.to_string();
        }
    }
    let path_part = url.split('?').next().unwrap_or(url).split('#').next().unwrap_or(url);
    let last = path_part.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let last = percent_decode(last);
    let last = last.replace(['/', '\\'], "_");
    let mut name = if last.is_empty() || last.contains("://") {
        format!("Downloaded {}", chrono_stamp())
    } else {
        last
    };
    // Ensure the extension reflects the actual content: append one when the
    // name has none; the URL-derived extension is kept when present (it is
    // part of the original filename).
    if !name.contains('.') {
        name = format!("{}.{}", name, ext_for_content_type(content_type).unwrap_or("bin"));
    }
    name
}

#[tauri::command]
async fn store_url_attachment(root: String, url: String) -> Result<StoredAttachment, String> {
    let (bytes, ctype, server_name) = fetch_url_bytes(&url).await?;
    let name0 = url_attachment_name(&url, ctype.as_deref(), server_name.as_deref());
    let rootp = Path::new(&root);
    let dir = attachment_dir(rootp)?;
    let (stem, ext) = match name0.rsplit_once('.') { Some((s, e)) => (s.to_string(), e.to_string()), None => (name0.clone(), String::new()) };
    let name = dedupe_in(&dir, &stem, &ext);
    std::fs::write(dir.join(&name), bytes).map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(rootp);
    let e = name.rsplit('.').next().unwrap_or("").to_lowercase();
    let embed = if IMAGE_EXTS.contains(&e.as_str()) { format!("![[{}]]", name) } else { format!("[[{}]]", name) };
    Ok(StoredAttachment { name, embed })
}

/// An external (non-vault) link target found in a note: a URL, image URL,
/// or `file://` reference that could be localized into the vault.
#[derive(serde::Serialize, Debug)]
struct ExtLink {
    link: String,
    kind: String,
}

/// Scan `note` for `[text](target)` / `![alt](target)` constructs whose
/// target is an external `http(s)://` or `file://` URL (vault-internal
/// wikilinks and relative paths are excluded). Duplicate targets are
/// collapsed to a single entry.
fn scan_external_links_impl(_root: &Path, note: &Path) -> Result<Vec<ExtLink>, String> {
    let src = std::fs::read_to_string(note).map_err(|e| e.to_string())?;
    let mut out: Vec<ExtLink> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Markdown links/images: ![alt](target) and [text](target)
    let mut i = 0;
    while let Some(open) = src[i..].find("](") {
        let start = i + open + 2;
        if let Some(close) = src[start..].find(')') {
            let target =
                src[start..start + close].split_whitespace().next().unwrap_or("").to_string();
            i = start + close + 1;
            // `start - 2` is the `]` that opens `](`; walk back through
            // nested brackets (e.g. `[a[b]](url)`) to find its true match.
            let is_image = find_matching_open_bracket(&src, start - 2)
                .map(|b| b > 0 && src.as_bytes()[b - 1] == b'!')
                .unwrap_or(false);
            let kind = if target.starts_with("http://") || target.starts_with("https://") {
                let clean = target.split('?').next().unwrap_or(&target);
                let ext = clean.rsplit('.').next().unwrap_or("").to_lowercase();
                if is_image || IMAGE_EXTS.contains(&ext.as_str()) { "image_url" } else { "url" }
            } else if target.starts_with("file://") {
                "file"
            } else {
                continue;
            };
            if seen.insert(target.clone()) {
                out.push(ExtLink { link: target, kind: kind.into() });
            }
        } else {
            break;
        }
    }
    Ok(out)
}

/// Convert a `file://` (or `file://localhost/...`) URL to a filesystem
/// path. Percent-decoding is intentionally out of scope: paths containing
/// `%xx` escapes are not currently supported.
fn file_url_to_path(url: &str) -> &str {
    let rest = url.trim_start_matches("file://");
    rest.strip_prefix("localhost").unwrap_or(rest)
}

/// Resolve `link` + `action` (`store` | `convert`) to the wikilink/embed
/// text that should replace it in the note.
async fn localize_target(root: &Path, link: &str, action: &str) -> Result<String, String> {
    match (action, link) {
        ("store", l) if l.starts_with("file://") => {
            let p = file_url_to_path(l);
            Ok(store_attachment_impl(root, Path::new(p))?.embed)
        }
        ("store", l) => Ok(store_url_attachment(root.display().to_string(), l.to_string()).await?.embed),
        ("convert", l) => {
            let conv = if l.starts_with("file://") {
                convert_file_to_markdown(file_url_to_path(l).to_string()).await?
            } else {
                convert_url_to_markdown(l.to_string()).await?
            };
            let path = save_markdown_to_imports(root, &conv.suggested_name, &conv.markdown)?;
            let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(format!("[[{}]]", title))
        }
        _ => Err(format!("Unknown action: {}", action)),
    }
}

/// Walk backward from `close_pos` (the byte index of a `]`) tracking
/// bracket depth to find the index of its matching `[`, correctly skipping
/// over nested brackets such as the inner `[b]` in `[a[b]](url)`.
fn find_matching_open_bracket(s: &str, close_pos: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = close_pos;
    loop {
        match bytes[i] {
            b']' => depth += 1,
            b'[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// Find every `[text](link ...)` / `![alt](link ...)` construct in `src`
/// whose target (the first whitespace-separated token inside the parens,
/// same extraction as `scan_external_links_impl`) equals `link` exactly —
/// so a title-bearing form like `[t](url "title")` matches, but a longer
/// URL that merely starts with `link` does not. Returns the byte range of
/// the whole construct (from `[`/`![` through the closing `)`), in
/// left-to-right order.
fn find_link_occurrences(src: &str, link: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(open) = src[i..].find("](") {
        let start = i + open + 2;
        let Some(close) = src[start..].find(')') else { break };
        let end = start + close + 1;
        let target = src[start..start + close].split_whitespace().next().unwrap_or("");
        if target == link {
            // `start - 2` is the byte index of the `]` that opens `](`.
            if let Some(bracket_open) = find_matching_open_bracket(src, start - 2) {
                let bang = bracket_open > 0 && src.as_bytes()[bracket_open - 1] == b'!';
                let range_start = if bang { bracket_open - 1 } else { bracket_open };
                out.push((range_start, end));
            }
        }
        i = end;
    }
    out
}

/// Replace every `[text](link)` / `![alt](link)` occurrence in `note`
/// (including title-bearing forms like `[text](link "title")`) with the
/// localized wikilink/embed produced by `action`, and persist the updated
/// source. Returns the full updated note text.
///
/// Verifies at least one occurrence exists *before* calling
/// `localize_target`, so a link that isn't actually present in the note
/// never triggers the store/convert side effect (network fetch, file copy,
/// or Imports write).
async fn localize_link_impl(root: &Path, note: &Path, link: &str, action: &str) -> Result<String, String> {
    let src = std::fs::read_to_string(note).map_err(|e| e.to_string())?;
    if find_link_occurrences(&src, link).is_empty() {
        return Err("link not found in note".into());
    }
    let replacement = localize_target(root, link, action).await?;
    // `replacement` is always a wikilink (`[[...]]` / `![[...]]`) and can
    // never itself contain a `](` construct, so re-scanning after each
    // replacement strictly shrinks the occurrence count and this loop
    // terminates.
    let mut updated = src;
    while let Some(&(start, end)) = find_link_occurrences(&updated, link).first() {
        updated.replace_range(start..end, &replacement);
    }
    std::fs::write(note, &updated).map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(root);
    Ok(updated)
}

#[tauri::command]
fn scan_external_links(root: String, note_path: String) -> Result<Vec<ExtLink>, String> {
    scan_external_links_impl(Path::new(&root), Path::new(&note_path))
}

#[tauri::command]
async fn localize_link(root: String, note_path: String, link: String, action: String) -> Result<String, String> {
    localize_link_impl(Path::new(&root), Path::new(&note_path), &link, &action).await
}

fn chrono_stamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{}", secs)
}

fn base64_decode(data: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in data.as_bytes() {
        if b == b'=' || b == b'\n' || b == b'\r' {
            continue;
        }
        let v = TABLE.iter().position(|&t| t == b)? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// Tag names for the editor's `#` autocomplete.
#[tauri::command]
fn tag_list(root: String) -> Result<Vec<String>, String> {
    let idx = obsidian_vault::get_index(Path::new(&root)).map_err(|e| e.to_string())?;
    let mut tags: Vec<String> = idx.tags.keys().cloned().collect();
    tags.sort();
    Ok(tags)
}

// ---- Intelligence (Phase 9) ----

/// Notes similar to the given one, ranked by TF-cosine over the vault.
#[tauri::command]
async fn related_notes(root: String, path: String) -> Result<serde_json::Value, String> {
    use to_markdown_mcp::knowledge;
    let idx = obsidian_vault::get_index(Path::new(&root)).map_err(|e| e.to_string())?;
    let target_rel = vault_rel(&root, &path);
    let target = convert_any_to_markdown(Path::new(&path)).map_err(|e| e.to_string())?;
    let ttf = knowledge::term_frequencies(&target);
    let mut results: Vec<(String, f64)> = idx
        .notes
        .keys()
        .filter(|p| Some(p.as_str()) != target_rel.as_deref())
        .filter_map(|p| {
            let content = std::fs::read_to_string(Path::new(&root).join(p)).ok()?;
            let score = knowledge::cosine_similarity(&ttf, &knowledge::term_frequencies(&content));
            (score > 0.0).then_some((p.clone(), score))
        })
        .collect();
    results.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    results.truncate(8);
    Ok(serde_json::json!(results
        .into_iter()
        .map(|(p, s)| serde_json::json!({"path": p, "score": s}))
        .collect::<Vec<_>>()))
}

/// Vector-similarity search over the vault, using the persistent
/// `.tomarkdown` embedding index (hashed-vector fallback without a model).
#[tauri::command]
async fn semantic_search(root: String, query: String) -> Result<serde_json::Value, String> {
    use to_markdown_mcp::embeddings;
    let rootp = PathBuf::from(&root);
    let idx = obsidian_vault::get_index(&rootp).map_err(|e| e.to_string())?;
    let sources: Vec<PathBuf> = idx.notes.keys().map(|p| rootp.join(p)).collect();
    let mut embedder = embeddings::default_embedder();
    let mut vindex = embeddings::VectorIndex::load(&rootp);
    vindex
        .update(&sources, embedder.as_mut(), |p| convert_any_to_markdown(p).ok())
        .map_err(|e| e.to_string())?;
    let _ = vindex.save(&rootp);
    let qv = embedder.embed(std::slice::from_ref(&query)).map_err(|e| e.to_string())?;
    let hits: Vec<serde_json::Value> = vindex
        .rank(&qv[0])
        .into_iter()
        .filter(|(_, _, s)| *s > 0.0)
        .take(12)
        .map(|(source, chunk, score)| {
            let snippet: String = chunk.text.chars().take(160).collect();
            serde_json::json!({
                "path": source,
                "heading": chunk.heading_path.join(" › "),
                "score": score,
                "snippet": snippet,
            })
        })
        .collect();
    Ok(serde_json::json!(hits))
}

/// Store/clear the Anthropic API key for this process (enables ai actions).
#[tauri::command]
fn set_api_key(key: String) {
    if key.trim().is_empty() {
        std::env::remove_var("ANTHROPIC_API_KEY");
    } else {
        std::env::set_var("ANTHROPIC_API_KEY", key.trim());
    }
}

/// Claude-backed actions on the open document (needs the API key).
#[tauri::command]
async fn ai_action(kind: String, content: String, extra: Option<String>) -> Result<String, String> {
    use to_markdown_mcp::llm;
    if llm::api_key().is_none() {
        return Err("No Anthropic API key. Add one in Settings (⌘,) to enable AI actions.".to_string());
    }
    let doc: String = content.chars().take(40_000).collect();
    let (system, prompt, max_tokens) = match kind.as_str() {
        "summarize" => (
            "You summarize documents faithfully and concisely in Markdown.",
            format!("Summarize the following document. Lead with a one-paragraph TL;DR, then key points as bullets.\n\n---\n{}", doc),
            700,
        ),
        "tag" => (
            "You suggest topical tags for notes.",
            format!("Suggest 3-8 topical tags for this document as a single line of #kebab-case tags, nothing else.\n\n---\n{}", doc),
            120,
        ),
        "translate" => (
            "You translate documents preserving all Markdown structure.",
            format!("Translate the following document to {}. Preserve Markdown exactly.\n\n---\n{}", extra.as_deref().unwrap_or("English"), doc),
            4000,
        ),
        "review" => (
            "You review documents: you say what to improve and why, precisely and kindly, in Markdown and in the language of the document.",
            format!("Review the following document. Say in one sentence what it is about. Then list, most important first, what is unclear, missing, repeated or badly ordered, quoting the place, and how to improve it. Do not rewrite it.\n\n---\n{}", doc),
            1500,
        ),
        "topics" => (
            "You help people keep a collection of notes in order. You answer in Markdown.",
            format!("These are the key terms and the topics of a collection of notes, with the number of notes. Describe in a few sentences what the collection is about, then suggest a short set of tags or folders for it, and name topics that overlap or look incomplete.\n\n---\n{}", doc),
            1500,
        ),
        "ask" => (
            "You answer questions grounded strictly in the provided document. Say so when the document doesn't contain the answer.",
            format!("Document:\n---\n{}\n---\n\nQuestion: {}", doc, extra.as_deref().unwrap_or("Summarize this.")),
            900,
        ),
        other => return Err(format!("Unknown AI action: {}", other)),
    };
    let model = llm::resolve_model(None);
    llm::complete(&prompt, Some(system), &model, max_tokens)
        .await
        .map_err(|e| e.to_string())
}

// ---- Phase B: document stats & hover peek ----

/// Document statistics: reading ease, sentences and top words.
#[tauri::command]
async fn doc_stats(content: String, path: String) -> Result<serde_json::Value, String> {
    blocking(move || Ok(text_analysis::statistics(&content, &path))).await
}

/// Rendered snippet of a wikilink target, for the hover page-preview.
/// Resolves relative to `from` (the note being read); broken links and
/// non-Markdown targets return an informational preview instead of an error
/// so every hover shows something.
#[tauri::command]
async fn peek_note(root: String, target: String, from: Option<String>) -> Result<serde_json::Value, String> {
    let rootp = PathBuf::from(&root);
    let idx = obsidian_vault::get_index(&rootp).map_err(|e| e.to_string())?;
    let from_rel = from.as_deref().and_then(|f| vault_rel(&root, f));
    let rel = match obsidian_vault::resolve_target(&idx, &target, from_rel.as_deref()) {
        obsidian_vault::Resolution::Resolved(r) => r,
        obsidian_vault::Resolution::Ambiguous(mut c) => {
            c.sort_by_key(|p| p.len());
            match c.into_iter().next() {
                Some(r) => r,
                None => return Ok(peek_missing(&target)),
            }
        }
        obsidian_vault::Resolution::Broken => return Ok(peek_missing(&target)),
    };
    let abs = rootp.join(&rel);
    let is_md = abs.extension().and_then(|e| e.to_str()).is_none_or(|e| e == "md");
    if !is_md {
        // Non-note target (canvas, attachment, ...): show basic file info.
        let size = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);
        return Ok(serde_json::json!({
            "path": rel,
            "html": format!(
                "<em>{} — {:.1} KB. Click the link to open it.</em>",
                abs.extension().and_then(|e| e.to_str()).unwrap_or("file"),
                size as f64 / 1024.0
            ),
            "truncated": false,
        }));
    }
    let content = std::fs::read_to_string(&abs).map_err(|e| e.to_string())?;
    let (_, body) = to_markdown_mcp::obsidian::frontmatter::split(&content);
    let snippet: String = body.lines().take(30).collect::<Vec<_>>().join("\n");
    let opts = RenderOpts { file_dir: abs.parent(), vault_root: Some(&rootp) };
    Ok(serde_json::json!({
        "path": rel,
        "html": render_note(&snippet, &opts, 1),
        "truncated": body.lines().count() > 30,
    }))
}

fn peek_missing(target: &str) -> serde_json::Value {
    serde_json::json!({
        "path": "not found",
        "html": format!("<em>No note found for “{}”.</em>", target.replace('<', "&lt;")),
        "truncated": false,
    })
}

// ---- Phase C: vault workflows ----

/// Open (or create) today's daily note per the vault's daily-notes config.
#[tauri::command]
fn daily_note(root: String) -> Result<String, String> {
    let rootp = Path::new(&root);
    let cfg = to_markdown_mcp::obsidian::config::read_config(rootp).unwrap_or_default();
    let fmt = to_markdown_mcp::obsidian::config::moment_to_chrono(
        cfg.daily_notes_format.as_deref().unwrap_or("YYYY-MM-DD"),
    );
    let name = chrono::Local::now().format(&fmt).to_string();
    let folder = cfg.daily_notes_folder.unwrap_or_default();
    let rel = if folder.is_empty() {
        format!("{}.md", name)
    } else {
        format!("{}/{}.md", folder.trim_end_matches('/'), name)
    };
    let abs = rootp.join(&rel);
    if abs.is_file() {
        return Ok(abs.to_string_lossy().into_owned());
    }
    let v = vault_tools::create_note_from_template(rootp, None, None, true).map_err(|e| e.to_string())?;
    obsidian_vault::invalidate(rootp);
    let rel = v["created"].as_str().ok_or("create returned no path")?;
    Ok(rootp.join(rel).to_string_lossy().into_owned())
}

/// Markdown templates in the vault's configured templates folder.
#[tauri::command]
fn list_templates(root: String) -> Vec<String> {
    let rootp = Path::new(&root);
    let Ok(cfg) = to_markdown_mcp::obsidian::config::read_config(rootp) else { return Vec::new() };
    let Some(folder) = cfg.templates_folder else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(rootp.join(&folder)) else { return Vec::new() };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("md") {
                return None;
            }
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            Some(format!("{}/{}", folder.trim_end_matches('/'), stem))
        })
        .collect();
    out.sort();
    out
}

#[tauri::command]
fn new_folder(path: String) -> Result<(), String> {
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())
}

/// Move files and folders to a folder of the vault. Without `apply`, only
/// tells what would happen.
#[tauri::command]
async fn move_items(app: tauri::AppHandle, root: String, paths: Vec<String>, folder: String, create: bool, apply: bool) -> Result<move_items::Report, String> {
    use tauri::Manager;
    let backups = app.path().app_data_dir().map_err(|e| e.to_string())?.join("edit-backups");
    blocking(move || {
        let root = Path::new(&root);
        if !apply { return move_items::preview(root, &paths, &folder, create); }
        let result = move_items::move_items(root, &paths, &folder, create, &backups);
        obsidian_vault::invalidate(root);
        result
    }).await
}

/// Give a file or folder another name. Without `links`, only that: for files
/// that are not in a vault.
#[tauri::command]
async fn rename_item(app: tauri::AppHandle, root: String, path: String, name: String, links: bool) -> Result<move_items::Report, String> {
    use tauri::Manager;
    let backups = app.path().app_data_dir().map_err(|e| e.to_string())?.join("edit-backups");
    blocking(move || {
        let root = Path::new(&root);
        let result = move_items::rename(root, &path, &name, links, &backups);
        obsidian_vault::invalidate(root);
        result
    }).await
}

#[tauri::command]
async fn undo_move(root: String) -> Result<move_items::Report, String> {
    blocking(move || {
        let result = move_items::undo(Path::new(&root));
        obsidian_vault::invalidate(Path::new(&root));
        result
    }).await
}

/// Delete a file or directory (frontend confirms first).
#[tauri::command]
fn delete_path(path: String, vault_root: Option<String>) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let result = if p.is_dir() {
        std::fs::remove_dir_all(&p)
    } else {
        std::fs::remove_file(&p)
    };
    if let Some(root) = vault_root {
        obsidian_vault::invalidate(Path::new(&root));
    }
    result.map_err(|e| e.to_string())
}

/// Read the macOS drag pasteboard right after a drop. Browser image drags
/// (Safari/Chrome) reach Tauri with empty `paths` because the "file" is a
/// promise, not a file on disk — but the drag pasteboard still carries the
/// image's URL (and often a plain-text fallback). Returns the first http(s)
/// URL found, if any.
#[cfg(target_os = "macos")]
#[tauri::command]
fn read_drag_pasteboard(app: tauri::AppHandle) -> Result<DragPasteboard, String> {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        use objc2_app_kit::{
            NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypePNG, NSPasteboardTypeString,
            NSPasteboardTypeTIFF, NSPasteboardTypeURL,
        };
        let pb = unsafe { NSPasteboard::pasteboardWithName(NSPasteboardNameDrag) };
        let mut out = DragPasteboard::default();
        if let Some(types) = pb.types() {
            out.types = types.iter().map(|t| t.to_string()).collect();
        }
        for ty in [unsafe { NSPasteboardTypeURL }, unsafe { NSPasteboardTypeString }] {
            if let Some(s) = pb.stringForType(ty) {
                let s = s.to_string();
                let s = s.trim().to_string();
                if s.starts_with("http://") || s.starts_with("https://") {
                    out.url = Some(s);
                    break;
                }
            }
        }
        // Rendered image data (browsers put a PNG/TIFF of the dragged image on
        // the pasteboard even when the "file" is only a promise).
        for (ty, ext) in
            [(unsafe { NSPasteboardTypePNG }, "png"), (unsafe { NSPasteboardTypeTIFF }, "tiff")]
        {
            if let Some(data) = pb.dataForType(ty) {
                out.image_base64 = Some(base64_encode(&data.to_vec()));
                out.image_ext = Some(ext.into());
                break;
            }
        }
        let _ = tx.send(out);
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

#[derive(serde::Serialize, Default, Debug)]
struct DragPasteboard {
    url: Option<String>,
    image_base64: Option<String>,
    image_ext: Option<String>,
    types: Vec<String>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn read_drag_pasteboard() -> Result<DragPasteboard, String> {
    Ok(DragPasteboard::default())
}

fn debug_log_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("debug.log"))
}

/// Append one line to the persistent debug log (for bug reports).
#[tauri::command]
fn debug_log(app: tauri::AppHandle, line: String) -> Result<String, String> {
    use std::io::Write;
    let path = debug_log_file(&app)?;
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    writeln!(f, "{} {}", ts, line).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn debug_log_path(app: tauri::AppHandle) -> Result<String, String> {
    debug_log_file(&app).map(|p| p.display().to_string())
}

#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg("-R").arg(&path).status();
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("xdg-open")
        .arg(Path::new(&path).parent().unwrap_or(Path::new("/")))
        .status();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("explorer").arg("/select,").arg(&path).status();
    status.map_err(|e| e.to_string()).and_then(|s| {
        s.success().then_some(()).ok_or_else(|| "could not reveal file".to_string())
    })
}

/// Notes that mention this note's title or aliases in plain text without
/// linking to it (Obsidian's "unlinked mentions").
#[tauri::command]
async fn unlinked_mentions(root: String, path: String) -> Result<serde_json::Value, String> {
    let rootp = PathBuf::from(&root);
    let idx = obsidian_vault::get_index(&rootp).map_err(|e| e.to_string())?;
    let rel = vault_rel(&root, &path).ok_or("File is outside the vault")?;
    let meta = idx.notes.get(&rel).ok_or("Not an indexed note")?;
    let mut needles: Vec<String> = vec![meta.title.to_lowercase()];
    needles.extend(meta.aliases.iter().map(|a| a.to_lowercase()));
    let linked: std::collections::HashSet<&str> = idx
        .backlinks
        .get(&rel)
        .map(|b| b.iter().map(|l| l.from.as_str()).collect())
        .unwrap_or_default();
    let mut hits = Vec::new();
    for other in idx.notes.keys() {
        if other == &rel || linked.contains(other.as_str()) {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(rootp.join(other)) else { continue };
        for (i, line) in content.lines().enumerate() {
            let ll = line.to_lowercase();
            if needles.iter().any(|n| ll.contains(n.as_str())) && !line.contains("[[") {
                hits.push(serde_json::json!({
                    "note": other,
                    "line": i + 1,
                    "context": line.trim().chars().take(120).collect::<String>(),
                }));
                break; // one mention per note is enough for the panel
            }
        }
        if hits.len() >= 20 {
            break;
        }
    }
    Ok(serde_json::json!(hits))
}

// ---- Phase E: exports, menu, OS open events ----

#[tauri::command]
async fn export_docx(app: tauri::AppHandle, title: String, md: String) -> Result<Option<String>, String> {
    let Some(dest) = app
        .dialog()
        .file()
        .set_file_name(format!("{}.docx", title.trim_end_matches(".md")))
        .add_filter("Word document", &["docx"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = dest.into_path().map_err(|e| e.to_string())?;
    let bytes = export::markdown_to_docx(&md, title.trim_end_matches(".md"))?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

#[tauri::command]
async fn export_rtf(app: tauri::AppHandle, title: String, md: String) -> Result<Option<String>, String> {
    let Some(dest) = app
        .dialog()
        .file()
        .set_file_name(format!("{}.rtf", title.trim_end_matches(".md")))
        .add_filter("Rich Text", &["rtf"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = dest.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, export::markdown_to_rtf(&md, title.trim_end_matches(".md")))
        .map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

/// Files handed to the app by the OS (Finder double-click, CLI args) before
/// the frontend was listening.
#[derive(Default)]
struct PendingOpens(Mutex<Vec<String>>);

#[tauri::command]
fn take_pending_opens(state: tauri::State<PendingOpens>) -> Vec<String> {
    std::mem::take(&mut *state.0.lock().unwrap())
}

fn build_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{AboutMetadataBuilder, Menu, MenuItem, PredefinedMenuItem, Submenu};
    let about_metadata = AboutMetadataBuilder::new()
        .name(Some("toMarkdown Viewer"))
        .version(Some(env!("CARGO_PKG_VERSION")))
        .authors(Some(vec!["Carlo Magno Global".to_string()]))
        .comments(Some("Desktop Markdown/vault viewer for toMarkdownMCP"))
        .copyright(Some("© 2026 Carlo Magno Global"))
        .license(Some(include_str!("../LICENSE")))
        .website(Some("https://github.com/carlomagnoglobal/toMarkdown-viewer"))
        .website_label(Some("GitHub Repository"))
        .build();
    let app_menu = Submenu::with_items(app, "toMarkdown", true, &[
        &PredefinedMenuItem::hide(app, None)?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "exit", "Exit", true, Some("CmdOrCtrl+Q"))?,
    ])?;
    // Cmd+H hides the app on a Mac, so Replace is Cmd+Option+F there.
    let mac = cfg!(target_os = "macos");
    let file = Submenu::with_items(app, "File", true, &[
        &MenuItem::with_id(app, "open-folder", "Open Folder…", true, Some("CmdOrCtrl+Shift+O"))?,
        &MenuItem::with_id(app, "open-file", "Open File…", true, Some("CmdOrCtrl+Alt+O"))?,
        &MenuItem::with_id(app, "new-note", "New Note", true, Some("CmdOrCtrl+N"))?,
        &MenuItem::with_id(app, "new-text", "New Text Document", true, Some("CmdOrCtrl+Alt+M"))?,
        &MenuItem::with_id(app, "new-rtf", "New Rich Text Document", true, Some("CmdOrCtrl+Alt+N"))?,
        &MenuItem::with_id(app, "new-html", "New Web Page", true, Some("CmdOrCtrl+Shift+N"))?,
        &MenuItem::with_id(app, "daily-note", "Daily Note", true, Some("CmdOrCtrl+D"))?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "save", "Save", true, Some("CmdOrCtrl+S"))?,
        &MenuItem::with_id(app, "duplicate", "Duplicate File", true, Some("CmdOrCtrl+Shift+S"))?,
        &MenuItem::with_id(app, "rename", "Rename…", true, Some("F2"))?,
        &MenuItem::with_id(app, "move", "Move to Folder…", true, Some("CmdOrCtrl+Shift+M"))?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "export-html", "Export HTML…", true, Some("CmdOrCtrl+Shift+H"))?,
        &MenuItem::with_id(app, "export-docx", "Export DOCX…", true, Some("CmdOrCtrl+Shift+D"))?,
        &MenuItem::with_id(app, "export-rtf", "Export RTF…", true, Some(if mac { "Cmd+Alt+E" } else { "Ctrl+Alt+F" }))?,
        &MenuItem::with_id(app, "print", "Print / PDF…", true, Some("CmdOrCtrl+P"))?,
    ])?;
    let edit = Submenu::with_items(app, "Edit", true, &[
        &PredefinedMenuItem::undo(app, None)?,
        &PredefinedMenuItem::redo(app, None)?,
        &PredefinedMenuItem::separator(app)?,
        &PredefinedMenuItem::cut(app, None)?,
        &PredefinedMenuItem::copy(app, None)?,
        &PredefinedMenuItem::paste(app, None)?,
        &PredefinedMenuItem::select_all(app, None)?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "find", "Find…", true, Some("CmdOrCtrl+F"))?,
        &MenuItem::with_id(app, "find-next", "Find Next", true, Some("F3"))?,
        &MenuItem::with_id(app, "find-previous", "Find Previous", true, Some("Shift+F3"))?,
        &MenuItem::with_id(app, "replace", "Find and Replace…", true, Some(if mac { "Cmd+Alt+F" } else { "Ctrl+H" }))?,
    ])?;
    let view = Submenu::with_items(app, "View", true, &[
        &MenuItem::with_id(app, "mode-read", "Reading", true, Some("CmdOrCtrl+Shift+R"))?,
        &MenuItem::with_id(app, "mode-live", "Live Editing", true, Some("CmdOrCtrl+E"))?,
        &MenuItem::with_id(app, "mode-split", "Split Source", true, Some("CmdOrCtrl+Shift+E"))?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "sidebar", "Toggle Sidebar", true, Some("CmdOrCtrl+Shift+B"))?,
        &MenuItem::with_id(app, "sidebar-wider", "Wider Sidebar", true, Some("Alt+Shift+Right"))?,
        &MenuItem::with_id(app, "sidebar-narrower", "Narrower Sidebar", true, Some("Alt+Shift+Left"))?,
        &MenuItem::with_id(app, "search", "Search in Vault", true, Some("CmdOrCtrl+Shift+F"))?,
        &MenuItem::with_id(app, "graph", "Graph", true, Some("CmdOrCtrl+Shift+G"))?,
        &MenuItem::with_id(app, "book", "Reading Mode (Pages)", true, Some("F9"))?,
        &MenuItem::with_id(app, "zen", "Zen Mode", true, Some("F11"))?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "theme-system", "Theme: System", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-light", "Theme: Light", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-dark", "Theme: Dark", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-sepia", "Theme: Sepia", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-rose", "Theme: Rose", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-blue", "Theme: Blue", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-darkblue", "Theme: Dark Blue", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-lightblue", "Theme: Light Blue", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-green", "Theme: Green", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-darkgreen", "Theme: Dark Green", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-lightgreen", "Theme: Light Green", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-gold", "Theme: Gold", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-silver", "Theme: Silver", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-darkrose", "Theme: Dark Rose", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-darkgold", "Theme: Dark Gold", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-darksilver", "Theme: Dark Silver", true, None::<&str>)?,
        &MenuItem::with_id(app, "theme-blacksilver", "Theme: Black Silver", true, None::<&str>)?,
    ])?;
    let window = Submenu::with_items(app, "Window", true, &[
        &PredefinedMenuItem::minimize(app, None)?,
        &PredefinedMenuItem::maximize(app, None)?,
        &PredefinedMenuItem::separator(app)?,
        &PredefinedMenuItem::about(app, Some("About toMarkdown Viewer"), Some(about_metadata))?,
    ])?;
    let settings = Submenu::with_items(app, "Settings", true, &[
        &MenuItem::with_id(app, "file-types", "File Types…", true, Some("CmdOrCtrl+Shift+Y"))?,
        &MenuItem::with_id(app, "settings", "Settings…", true, Some("CmdOrCtrl+,"))?,
        &MenuItem::with_id(app, "shortcuts", "Keyboard Shortcuts", true, Some("F1"))?,
    ])?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &view, &settings, &window])
}

/// Read a small text file (user CSS). Capped at 1MB.
#[tauri::command]
fn read_text_file(path: String) -> Result<String, String> {
    let p = PathBuf::from(&path);
    let size = std::fs::metadata(&p).map(|m| m.len()).map_err(|e| e.to_string())?;
    if size > 1024 * 1024 {
        return Err("File larger than 1MB".to_string());
    }
    std::fs::read_to_string(&p).map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
async fn pick_file(app: tauri::AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .blocking_pick_file()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
}

/// Result of converting an external file or URL to Markdown.
#[derive(Serialize)]
struct Converted {
    markdown: String,
    suggested_name: String,
    source: String,
}

fn slugify(s: &str) -> String {
    let slug: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let slug = slug.trim().to_string();
    if slug.is_empty() { "Imported".into() } else { slug.chars().take(80).collect() }
}

#[tauri::command]
async fn convert_file_to_markdown(path: String) -> Result<Converted, String> {
    let p = PathBuf::from(&path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported".into());
    let markdown = tauri::async_runtime::spawn_blocking(move || {
        convert_any_to_markdown(&p).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Converted { markdown, suggested_name: format!("{}.md", slugify(&stem)), source: path })
}

#[tauri::command]
async fn convert_url_to_markdown(url: String) -> Result<Converted, String> {
    use to_markdown_mcp::html_converter;
    use to_markdown_mcp::sources::{fetch_from_source, SourceType};
    let src = SourceType::from_string(&url).map_err(|e| e.to_string())?;
    if !matches!(src, SourceType::Url(_)) {
        return Err("Enter a full http(s):// URL.".into());
    }
    let html = fetch_from_source(&src).await.map_err(|e| e.to_string())?;
    let markdown =
        html_converter::html_to_markdown_with_metadata(&html, true).map_err(|e| e.to_string())?;
    let title = html_converter::extract_html_metadata(&html)
        .ok()
        .and_then(|m| m.get("title").cloned())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| {
            url.split("//").nth(1).and_then(|r| r.split('/').next()).unwrap_or("Imported").into()
        });
    Ok(Converted { markdown, suggested_name: format!("{}.md", slugify(&title)), source: url })
}

/// Write `markdown` into `<root>/Imports/`, deduping the filename derived
/// from `suggested_name` against any existing files there.
fn save_markdown_to_imports(root: &Path, suggested_name: &str, markdown: &str) -> Result<PathBuf, String> {
    let dir = root.join("Imports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base = suggested_name.trim_end_matches(".md");
    let mut path = dir.join(format!("{}.md", base));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{} {}.md", base, n));
        n += 1;
    }
    std::fs::write(&path, markdown).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Save converted markdown: into `<root>/Imports/` (deduped) or via Save As dialog.
#[tauri::command]
async fn save_import(
    app: tauri::AppHandle,
    root: Option<String>,
    suggested_name: String,
    markdown: String,
    pick: bool,
) -> Result<Option<String>, String> {
    if pick || root.is_none() {
        let Some(dest) = app
            .dialog()
            .file()
            .set_file_name(&suggested_name)
            .add_filter("Markdown", &["md"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = dest.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, markdown).map_err(|e| e.to_string())?;
        return Ok(Some(path.display().to_string()));
    }
    let path = save_markdown_to_imports(&PathBuf::from(root.unwrap()), &suggested_name, &markdown)?;
    Ok(Some(path.display().to_string()))
}

/// Text analysis of the vault, or of the part in `scope`. Starting another
/// one, or `cancel_vault_metrics`, stops it with the error "cancelled".
#[tauri::command]
async fn vault_metrics(app: tauri::AppHandle, root: String, scope: vault_metrics::Scope) -> Result<Vec<text_analysis::Section>, String> {
    use tauri::Manager;
    let run = vault_metrics::cancel();
    let name = format!("{:x}.json", md5::compute(&root));
    let history = app.path().app_data_dir().ok().map(|d| d.join("analysis-history").join(name));
    blocking(move || {
        vault_metrics::analyze(Path::new(&root), &scope, history.as_deref(), run, |done, total| {
            let _ = app.emit("vault-metrics-progress", (done, total));
        })
    })
    .await
}

#[tauri::command]
fn cancel_vault_metrics() {
    vault_metrics::cancel();
}

/// Text analysis of one document. `path` tells its format.
#[tauri::command]
async fn text_metrics(content: String, path: String) -> Result<Vec<text_analysis::Section>, String> {
    blocking(move || text_analysis::document(&content, &path)).await
}

/// What a document is about, compared with the vault.
#[tauri::command]
async fn key_terms(root: Option<String>, content: String, path: String) -> Result<text_analysis::Section, String> {
    blocking(move || Ok(corpus::document_key_terms(root.as_deref().map(Path::new), &content, &path))).await
}

/// `path`: a note against those like it. Otherwise the notes in `scope` against the others.
#[tauri::command]
async fn compare_text(root: String, path: Option<String>, name: String, scope: vault_metrics::Scope) -> Result<text_analysis::Section, String> {
    blocking(move || {
        let words = corpus::get(Path::new(&root));
        match path {
            Some(path) => corpus::compare_note(&words, &vault_rel(&root, &path).ok_or("The open file is not inside this vault")?.replace('\\', "/")),
            None => corpus::compare_part(&words, &name, &scope.chooser(Path::new(&root))?),
        }
    })
    .await
}

/// Words, language and reading ease of every note, to color the graph.
#[tauri::command]
async fn note_measures(root: String) -> Result<HashMap<String, (usize, &'static str, Option<f64>)>, String> {
    blocking(move || Ok(corpus::get(Path::new(&root)).notes.iter().map(|n| (n.path.clone(), (n.words, n.lang.name(), n.ease))).collect())).await
}

/// The exact number of Claude tokens, and the model that counts them so.
/// Sends the text to Anthropic: the window asks first.
#[tauri::command]
async fn claude_tokens(content: String) -> Result<(u64, String), String> {
    use to_markdown_mcp::llm;
    let key = llm::api_key().ok_or("No Anthropic API key. Add one in Settings (⌘,) to count tokens exactly.")?;
    let base = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| "https://api.anthropic.com".into());
    let model = llm::resolve_model(None);
    let body = serde_json::json!({ "model": model, "messages": [{ "role": "user", "content": content }] });
    let answer = reqwest::Client::new()
        .post(format!("{}/v1/messages/count_tokens", base.trim_end_matches('/')))
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = answer.status();
    let text = answer.text().await.map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    match value["input_tokens"].as_u64() {
        Some(n) if status.is_success() => Ok((n, model)),
        _ => Err(format!("Anthropic: {}", value["error"]["message"].as_str().map_or_else(|| status.to_string(), String::from))),
    }
}

/// Extensions the converter pipeline handles beyond plain Markdown.
#[tauri::command]
fn is_convertible(path: String) -> bool {
    let ext = Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "eml" | "epub" | "html"
                | "htm" | "xml" | "rss" | "atom" | "csv" | "tsv" | "json" | "yaml" | "yml"
                | "toml" | "rst" | "adoc" | "asciidoc" | "org" | "tex" | "webarchive"
        )
    )
}

#[derive(serde::Serialize, Debug)]
struct Span {
    start: usize,
    end: usize,
    kind: String,
}

fn highlight_spans(source: &str) -> Vec<Span> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut spans: Vec<Span> = Vec::new();
    let mut push = |range: std::ops::Range<usize>, kind: &str| {
        if range.start < range.end {
            spans.push(Span { start: range.start, end: range.end, kind: kind.into() });
        }
    };
    // Frontmatter is not markdown; detect it textually before parsing.
    let mut body_off = 0usize;
    if let Some(rest) = source.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---") {
            let after = 4 + end + 4;
            let fm_end = source[after..].find('\n').map(|n| after + n + 1).unwrap_or(source.len());
            push(0..fm_end, "frontmatter");
            body_off = fm_end;
        }
    }
    let body = &source[body_off..];
    // Wikilinks: pulldown-cmark doesn't know them; linear scan.
    let mut i = 0;
    while let Some(open) = body[i..].find("[[") {
        let s = i + open;
        match body[s..].find("]]") {
            Some(close) => {
                push(body_off + s..body_off + s + close + 2, "wikilink");
                i = s + close + 2;
            }
            None => break,
        }
    }
    for (event, range) in Parser::new_ext(body, Options::all()).into_offset_iter() {
        let r = body_off + range.start..body_off + range.end;
        match event {
            Event::Start(Tag::Heading { .. }) => push(r, "heading"),
            Event::Start(Tag::Emphasis) => push(r, "emphasis"),
            Event::Start(Tag::Strong) => push(r, "strong"),
            Event::Start(Tag::CodeBlock(_)) => push(r, "codeblock"),
            Event::Start(Tag::Link { .. }) | Event::Start(Tag::Image { .. }) => push(r, "link"),
            Event::Start(Tag::BlockQuote(_)) => push(r, "blockquote"),
            Event::Code(_) => push(r, "code"),
            Event::Start(Tag::Item) => {
                let text = &body[range.start..range.end];
                let marker_len = text.find(|c: char| !"-*+0123456789. \t".contains(c)).unwrap_or(0);
                let end = (r.start + marker_len).min(r.end);
                push(r.start..end, "list_marker");
            }
            _ => {}
        }
    }
    spans.sort_by_key(|s| (s.start, s.end));
    spans
}

#[tauri::command]
fn highlight_markdown(source: String) -> Vec<Span> {
    highlight_spans(&source)
}

// ---- Word Graph (Phase 10) ----

use crate::word_graph::{queries, db::WordGraphDb};

#[derive(Serialize)]
struct WordGraphNode {
    id: i32,
    word: String,
    frequency: i32,
}

#[derive(Serialize)]
struct WordGraphLink {
    source: i32,
    target: i32,
    weight: i32,
}

#[derive(Serialize)]
struct WordGraphResponse {
    nodes: Vec<WordGraphNode>,
    links: Vec<WordGraphLink>,
    last_updated: Option<String>,
}

#[tauri::command]
async fn word_graph_data(root: String) -> Result<WordGraphResponse, String> {
    let vault_path = std::path::Path::new(&root);
    eprintln!("[WORD_GRAPH] Fetching graph data for vault: {}", vault_path.display());

    let db = WordGraphDb::new(vault_path).map_err(|e| {
        eprintln!("[WORD_GRAPH] Failed to open database for data fetch: {}", e);
        e.to_string()
    })?;

    // Adaptive word limit
    let vault_size = crate::word_graph::indexer::find_markdown_files(vault_path).map_or(0, |f| f.len());
    let word_limit = (vault_size / 10).clamp(30, 100);

    let words = queries::get_top_words(&db, word_limit).map_err(|e| e.to_string())?;

    let word_ids: Vec<i32> = words.iter()
        .map(|(w, _)| {
            db.conn().query_row("SELECT id FROM words WHERE word = ?1", [w], |row| row.get(0))
        })
        .filter_map(|r| r.ok())
        .collect();

    let nodes: Vec<WordGraphNode> = words.into_iter().enumerate().map(|(idx, (word, freq))| {
        WordGraphNode {
            id: idx as i32,
            word,
            frequency: freq,
        }
    }).collect();

    let pairs = queries::get_word_pairs_for_graph(&db, &word_ids, 2)
        .map_err(|e| e.to_string())?;

    // Frequent words nearly all co-occur. Keep each word's strongest links
    // (pairs are sorted by count) so the graph is readable but connected.
    const LINKS_PER_WORD: usize = 3;
    let index_of: HashMap<i32, usize> = word_ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let mut link_counts = vec![0; word_ids.len()];
    let links: Vec<WordGraphLink> = pairs.into_iter().filter_map(|(w1_id, w2_id, count)| {
        let (source, target) = (*index_of.get(&w1_id)?, *index_of.get(&w2_id)?);
        if link_counts[source] >= LINKS_PER_WORD && link_counts[target] >= LINKS_PER_WORD {
            return None;
        }
        link_counts[source] += 1;
        link_counts[target] += 1;
        Some(WordGraphLink {
            source: source as i32,
            target: target as i32,
            weight: count,
        })
    }).collect();

    let last_updated = queries::get_last_updated_timestamp(&db).ok().flatten();
    eprintln!("[WORD_GRAPH] Successfully fetched {} nodes and {} links",
        nodes.len(), links.len());
    Ok(WordGraphResponse {
        nodes,
        links,
        last_updated,
    })
}

/// Rebuild the word index; resolves when indexing has finished.
#[tauri::command]
async fn index_vault_words(root: String) -> Result<(), String> {
    run_word_index(root, crate::word_graph::indexer::index_vault_full).await
}

#[tauri::command]
async fn delta_index_vault_words(root: String, changed_files: Vec<String>) -> Result<(), String> {
    run_word_index(root, move |db, vault_path| {
        let files: Vec<PathBuf> = changed_files.iter().map(|f| vault_path.join(f)).collect();
        crate::word_graph::indexer::index_vault_delta(db, vault_path, &files)
    })
    .await
}

/// Run an indexing job off the async runtime, one at a time.
async fn run_word_index(
    root: String,
    job: impl FnOnce(&WordGraphDb, &Path) -> anyhow::Result<()> + Send + 'static,
) -> Result<(), String> {
    static INDEXING: Mutex<()> = Mutex::new(());
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = INDEXING.lock().unwrap_or_else(|e| e.into_inner());
        let vault_path = Path::new(&root);
        WordGraphDb::new(vault_path)
            .and_then(|db| job(&db, vault_path))
            .map_err(|e| {
                eprintln!("[WORD_GRAPH] Indexing {} failed: {:#}", vault_path.display(), e);
                format!("{e:#}")
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn word_graph_notes(root: String, word: String) -> Result<Vec<String>, String> {
    let vault_path = std::path::Path::new(&root);
    let db = WordGraphDb::new(vault_path).map_err(|e| e.to_string())?;
    let notes = queries::get_notes_for_word(&db, &word).map_err(|e| e.to_string())?;
    Ok(notes)
}

fn main() {
    // With some graphics drivers WebKitGTK's shortcut for video only shows
    // black, while the sound and time go on. Before any thread starts.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_GST_DMABUF_SINK_DISABLED").is_none() {
        std::env::set_var("WEBKIT_GST_DMABUF_SINK_DISABLED", "1");
    }
    use tauri::Manager;

    // Initialize logging to default location
    let default_logs_root = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
    let _ = logging::init_logging(&default_logs_root);

    // Initialize default user preferences for VaultViewerState
    let default_prefs = UserPreferences {
        tab_mode: TabMode::Multi,
        theme: "light".to_string(),
        auto_restore_tabs: true,
        recycle_retention_days: 180,
        auto_save: true,
        show_toast: true,
        zoom_behavior: ZoomBehavior::ResetPerImage,
        mouse_wheel_zoom: true,
    };
    let vault_viewer_state = VaultViewerState::new(default_prefs);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("stay-in-app")
                .on_navigation(|_, url| may_navigate(url))
                .build(),
        )
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(WatchState::default())
        .manage(PendingOpens::default())
        .manage(Mutex::new(vault_viewer_state))
        .manage(Mutex::new(HashMap::<String, ZoomCalculator>::new()))
        .menu(build_menu)
        .on_menu_event(|app, event| {
            let _ = app.emit("menu-action", event.id().0.clone());
        })
        .setup(|app| {
            // Files passed as CLI arguments (Linux/Windows file associations).
            let args: Vec<String> = std::env::args()
                .skip(1)
                .filter(|a| Path::new(a).is_file())
                .collect();
            if !args.is_empty() {
                app.state::<PendingOpens>().0.lock().unwrap().extend(args);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_tree, open_file, view_binary, pick_folder, pick_file,
            watch_tree, watch_file, export_html, read_text_file,
            note_info, vault_overview, vault_search, vault_tasks,
            resolve_wikilink, resolve_link, graph_data, tag_graph, property_graph, token_graph, quick_list, wikilink_complete,
            read_source, save_file, render_markdown, render_wiki, render_latex, render_doclang, doclang_problems, latex_problems, latex_references, toggle_task, flip_task,
            create_note, set_frontmatter, paste_image, store_attachment, store_url_attachment, tag_list,
            scan_external_links, localize_link,
            related_notes, semantic_search, set_api_key, ai_action, syntax_css,
            doc_stats, peek_note,
            daily_note, list_templates, new_folder, delete_path, move_items, rename_item, undo_move,
            reveal_in_finder, unlinked_mentions, render_blocks,
            export_docx, export_rtf, take_pending_opens,
            convert_file_to_markdown, convert_url_to_markdown, save_import, is_convertible,
            text_metrics, key_terms, compare_text, note_measures, claude_tokens, topic_graph, highlight_markdown, highlight_source, open_external, vault_metrics, cancel_vault_metrics,
            file_stamp, save_document, backup_text, backup_file, read_rtf, parse_rtf, read_document,
            comic_pages, comic_page, is_cut_off, slides_rest, found_text, media_check, playlist_tracks, read_subtitles, font_info, save_picture, attachment_view, save_attachment, read_table, archive_report, archive_view, archive_extract, read_data, allow_page_assets, open_url, quit, new_file, debug_log, debug_log_path, read_drag_pasteboard,
            word_graph_data, index_vault_words, delta_index_vault_words, word_graph_notes,
            commands::file_ops::duplicate_file, commands::file_ops::create_markdown_note,
            commands::preview::get_file_preview,
            commands::recent::get_recent_files, commands::recent::update_recent_file,
            commands::search::search_files,
            commands::tab_commands::add_tab, commands::tab_commands::close_tab,
            commands::tab_commands::set_active_tab, commands::tab_commands::back_button,
            commands::tab_commands::get_tabs, commands::tab_commands::set_vault_root,
            commands::tab_commands::load_saved_tabs,
            commands::recycle_commands::delete_file, commands::recycle_commands::restore_file,
            commands::recycle_commands::permanently_delete, commands::recycle_commands::get_deleted_files,
            commands::recycle_commands::empty_recycle_bin,
            commands::clipboard_commands::copy_file,
            commands::settings_commands::get_preferences, commands::settings_commands::update_preferences,
            commands::image_commands::zoom_in, commands::image_commands::zoom_out,
            commands::image_commands::reset_zoom, commands::image_commands::fit_to_window,
            commands::image_commands::pan
        ])
        .build(tauri::generate_context!())
        .expect("error while building toMarkdown Viewer");
    app.run(|app_handle, event| {
        // Finder double-click / "Open With" on macOS.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = event {
            let paths: Vec<String> = urls
                .iter()
                .filter_map(|u| u.to_file_path().ok())
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            if !paths.is_empty() {
                app_handle
                    .state::<PendingOpens>()
                    .0
                    .lock()
                    .unwrap()
                    .extend(paths.clone());
                let _ = app_handle.emit("os-open-file", paths);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_markdown_spans_basic() {
        let spans = highlight_spans("# Title\n\nsome **bold** and `code`\n");
        let kind_at = |off: usize| spans.iter().find(|s| s.start <= off && off < s.end).map(|s| s.kind.as_str());
        assert_eq!(kind_at(0), Some("heading"));      // '#'
        assert_eq!(kind_at(14), Some("strong"));      // inside **bold**
        assert_eq!(kind_at(28), Some("code"));        // inside `code`
        assert!(spans.iter().all(|s| s.start < s.end));
    }

    #[test]
    fn highlight_markdown_spans_wikilink_and_fence() {
        let src = "see [[Other Note]]\n\n```rust\nfn x() {}\n```\n";
        let spans = highlight_spans(src);
        assert!(spans.iter().any(|s| s.kind == "wikilink" && &src[s.start..s.end] == "[[Other Note]]"));
        assert!(spans.iter().any(|s| s.kind == "codeblock"));
    }

    #[test]
    fn highlight_markdown_spans_frontmatter() {
        let src = "---\ntitle: X\n---\n# H\n";
        let spans = highlight_spans(src);
        assert!(spans.iter().any(|s| s.kind == "frontmatter" && s.start == 0));
    }

    fn fixture_vault() -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mini_vault")
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn wikilinks_become_clickable_anchors() {
        let root = PathBuf::from(fixture_vault());
        let opts = RenderOpts { file_dir: Some(&root), vault_root: Some(&root) };
        let html = render_note("See [[Note B|the second]] and [[Note A#Heading]].", &opts, 0);
        assert!(html.contains(r#"href="wikilink:Note%20B""#), "html: {}", html);
        assert!(html.contains(">the second<"));
        assert!(html.contains(r#"href="wikilink:Note%20A#Heading""#));
    }

    #[test]
    fn resolve_wikilink_finds_fixture_note() {
        let root = fixture_vault();
        let resolved = resolve_wikilink(root.clone(), "Note B".into(), format!("{}/Note A.md", root)).unwrap();
        assert!(resolved.ends_with("Note B.md"));
        assert!(resolve_wikilink(root, "No Such Note".into(), String::new()).is_err());
    }

    #[test]
    fn resolve_link_finds_files_like_obsidian() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("docs/sub")).unwrap();
        for f in ["root.md", "docs/a.md", "docs/sub/b b.md", "docs/pic.png", "docs/what?.md", "docs/sub/far.md"] {
            std::fs::write(dir.path().join(f), "x").unwrap();
        }
        let root = dir.path().display().to_string();
        let from = format!("{root}/docs/a.md");
        let file_url = format!("file://{root}/root.md");
        for (href, file) in [
            ("sub/b%20b.md#top", "docs/sub/b b.md"), ("./sub/../../root.md", "root.md"), ("/docs/pic.png", "docs/pic.png"),
            ("../root", "root.md"), ("what?.md", "docs/what?.md"), ("a.md?x=1", "docs/a.md"), ("far.md", "docs/sub/far.md"),
            (file_url.as_str(), "root.md"), (from.as_str(), "docs/a.md"),
        ] {
            assert_eq!(resolve_link(Some(root.clone()), href.into(), from.clone()).as_deref(), Ok(format!("{root}/{file}").as_str()), "{href}");
        }
        assert!(resolve_link(None, "../root.md".into(), from.clone()).unwrap().ends_with("root.md"));
        for href in ["gone.md", "sub", "", "?x"] {
            assert!(resolve_link(Some(root.clone()), href.into(), from.clone()).is_err(), "{href}");
        }
    }

    #[test]
    fn the_window_never_leaves_the_app_page() {
        for (url, allowed) in [
            ("tauri://localhost", true), ("tauri://localhost/index.html#part", true), ("http://tauri.localhost/", true),
            ("about:srcdoc", true), ("blob:tauri://localhost/123", true),
            ("tauri://localhost/other.md", false), ("http://tauri.localhost/docs/a.md", false), ("file:///etc/hostname", false),
        ] {
            assert_eq!(may_navigate(&url.parse().unwrap()), allowed, "{url}");
        }
    }

    #[test]
    fn graph_data_links_fixture_notes() {
        let root = fixture_vault();
        let g = tauri::async_runtime::block_on(graph_data(root.clone(), None)).unwrap();
        assert!(!g["nodes"].as_array().unwrap().is_empty());
        assert!(!g["links"].as_array().unwrap().is_empty());
        // Local graph keeps only the focused note's neighborhood.
        let local = tauri::async_runtime::block_on(graph_data(root.clone(), Some(format!("{}/Note A.md", root)))).unwrap();
        assert!(local["nodes"].as_array().unwrap().len() <= g["nodes"].as_array().unwrap().len());
    }

    #[test]
    #[cfg(unix)]
    fn save_file_keeps_mode_line_endings_and_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("run.sh");
        std::fs::write(&file, "a\r\nb\r\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = dir.path().join("link.sh");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let link_path = link.display().to_string();

        assert_eq!(read_source(link_path.clone()).unwrap(), "a\nb\n");
        save_file(link_path, "a\nb\nc\n".into(), None).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"a\r\nb\r\nc\r\n");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o755);
        assert!(link.symlink_metadata().unwrap().is_symlink());

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(save_file(file.display().to_string(), "x".into(), None).is_err());
        // No temp files are left behind.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn save_document_never_overwrites_an_unseen_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.md");
        let path = file.display().to_string();
        std::fs::write(&file, "one\r\n").unwrap();
        let save = |text: &str, expected: &str| save_document(path.clone(), text.into(), expected.into(), None);

        let stamp = save("two\n", "one\n").unwrap();
        assert_eq!(stamp, file_stamp(path.clone()).unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), b"two\r\n");

        std::fs::write(&file, "from a CLI\n").unwrap();
        assert_ne!(stamp, file_stamp(path.clone()).unwrap());
        assert_eq!(save("mine\n", "two\n").unwrap_err(), CHANGED_ON_DISK);
        assert_eq!(std::fs::read(&file).unwrap(), b"from a CLI\n");

        std::fs::remove_file(&file).unwrap();
        save("mine\n", "two\n").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"mine\n");
    }

    #[test]
    fn vault_changes_skip_hidden_and_build_folders() {
        let root = Path::new("/home/u/.notes/build");
        for (path, expected) in [("a.md", true), ("sub/a.md", true), (".git/index", false), ("x/node_modules/y.js", false)] {
            assert_eq!(is_vault_change(root, &root.join(path)), expected, "{path}");
        }
    }

    #[test]
    fn compressed_maps() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.kmz");
        let write = |names: &[&str]| {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        };
        write(&["files/other.kml", "b.kml", "doc.kml", "a.png"]);
        assert_eq!(zipped_kml(&file).unwrap(), "doc.kml");
        write(&["a.png"]);
        assert_eq!(zipped_kml(&file).unwrap_err(), "This KMZ file has no map in it.");
        std::fs::write(&file, "no").unwrap();
        assert_eq!(zipped_kml(&file).unwrap_err(), "This KMZ file is damaged or incomplete.");
    }

    #[test]
    fn open_file_follows_the_chosen_behavior() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str, bytes: &[u8], open_as: Option<&str>| {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            let r = open_file(p.display().to_string(), None, open_as.map(String::from));
            tauri::async_runtime::block_on(r).unwrap()
        };
        for (name, kind) in [("a.html", "html"), ("a.kepub.epub", "ebook"), ("a.KFX", "ebook"), ("a.chm", "ebook"), ("a.cbr", "comic"), ("a.cb7", "comic"), ("a.CBT", "comic"), ("a.odt", "word"), ("a.ppt", "slides"), ("a.PPTX", "slides"), ("a.ppsx", "slides"), ("a.odp", "slides"), ("a.fodp", "slides"), ("a.xltx", "table"), ("a.fods", "table"), ("a.pot", "code"), ("a.key", "code"), ("a.numbers", "code"), ("a.ott", "word"), ("a.svg", "image"), ("a.bmp", "image"), ("a.ico", "image"), ("a.HEIC", "image"), ("a.jxl", "image"), ("a.psd", "image"), ("a.ttf", "font"), ("a.woff2", "font"), ("a.xlsx", "table"), ("a.orc", "table"), ("a.avro", "table"), ("a.csv", "csv"), ("a.zip", "zip"), ("a.mp4", "media"), ("a.AVI", "media"), ("a.mpeg", "media"), ("a.m3u8", "playlist"), ("a.pls", "playlist"), ("a.abc", "diagram"), ("a.musicxml", "diagram"), ("a.ly", "code"), ("a.srt", "subtitle"), ("a.VTT", "subtitle"), ("a.ass", "subtitle"), ("a.dfxp", "subtitle"), ("a.smi", "code"), ("a.scc", "code"), ("a.pdf", "pdf"), ("a.ps", "postscript"), ("a.dvi", "dvi"), ("a.docm", "word"), ("a.dot", "word"), ("a.mhtm", "html"), ("a.tex", "tex"), ("a.bib", "tex"), ("a.sty", "code"), ("a.xml", "code"), ("a.h5", "science"), ("a.HDF5", "science"), ("a.fits", "science"), ("a.cdl", "science"), ("a.nc", "code"), ("a.fit", "code"), ("a.gpx", "diagram"), ("a.kml", "diagram"), ("a.gml", "code"), ("a.wkt", "code"), ("a.eml", "mail"), ("a.MBOX", "mail"), ("a.msg", "code"), ("a.ics", "calendar"), ("a.vcf", "contacts"), ("a.7z", "zip"), ("a.tar.gz", "zip"), ("a.DEB", "zip"), ("a.wasm", "zip"), ("a.so", "code"), ("a.jsonl", "csv"), ("a.psv", "csv"), ("a.csv.gz", "zip"), ("a.arrow", "table"), ("a.npy", "table"), ("a.seq", "code"), ("a.cbor", "data"), ("a.pkl", "data"), ("a.pb", "code"), ("a.ser", "code"), ("a.plist", "code"), ("a.ipynb", "code"), ("a.hbs", "code")] {
            assert_eq!(open(name, b"x", None).kind, kind, "{name}");
        }
        assert_eq!(open("defs.tex", b"\\newcommand{\\x}{y}", None).kind, "code");
        assert_eq!(open("b.tex", b"x", Some("latex")).kind, "code");
        assert_eq!(open("b.txt", b"\\documentclass{article}\n\\begin{document}\nx\n\\end{document}", None).kind, "tex");
        let rtf = open("a.rtf", br"{\rtf1 one two\par}", None);
        assert_eq!((rtf.kind, rtf.words, rtf.editable), ("rtf", 2, true));
        assert_eq!(open("a.doc", br"{\rtf1 one\par}", None).kind, "rtf");
        assert_eq!(open("a.key", b"-----BEGIN PRIVATE KEY-----", None).kind, "code");
        assert_eq!(open("a.key", b"PK\x03\x04", None).kind, "slides");
        assert_eq!(open("a.numbers", b"PK\x03\x04", None).kind, "table");
        assert_eq!(open("a.pot", b"\xd0\xcf\x11\xe0", None).kind, "slides");
        assert_eq!(open("a.msg", b"\xd0\xcf\x11\xe0", None).kind, "mail");
        assert_eq!(open("a.msg", b"From: a@b.c\nSubject: x\n\nhi", None).kind, "mail");
        assert_eq!(open("a.msg", b"string name\nint32 x # from: a\n", None).kind, "code");
        assert_eq!(open("a.vcf", b"##fileformat=VCFv4.2\n", None).kind, "code");
        assert_eq!(open("a.csv.gz", b"\x1f\x8b\x08", None).kind, "table");
        assert_eq!(open("a.plist", b"bplist00", None).kind, "data");
        assert_eq!(open("a.pb", b"\x0a\x01a", None).kind, "data");
        assert_eq!(open("tool", b"\x7fELF\x02\x01\x01\0", None).kind, "zip");
        assert_eq!(open("a.ipynb", b"{\"cells\":[]}", None).kind, "notebook");
        let mail = open("a.eml", b"From: a@b.c\n\nhi", None);
        assert_eq!((mail.kind, mail.editable), ("mail", true));
        for start in [&b"CDF\x01"[..], b"\x89HDF\r\n", b"netcdf a {}"] {
            assert_eq!(open("a.nc", start, None).kind, "science");
        }
        assert_eq!(open("a.fit", b"SIMPLE  =", None).kind, "science");
        assert_eq!(open("a.gml", b"<gml:Point/>", None).kind, "diagram");
        assert_eq!(open("a.wkt", b"POINT (1 2)", None).kind, "diagram");
        assert_eq!(open("a.smi", b"<SAMI>", None).kind, "subtitle");
        assert_eq!(open("a.scc", b"Scenarist_SCC V1.0", None).kind, "subtitle");
        assert_eq!(open("a.xml", b"<tt xmlns=\"http://www.w3.org/ns/ttml\"/>", None).kind, "subtitle");
        let doclang = b"<doclang xmlns=\"https://www.doclang.ai/ns/v0\"><text>one two</text></doclang>";
        for name in ["d.dclg", "d.dclg.xml", "d.xml"] {
            let r = open(name, doclang, None);
            assert_eq!((r.kind, r.words, r.editable), ("doclang", 2, true), "{name}");
        }
        assert_eq!(open("d.dclg", doclang, Some("xml")).kind, "code");
        assert!(open("d.dclg", b"<doclang>\n<text>", None).html.contains("Line 2"));
        assert_eq!(open("d.dclg", b"\x00\x01", None).kind, "hex");
        assert_eq!(open("a.html", b"<p>", Some("code")).kind, "code");
        assert_eq!(open("a.html", b"<p>", Some("text")).kind, "code");
        assert_eq!(open("a.txt", b"# hi", Some("markdown")).kind, "markdown");
        assert_eq!(open("a.txt", b"hi", Some("auto")).kind, "code");
        assert_eq!(open("a.md", b"hi", Some("hex")).kind, "hex");
    }

    #[test]
    fn doclang_packages_are_edited_as_their_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.dclx").display().to_string();
        let (old, new) = ("<doclang>\n<text>one</text></doclang>".to_string(), "<doclang>\n<text>two words</text></doclang>".to_string());
        new_file(path.clone(), old.clone()).unwrap();
        assert_eq!(read_source(path.clone()).unwrap(), old);
        assert_eq!(save_document(path.clone(), new.clone(), "other".into(), None).unwrap_err(), CHANGED_ON_DISK);
        save_document(path.clone(), new.clone(), old, None).unwrap();
        assert_eq!(read_source(path.clone()).unwrap(), new);
        for (open_as, kind) in [(None, "doclang"), (Some("xml"), "code")] {
            let r = tauri::async_runtime::block_on(open_file(path.clone(), None, open_as.map(String::from))).unwrap();
            assert_eq!((r.kind, r.editable), (kind, true));
            assert!(r.html.contains("two words"));
        }
        assert!(std::fs::read(&path).unwrap().starts_with(b"PK"));
    }

    #[test]
    fn new_file_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.rtf");
        let path = file.display().to_string();
        new_file(path.clone(), "x".into()).unwrap();
        assert!(new_file(path, "y".into()).is_err());
        assert_eq!(std::fs::read(file).unwrap(), b"x");
    }

    #[test]
    fn open_file_detects_kind_from_content() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str, bytes: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            tauri::async_runtime::block_on(open_file(p.display().to_string(), None, None)).unwrap()
        };
        for name in ["Jenkinsfile", "a.service", "LICENSE", "a.log", "a.ts", "a.toml"] {
            let r = open(name, b"text <b>&\n");
            assert_eq!((r.kind, r.editable), ("code", true), "{name}");
            assert!(!r.html.contains("<b>"), "{name}");
        }
        assert_eq!(open("empty.txt", b"").kind, "code");
        assert_eq!(open("a.md", b"# hi").kind, "markdown");
        assert_eq!(open("a.pyc", b"\x00\x01").kind, "hex");
        // Latin-1 is readable but not editable: saving would re-encode it.
        let latin1 = open("latin1.txt", b"caf\xe9 au lait\n");
        assert_eq!((latin1.kind, latin1.editable), ("code", false));
        assert!(latin1.html.contains("café"));
    }

    #[test]
    fn graph_data_follows_markdown_links() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("docs/sub")).unwrap();
        std::fs::write(
            dir.path().join("docs/a.md"),
            "[b](sub/b%20b.md#top) [b](<sub/b b.md>) [root](../root.md \"t\") [web](https://x.y/root.md) [gone](gone.md)",
        )
        .unwrap();
        std::fs::write(dir.path().join("docs/sub/b b.md"), "[abs](/root.md) [self](b%20b.md)").unwrap();
        std::fs::write(dir.path().join("root.md"), "no links").unwrap();
        let root = dir.path().display().to_string();

        let g = tauri::async_runtime::block_on(graph_data(root.clone(), None)).unwrap();
        let link = |a: &str, b: &str| serde_json::json!({ "source": a, "target": b });
        assert_eq!(
            g["links"].as_array().unwrap(),
            &[
                link("docs/a.md", "docs/sub/b b.md"),
                link("docs/a.md", "root.md"),
                link("docs/sub/b b.md", "root.md"),
            ]
        );
        // A focused file outside the vault is an error, not the global graph.
        assert!(tauri::async_runtime::block_on(graph_data(root, Some("/etc/hostname".into()))).is_err());
    }

    #[test]
    fn note_info_returns_properties_and_backlinks() {
        let root = fixture_vault();
        let info = note_info(root.clone(), format!("{}/Note A.md", root)).unwrap();
        assert_eq!(info["note"]["title"], "Note A");
        assert!(info["backlinks"]["backlink_count"].as_u64().is_some());
    }

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("gui_edit_test_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A throwaway vault directory for tests that need to write into a
    /// vault root (unlike `fixture_vault()`, which points at the
    /// read-only checked-in fixtures). Mirrors `temp_dir()`'s pattern of
    /// a std::env::temp_dir subdir keyed by pid, made unique per-call via
    /// a name suffix so concurrent tests don't collide.
    struct TempVaultDir(PathBuf);

    impl TempVaultDir {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempVaultDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_vault(name: &str) -> TempVaultDir {
        let d = std::env::temp_dir().join(format!("gui_store_attachment_test_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempVaultDir(d)
    }

    #[test]
    fn store_attachment_copies_and_dedupes() {
        let root = temp_vault("copies_and_dedupes");
        let src = root.path().join("src img.png");
        std::fs::write(&src, b"fakepng").unwrap();
        let a = store_attachment_impl(root.path(), &src).unwrap();
        assert!(a.embed.starts_with("![["), "png should embed: {}", a.embed);
        let b = store_attachment_impl(root.path(), &src).unwrap();
        assert_ne!(a.name, b.name, "second copy must dedupe filename");
        // both files exist in the attachment dir
        let dir = attachment_dir(root.path()).unwrap();
        assert!(dir.join(&a.name).exists() && dir.join(&b.name).exists());
    }

    #[test]
    fn store_attachment_non_image_links_instead_of_embeds() {
        let root = temp_vault("non_image");
        let src = root.path().join("doc.pdf");
        std::fs::write(&src, b"%PDF").unwrap();
        let a = store_attachment_impl(root.path(), &src).unwrap();
        assert!(a.embed.starts_with("[[") && !a.embed.starts_with("![["));
    }

    #[test]
    fn store_attachment_tiff_embeds() {
        let root = temp_vault("tiff_embed");
        let src = root.path().join("image.tiff");
        std::fs::write(&src, b"fakeTIFF").unwrap();
        let a = store_attachment_impl(root.path(), &src).unwrap();
        assert!(a.embed.starts_with("![["), "tiff should embed: {}", a.embed);
        // Also test lowercase tif extension
        let src2 = root.path().join("image2.tif");
        std::fs::write(&src2, b"fakeTIFF").unwrap();
        let b = store_attachment_impl(root.path(), &src2).unwrap();
        assert!(b.embed.starts_with("![["), "tif should embed: {}", b.embed);
    }

    #[test]
    fn store_attachment_missing_source_errors() {
        let root = temp_vault("missing_source");
        assert!(store_attachment_impl(root.path(), Path::new("/nope/x.png")).is_err());
    }

    #[test]
    fn url_attachment_name_derivation() {
        assert_eq!(url_attachment_name("https://x.com/a/photo.png?w=2", None, None), "photo.png");
        assert_eq!(url_attachment_name("https://x.com/img", Some("image/jpeg"), None), "img.jpg");
        let n = url_attachment_name("https://x.com/", None, None);
        assert!(!n.is_empty() && !n.contains('/'));
    }

    #[test]
    fn url_attachment_name_keeps_original_names() {
        // Percent-encoded original filename is decoded.
        assert_eq!(
            url_attachment_name("https://x.com/my%20vacation%20photo.png", None, None),
            "my vacation photo.png"
        );
        // Content-Disposition name wins over the URL path.
        assert_eq!(
            url_attachment_name("https://cdn.x.com/asset?id=42", Some("image/png"), Some("original.png")),
            "original.png"
        );
        // Extension-less CDN URL gets the content-type extension.
        assert_eq!(url_attachment_name("https://cdn.x.com/abc123", Some("image/webp"), None), "abc123.webp");
    }

    #[test]
    fn save_is_atomic_and_roundtrips() {
        let dir = temp_dir();
        let f = dir.join("note.md");
        save_file(f.to_string_lossy().into(), "# Hi\n".into(), None).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "# Hi\n");
        assert!(!f.with_extension("tomarkdown.tmp").exists());
    }

    #[test]
    fn wikilink_complete_ranks_prefix_first() {
        let root = fixture_vault();
        // "note" title-prefixes "Note A" (x2) and "Note B", and is a
        // non-prefix substring of the fixture note "Another Note" — so this
        // exercises both rank 0 (prefix) and rank 1 (substring) results.
        let hits = wikilink_matches(Path::new(&root), "note").unwrap();
        assert!(!hits.is_empty());
        let labels: Vec<String> = hits.iter().map(|h| h.label.to_lowercase()).collect();
        // Guard against fixture drift silently making this test vacuous.
        assert!(
            labels.iter().any(|l| !l.starts_with("note")),
            "expected at least one non-prefix (substring) match in fixtures; got {:?}",
            labels
        );
        let fs = labels.iter().position(|l| !l.starts_with("note")).unwrap();
        assert!(labels[..fs].iter().all(|l| l.starts_with("note")));
        assert!(labels[fs..].iter().all(|l| !l.starts_with("note")));
        assert!(labels.contains(&"another note".to_string()));
    }

    #[test]
    fn wikilink_complete_empty_prefix_lists_up_to_20() {
        let root = fixture_vault();
        let hits = wikilink_matches(Path::new(&root), "").unwrap();
        assert!(!hits.is_empty());
        assert!(hits.len() <= 20);
    }

    #[test]
    fn wikilink_complete_finds_alias_only_matches() {
        let root = fixture_vault();
        // "Note A" has alias "First Note"; no fixture title contains "first",
        // so this query only matches via rank-2 alias-substring.
        let hits = wikilink_matches(Path::new(&root), "first").unwrap();
        assert!(
            hits.iter().any(|h| h.label == "Note A"),
            "expected alias-only match for 'Note A'; got {:?}",
            hits.iter().map(|h| &h.label).collect::<Vec<_>>()
        );
        let labels: Vec<String> = hits.iter().map(|h| h.label.to_lowercase()).collect();
        assert!(
            labels.iter().all(|l| !l.starts_with("first") && !l.contains("first")),
            "no fixture title should contain 'first'; got {:?}",
            labels
        );
    }

    #[test]
    fn toggle_task_flips_the_right_checkbox() {
        let dir = temp_dir();
        let f = dir.join("tasks.md");
        std::fs::write(&f, "- [ ] first\ntext\n- [x] second\n  - [ ] nested\n").unwrap();
        let p = f.to_string_lossy().into_owned();
        toggle_task(p.clone(), 1, None).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("- [ ] second"));
        toggle_task(p.clone(), 2, None).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("  - [x] nested"));
        assert!(toggle_task(p, 9, None).is_err());
    }

    #[test]
    fn properties_are_not_headings() {
        let md = "---\n# note\ntitle: <x>\n---\n# One\n\ntext\n";
        let blocks = tauri::async_runtime::block_on(render_blocks(md.into(), None, None));
        for html in [blocks[0]["html"].as_str().unwrap(), &render_markdown(md.into(), None, None)] {
            assert!(html.contains("title: &lt;x&gt;</pre>") && html.matches("<h").count() == 1, "{html}");
        }
        assert_eq!(blocks.iter().map(|b| b["text"].as_str().unwrap()).collect::<String>(), md);
    }

    #[test]
    fn set_frontmatter_replaces_only_the_yaml_block() {
        let dir = temp_dir();
        let f = dir.join("fm.md");
        std::fs::write(&f, "---\nstatus: old\n---\n# Body\n").unwrap();
        let p = f.to_string_lossy().into_owned();
        set_frontmatter(p.clone(), "status: new\ntags: [a]".into(), None).unwrap();
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains("status: new") && s.contains("# Body"));
        // Invalid YAML is rejected, file untouched.
        assert!(set_frontmatter(p.clone(), "not: [valid".into(), None).is_err());
        // Empty removes the block.
        set_frontmatter(p, String::new(), None).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().starts_with("# Body"));
    }

    #[test]
    fn base64_decodes() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert!(base64_decode("!!!").is_none());
    }

    #[test]
    fn peek_note_answers_for_every_fixture_wikilink() {
        use to_markdown_mcp::obsidian::wikilink;
        let root = fixture_vault();
        let rootp = PathBuf::from(&root);
        let mut checked = 0;
        for entry in std::fs::read_dir(&rootp).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let content = std::fs::read_to_string(&p).unwrap();
            for link in wikilink::parse_wikilinks(&content) {
                let v = tauri::async_runtime::block_on(peek_note(
                    root.clone(),
                    link.target.clone(),
                    Some(p.to_string_lossy().into_owned()),
                ))
                .unwrap_or_else(|e| panic!("peek failed for [[{}]] in {}: {}", link.target, p.display(), e));
                assert!(
                    !v["html"].as_str().unwrap_or_default().trim().is_empty(),
                    "empty preview for [[{}]] in {}",
                    link.target,
                    p.display()
                );
                checked += 1;
            }
        }
        assert!(checked >= 8, "expected to exercise several links, got {}", checked);
    }

    #[test]
    fn daily_note_creates_then_reuses() {
        // Work on a copy so the fixture vault stays pristine.
        let src = PathBuf::from(fixture_vault());
        let dst = std::env::temp_dir().join(format!("gui_daily_test_{}", std::process::id()));
        std::fs::remove_dir_all(&dst).ok();
        fn cp(a: &Path, b: &Path) {
            std::fs::create_dir_all(b).unwrap();
            for e in std::fs::read_dir(a).unwrap().flatten() {
                let t = b.join(e.file_name());
                if e.path().is_dir() { cp(&e.path(), &t); } else { std::fs::copy(e.path(), &t).unwrap(); }
            }
        }
        cp(&src, &dst);
        let root = dst.to_string_lossy().into_owned();
        let first = daily_note(root.clone()).unwrap();
        assert!(std::path::Path::new(&first).is_file());
        let second = daily_note(root).unwrap();
        assert_eq!(first, second, "existing daily note should be reused");
        std::fs::remove_dir_all(&dst).ok();
    }

    #[test]
    fn templates_listed_from_vault_config() {
        let templates = list_templates(fixture_vault());
        assert!(!templates.is_empty(), "fixture vault has a templates folder");
        assert!(templates.iter().all(|t| t.contains('/')));
    }

    #[test]
    fn unlinked_mentions_exclude_linkers() {
        let root = fixture_vault();
        let hits = tauri::async_runtime::block_on(unlinked_mentions(
            root.clone(),
            format!("{}/Note A.md", root),
        ))
        .unwrap();
        // Every hit must be plain-text (mentioning without a wikilink).
        for h in hits.as_array().unwrap() {
            assert!(!h["context"].as_str().unwrap().contains("[["));
        }
    }

    #[test]
    fn canvas_files_render() {
        let root = fixture_vault();
        let r = tauri::async_runtime::block_on(open_file(format!("{}/Board.canvas", root), Some(root), None)).unwrap();
        assert!(!r.html.trim().is_empty());
    }

    /// Sync test wrapper mirroring the `tauri::async_runtime::block_on`
    /// pattern used elsewhere in this file (e.g. `unlinked_mentions`,
    /// `canvas_files_render`) to drive an async command from a plain test.
    fn localize_link_blocking(root: &Path, note: &Path, link: &str, action: &str) -> Result<String, String> {
        tauri::async_runtime::block_on(localize_link_impl(root, note, link, action))
    }

    #[test]
    fn scan_external_links_finds_targets() {
        let root = temp_vault("scan_external_links");
        let note = root.path().join("Ext.md");
        std::fs::write(
            &note,
            "![a](https://x.com/p.png)\n[b](https://x.com/page)\n[c](file:///tmp/d.pdf)\n[[Note A]]\n![local](local.png)\n[dup](https://x.com/page)\n",
        )
        .unwrap();
        let links = scan_external_links_impl(root.path(), &note).unwrap();
        let kinds: Vec<(&str, &str)> = links.iter().map(|l| (l.link.as_str(), l.kind.as_str())).collect();
        assert!(kinds.contains(&("https://x.com/p.png", "image_url")));
        assert!(kinds.contains(&("https://x.com/page", "url")));
        assert!(kinds.contains(&("file:///tmp/d.pdf", "file")));
        assert_eq!(
            links.iter().filter(|l| l.link == "https://x.com/page").count(),
            1,
            "dedup identical targets"
        );
        assert!(
            !kinds.iter().any(|(l, _)| l.contains("Note A") || l.contains("local.png")),
            "vault-internal links excluded"
        );
    }

    #[test]
    fn localize_link_store_rewrites_all_occurrences_of_file_url() {
        let root = temp_vault("localize_link_store");
        let src = root.path().join("att.pdf");
        std::fs::write(&src, b"%PDF").unwrap();
        let file_url = format!("file://{}", src.display());
        let note = root.path().join("Loc.md");
        std::fs::write(&note, format!("[x]({0})\ntext\n[y]({0})\n", file_url)).unwrap();
        let updated = localize_link_blocking(root.path(), &note, &file_url, "store").unwrap();
        assert!(!updated.contains(&file_url), "no occurrence of the old target remains");
        assert_eq!(updated.matches("[[att").count(), 2, "both occurrences rewritten to the same local target");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), updated, "note saved");
    }

    #[test]
    fn localize_link_store_rewrites_title_bearing_link() {
        let root = temp_vault("localize_link_title");
        let src = root.path().join("att.pdf");
        std::fs::write(&src, b"%PDF").unwrap();
        let file_url = format!("file://{}", src.display());
        let note = root.path().join("Loc.md");
        std::fs::write(&note, format!("[Site]({} \"My Title\")\n", file_url)).unwrap();
        let updated = localize_link_blocking(root.path(), &note, &file_url, "store").unwrap();
        assert!(!updated.contains(&file_url), "no occurrence of the old target remains");
        assert!(!updated.contains("My Title"), "the title-bearing construct must be fully replaced");
        assert!(updated.contains("[[att"), "rewritten to a local wikilink: {}", updated);
    }

    #[test]
    fn localize_link_absent_target_errors_without_side_effects() {
        let root = temp_vault("localize_link_absent");
        let note = root.path().join("Loc.md");
        std::fs::write(&note, "no external links here\n").unwrap();
        let missing = "file:///tmp/does-not-appear.pdf";
        let err = localize_link_blocking(root.path(), &note, missing, "store").unwrap_err();
        assert!(err.contains("not found"), "unexpected error: {}", err);
        assert!(
            !root.path().join("does-not-appear.pdf").exists(),
            "no attachment should have been created"
        );
    }
}
