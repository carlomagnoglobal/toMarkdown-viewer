//! What can still be shown of a presentation or an Apple document that does
//! not convert, or whose slides come out blank: its text and its preview.

use std::io::Read;
use std::path::Path;

/// Read at most this much of one part, so that a small file cannot fill the memory.
const MAX_PART: u64 = 32 << 20;
const OLE: &[u8] = b"\xd0\xcf\x11\xe0";

#[derive(serde::Serialize, Default, Debug)]
pub struct Rest {
    /// The text of the slides, a line per paragraph and an empty line between slides.
    pub text: String,
    /// The JPEG picture that Apple's programs save with a document.
    pub preview: Vec<u8>,
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn part(archive: &mut Zip, name: &str) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    archive.by_name(name).ok()?.take(MAX_PART).read_to_end(&mut data).ok()?;
    Some(data)
}

pub fn rest(path: &Path) -> Rest {
    let Ok(file) = std::fs::File::open(path) else { return Rest::default() };
    let mut start = Vec::new();
    let _ = (&file).take(4).read_to_end(&mut start);
    if start == OLE {
        return Rest { text: powerpoint_97(path).unwrap_or_default(), ..Rest::default() };
    }
    let Some(mut archive) = std::fs::File::open(path).ok().and_then(|f| Zip::new(std::io::BufReader::new(f)).ok()) else {
        let mut data = Vec::new();
        let _ = std::fs::File::open(path).and_then(|f| f.take(MAX_PART).read_to_end(&mut data));
        return Rest { text: xml_text(&data), ..Rest::default() };
    };
    let number = |name: &str| name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse::<u32>().ok();
    let mut slides: Vec<_> = archive.file_names().filter_map(|n| Some((number(n)?, n.to_string()))).collect();
    slides.sort();
    let names = slides.into_iter().map(|(_, n)| n).chain(["content.xml".to_string()]);
    let mut texts = Vec::new();
    for name in names {
        let text = part(&mut archive, &name).map(|data| xml_text(&data)).unwrap_or_default();
        if !text.is_empty() {
            texts.push(text);
        }
    }
    let preview = ["preview.jpg", "QuickLook/Thumbnail.jpg", "preview-web.jpg"]
        .iter()
        .find_map(|name| part(&mut archive, name).filter(|data| data.starts_with(b"\xff\xd8")))
        .unwrap_or_default();
    Rest { text: texts.join("\n\n"), preview }
}

pub fn to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let mut start = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(1024).read_to_end(&mut start)).map_err(|e| e.to_string())?;
    // LibreOffice would make slides of any text.
    if !start.starts_with(b"PK") && !start.starts_with(OLE) && !String::from_utf8_lossy(&start).contains("<office:document") {
        return Err("This is not a presentation, or it is damaged.".into());
    }
    crate::books::office_to_pdf(path)
}

/// The paragraphs of a PowerPoint slide or of an OpenDocument presentation.
fn xml_text(data: &[u8]) -> String {
    const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
    const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
    let Ok(source) = std::str::from_utf8(data) else { return String::new() };
    let Ok(doc) = roxmltree::Document::parse(source.trim_start_matches('\u{feff}')) else { return String::new() };
    let mut out = String::new();
    for node in doc.descendants() {
        if node.has_tag_name((DRAW, "page")) && !out.is_empty() {
            out.push('\n');
        }
        let office = node.has_tag_name((DRAWING, "p"));
        if !office && !node.has_tag_name((TEXT, "p")) && !node.has_tag_name((TEXT, "h")) {
            continue;
        }
        let line: String = node
            .descendants()
            .filter(|n| n.is_text() && (!office || n.parent().is_some_and(|p| p.has_tag_name((DRAWING, "t")))))
            .filter_map(|n| n.text())
            .collect();
        if !line.trim().is_empty() {
            out.push_str(line.trim());
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// The text of a PowerPoint 97-2003 file, without its masters and notes.
fn powerpoint_97(path: &Path) -> Option<String> {
    let mut data = Vec::new();
    cfb::open(path).ok()?.open_stream("PowerPoint Document").ok()?.take(4 * MAX_PART).read_to_end(&mut data).ok()?;
    let mut lines = Vec::new();
    records(&data, false, 0, &mut lines);
    Some(lines.join("\n"))
}

fn records(mut data: &[u8], in_slide: bool, depth: u8, lines: &mut Vec<String>) {
    while data.len() >= 8 && depth < 20 {
        let head = u16::from_le_bytes([data[0], data[1]]);
        let kind = u16::from_le_bytes([data[2], data[3]]);
        let length = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let body = &data[8..data.len().min(length.saturating_add(8))];
        data = &data[8 + body.len()..];
        // A slide, or the outline of all slides (0: not of masters or notes).
        let slide = in_slide || kind == 0x03ee || (kind == 0x0ff0 && head >> 4 == 0);
        let text = match kind {
            0x0fa0 if slide => String::from_utf16_lossy(&body.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()),
            0x0fa8 if slide => body.iter().map(|b| *b as char).collect(),
            _ if head & 15 == 15 => {
                records(body, slide, depth + 1, lines);
                continue;
            }
            _ => continue,
        };
        for line in text.split(['\r', '\n', '\u{b}']).map(str::trim).filter(|l| !l.is_empty()) {
            // Titles are in the outline and may be in the slide again.
            if !lines.iter().any(|l| l == line) {
                lines.push(line.to_string());
            }
        }
    }
}

/// Whether an Office file (.pptx, .xlsx…) is encrypted: it is then not a ZIP.
pub fn is_encrypted(path: &Path) -> bool {
    cfb::open(path).is_ok_and(|file| file.exists("EncryptedPackage") || file.exists("EncryptedSummary"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_file(parts: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        for (name, data) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        file
    }

    #[test]
    fn text_of_zipped_presentations() {
        let slide = |text: &str| format!("<p:sld xmlns:p=\"p\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:p><a:r><a:t>{text}</a:t></a:r><a:r><a:t> two</a:t></a:r></a:p></p:sld>");
        let file = zip_file(&[("ppt/slides/slide10.xml", slide("Ten").as_bytes()), ("ppt/slides/slide2.xml", slide("Two").as_bytes()), ("ppt/slides/_rels/slide2.xml.rels", b"<a/>")]);
        assert_eq!(rest(file.path()).text, "Two two\n\nTen two");
        let odp = b"<o xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"><draw:page><text:p>A <text:span>b</text:span></text:p></draw:page><draw:page><text:p>C</text:p></draw:page></o>";
        assert_eq!(rest(zip_file(&[("content.xml", odp)]).path()).text, "A b\n\nC");
        let flat = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(flat.path(), odp).unwrap();
        assert_eq!(rest(flat.path()).text, "A b\n\nC");
        std::fs::write(flat.path(), "Only text").unwrap();
        assert_eq!(rest(flat.path()).text, "");
        assert!(to_pdf(flat.path()).unwrap_err().starts_with("This is not a presentation"));
    }

    #[test]
    fn preview_of_apple_documents() {
        let found = rest(zip_file(&[("index.xml", b"<a/>"), ("preview.jpg", b"\xff\xd8\xff")]).path());
        assert_eq!((found.text.as_str(), found.preview.as_slice()), ("", &b"\xff\xd8\xff"[..]));
        assert!(rest(zip_file(&[("preview.jpg", b"no picture")]).path()).preview.is_empty());
    }

    #[test]
    fn text_of_old_powerpoint_files() {
        let record = |head: u16, kind: u16, body: &[u8]| [&head.to_le_bytes()[..], &kind.to_le_bytes(), &(body.len() as u32).to_le_bytes(), body].concat();
        let wide: Vec<u8> = "Título\rLine".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let stream = [
            record(15, 0x03f8, &record(0, 0x0fa8, b"Click to edit")), // master
            record(15, 0x03e8, &record(15, 0x0ff0, &record(0, 0x0fa0, &wide))),
            record(15, 0x03ee, &record(15, 0x040c, &[record(0, 0x0fa0, &wide), record(0, 0x0fa8, b"Box")].concat())),
            vec![15, 0, 0xee, 3, 255, 255, 255, 255, 1], // cut off
        ].concat();
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut ole = cfb::create(file.path()).unwrap();
        ole.create_stream("PowerPoint Document").unwrap().write_all(&stream).unwrap();
        ole.flush().unwrap();
        assert_eq!(rest(file.path()).text, "Título\nLine\nBox");
        assert!(!is_encrypted(file.path()));
        ole.create_stream("EncryptedPackage").unwrap();
        ole.flush().unwrap();
        assert!(is_encrypted(file.path()));
    }
}
