//! Files the readers in `ui/js/documents.js` need help with: comic archives
//! (CBZ, CBR), and formats converted by an installed program (PostScript, DVI,
//! LaTeX, Word, KFX).

use std::collections::HashMap;
use std::io::{BufRead, Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif", "svg"];

fn is_page(name: &str) -> bool {
    let hidden = name.split(['/', '\\']).any(|part| (part.starts_with('.') && part != ".") || part == "__MACOSX");
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase());
    !hidden && ext.is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.as_str()))
}

/// "page10" after "page9": compares digit runs as numbers.
fn natural_key(name: &str) -> Vec<(u8, u64, String)> {
    let mut key = Vec::new();
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let digit = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let (part, tail) = rest.split_at(end);
        key.push(match part.parse() {
            Ok(n) if digit => (0, n, String::new()),
            _ => (1, 0, part.to_lowercase()),
        });
        rest = tail;
    }
    key
}

/// Many .cbr files are really ZIP and vice versa: go by content.
#[derive(PartialEq)]
enum Archive {
    Zip,
    Rar,
    SevenZip,
    Tar,
}

/// Comics often carry the wrong extension, so the content decides.
fn archive_type(path: &Path) -> Result<Archive, String> {
    let mut start = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(262).read_to_end(&mut start)).map_err(|e| e.to_string())?;
    let is = |magic: &[u8]| start.starts_with(magic);
    if is(b"PK") {
        Ok(Archive::Zip)
    } else if is(b"Rar!") {
        Ok(Archive::Rar)
    } else if is(b"7z\xbc\xaf\x27\x1c") {
        Ok(Archive::SevenZip)
    } else if is(b"\x1f\x8b") || is(b"BZh") || start.get(257..262) == Some(b"ustar") {
        Ok(Archive::Tar)
    } else {
        Err("This is not a comic book archive (ZIP, RAR, 7z or TAR)".to_string())
    }
}

type Pages = HashMap<String, Vec<u8>>;

/// The most a comic may unpack to in memory.
const MAX_UNPACKED: u64 = 2 << 30;

/// Pictures of a 7z or TAR archive. These can only be read from start to end,
/// so the pages of the comic opened last stay in memory.
fn unpacked(path: &Path, kind: &Archive) -> Result<Arc<Pages>, String> {
    type Last = (PathBuf, u64, Option<SystemTime>, Arc<Pages>);
    static LAST: Mutex<Option<Last>> = Mutex::new(None);
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let (size, modified) = (meta.len(), meta.modified().ok());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, s, m, pages)) = &*last {
        if p == path && *s == size && *m == modified {
            return Ok(pages.clone());
        }
    }
    *last = None; // free the memory first
    let mut pages = Pages::new();
    let mut left = MAX_UNPACKED;
    let mut add = |name: String, data: &mut dyn Read| -> std::io::Result<()> {
        if is_page(&name) {
            let mut bytes = Vec::new();
            data.take(left + 1).read_to_end(&mut bytes)?;
            left = left.checked_sub(bytes.len() as u64).ok_or_else(|| std::io::Error::other("The comic is too large"))?;
            pages.insert(name, bytes);
        }
        Ok(())
    };
    if *kind == Archive::SevenZip {
        let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).map_err(|e| e.to_string())?;
        reader
            .for_each_entries(|entry, data| {
                if !entry.is_directory() {
                    add(entry.name().to_string(), data)?;
                }
                // Files of a block follow each other: read past the others.
                std::io::copy(data, &mut std::io::sink())?;
                Ok(true)
            })
            .map_err(|e| e.to_string())?;
    } else {
        let mut file = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
        let start = file.fill_buf().map_err(|e| e.to_string())?;
        let data: Box<dyn Read> = if start.starts_with(b"\x1f\x8b") {
            Box::new(flate2::bufread::MultiGzDecoder::new(file))
        } else if start.starts_with(b"BZh") {
            Box::new(bzip2::bufread::MultiBzDecoder::new(file))
        } else {
            Box::new(file)
        };
        let mut archive = tar::Archive::new(data);
        for entry in archive.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            if entry.header().entry_type().is_file() {
                let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
                add(name, &mut entry).map_err(|e| e.to_string())?;
            }
        }
    }
    let pages = Arc::new(pages);
    *last = Some((path.to_path_buf(), size, modified, pages.clone()));
    Ok(pages)
}

fn zip_archive(path: &Path) -> Result<zip::ZipArchive<impl Read + Seek>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())
}

fn damaged(path: &Path) -> String {
    format!("This {} file is damaged, incomplete or protected.", crate::file_types::extension_of(path).to_uppercase())
}

/// Names of a comic's pages in reading order.
pub fn comic_pages(path: &Path) -> Result<Vec<String>, String> {
    // The libraries' own words help nobody.
    let damaged = |e: String| if e.contains("too large") { e } else { damaged(path) };
    let names: Vec<String> = match archive_type(path)? {
        Archive::Zip => zip_archive(path).map_err(damaged)?.file_names().map(String::from).collect(),
        Archive::Rar => unrar::Archive::new(path)
            .open_for_listing()
            .map_err(|e| damaged(e.to_string()))?
            .filter_map(Result::ok)
            .map(|entry| entry.filename.to_string_lossy().into_owned())
            .collect(),
        kind => unpacked(path, &kind).map_err(damaged)?.keys().cloned().collect(),
    };
    let mut pages: Vec<String> = names.into_iter().filter(|n| is_page(n)).collect();
    if pages.is_empty() {
        return Err("This archive contains no pictures".to_string());
    }
    pages.sort_by_cached_key(|n| natural_key(n));
    Ok(pages)
}

pub fn comic_page(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let kind = archive_type(path)?;
    if matches!(kind, Archive::SevenZip | Archive::Tar) {
        return unpacked(path, &kind)?.get(name).cloned().ok_or_else(|| format!("{name} is not in the archive"));
    }
    if kind == Archive::Zip {
        let mut archive = zip_archive(path)?;
        let mut entry = archive.by_name(name).map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
        return Ok(data);
    }
    let mut archive = unrar::Archive::new(path).open_for_processing().map_err(|e| e.to_string())?;
    while let Some(header) = archive.read_header().map_err(|e| e.to_string())? {
        if header.entry().filename.to_string_lossy() == name {
            return header.read().map(|(data, _)| data).map_err(|e| e.to_string());
        }
        archive = header.skip().map_err(|e| e.to_string())?;
    }
    Err(format!("{name} is not in the archive"))
}

/// Whether the end of a book or comic is missing although it still opens:
/// Mobipocket and Kindle books, and RAR archives. The other formats do not
/// open then.
pub fn is_cut_off(path: &Path) -> bool {
    let check = || -> std::io::Result<bool> {
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        let mut start = [0; 78];
        let read = file.by_ref().take(78).read(&mut start)?;
        if start.starts_with(b"Rar!\x1a\x07\x00") {
            return rar4_is_cut_off(&mut file, size);
        }
        if start.starts_with(b"Rar!\x1a\x07\x01\x00") {
            return rar5_is_cut_off(&mut file, size);
        }
        if read < 78 || !matches!(&start[60..68], b"BOOKMOBI" | b"TEXtREAd") {
            return Ok(false);
        }
        // Where each record starts.
        let mut list = vec![0; 8 * u16::from_be_bytes([start[76], start[77]]) as usize];
        file.seek(std::io::SeekFrom::Start(78))?;
        file.read_exact(&mut list)?;
        Ok(list.chunks_exact(8).any(|r| u64::from(u32::from_be_bytes([r[0], r[1], r[2], r[3]])) >= size))
    };
    check().unwrap_or(false)
}

/// Follows the blocks of a RAR 4 archive. The one at the end is optional.
fn rar4_is_cut_off(file: &mut std::fs::File, size: u64) -> std::io::Result<bool> {
    let mut at = 7;
    while at < size {
        file.seek(std::io::SeekFrom::Start(at))?;
        let mut head = Vec::new();
        file.by_ref().take(40).read_to_end(&mut head)?;
        if head.len() < 7 {
            // Some programs add a few bytes.
            return Ok(false);
        }
        let flags = u16::from_le_bytes([head[3], head[4]]);
        let length = u64::from(u16::from_le_bytes([head[5], head[6]]));
        if !(0x72..=0x7b).contains(&head[2]) || length < 7 || head[2] == 0x7b || (head[2] == 0x73 && flags & 0x80 != 0) {
            return Ok(false); // the end, or encrypted
        }
        let number = |i: usize| head.get(i..i + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        let data = if flags & 0x8000 != 0 { number(7) } else { 0 };
        let high = if matches!(head[2], 0x74 | 0x7a) && flags & 0x100 != 0 { number(32) << 32 } else { 0 };
        at = at.saturating_add(length + data).saturating_add(high);
    }
    Ok(at > size)
}

/// Follows the blocks of a RAR 5 archive, which has one at the end.
fn rar5_is_cut_off(file: &mut std::fs::File, size: u64) -> std::io::Result<bool> {
    let mut at = 8;
    while at < size {
        file.seek(std::io::SeekFrom::Start(at))?;
        let mut head = Vec::new();
        file.by_ref().take(64).read_to_end(&mut head)?;
        let mut i = 4; // after the checksum
        let mut number = || {
            let mut n = 0;
            for shift in (0..63).step_by(7) {
                let byte = *head.get(i)?;
                i += 1;
                n |= u64::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 { return Some((n, i as u64)); }
            }
            None
        };
        let Some((length, from)) = number() else { return Ok(true) };
        let (Some((kind, _)), Some((flags, _))) = (number(), number()) else { return Ok(true) };
        if !(1..=3).contains(&kind) {
            return Ok(false); // the end, or encrypted
        }
        if flags & 1 != 0 { number(); }
        let data = if flags & 2 != 0 { number().map_or(0, |n| n.0) } else { 0 };
        at = at.saturating_add(from + length).saturating_add(data);
    }
    Ok(true)
}

/// Run a program, stopping it after `limit`. Tells whether it succeeded.
fn run(command: &mut Command, limit: Duration) -> Result<bool, String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own group: some of these are scripts, whose children must stop too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.success());
        }
        if start.elapsed() > limit {
            #[cfg(unix)]
            let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).status();
            let _ = child.kill();
            let _ = child.wait();
            return Err("The conversion took too long".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub const PROTECTED: &str = "This file is protected with a password. Open it in its own app.";
const NOT_CONVERTED: &str = "The file could not be converted; it may be damaged or protected";

/// Run a converter that writes `output`, stopping it after `limit`.
pub fn convert(mut command: Command, output: &Path, limit: Duration) -> Result<Vec<u8>, String> {
    let done = run(&mut command, limit);
    let data = std::fs::read(output).ok().filter(|data| !data.is_empty());
    let _ = std::fs::remove_file(output);
    if done? { data.ok_or_else(|| NOT_CONVERTED.to_string()) } else { Err(NOT_CONVERTED.to_string()) }
}

/// A new private folder, removed with its contents when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("tomarkdown-{}", uuid::Uuid::new_v4()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp_output(ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tomarkdown-{}.{ext}", uuid::Uuid::new_v4()))
}

pub fn installed(names: &[&str]) -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH").unwrap_or_default();
    names
        .iter()
        .flat_map(|name| {
            let name = Path::new(name);
            if name.is_absolute() {
                vec![name.to_path_buf()]
            } else {
                std::env::split_paths(&on_path).map(|dir| dir.join(name)).collect()
            }
        })
        .find(|p| p.is_file())
}

pub fn postscript_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let gs = installed(&["gs", "gswin64c.exe", "/opt/homebrew/bin/gs", "/usr/local/bin/gs"])
        .ok_or("Opening PostScript files needs Ghostscript, which is not installed")?;
    let output = temp_output("pdf");
    let mut command = Command::new(gs);
    // -dSAFER: the document must not touch other files.
    command
        .args(["-dSAFER", "-dBATCH", "-dNOPAUSE", "-dQUIET", "-dEPSCrop", "-sDEVICE=pdfwrite"])
        .arg(format!("-sOutputFile={}", output.display()))
        .arg("-f")
        .arg(path);
    convert(command, &output, Duration::from_secs(120))
}

pub fn dvi_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let dvipdfmx = installed(&["dvipdfmx", "dvipdfmx.exe", "/Library/TeX/texbin/dvipdfmx"])
        .ok_or("Opening DVI files needs dvipdfmx (on Ubuntu: sudo apt install texlive-binaries texlive-fonts-recommended), which is not installed")?;
    let output = temp_output("pdf");
    let mut command = Command::new(dvipdfmx);
    // Pictures are looked up next to the document.
    command.current_dir(path.parent().unwrap_or(Path::new("."))).arg("-q").arg("-o").arg(&output).arg(path);
    convert(command, &output, Duration::from_secs(120))
}

/// Typeset a LaTeX document.
pub fn latex_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let latex = installed(&["pdflatex", "pdflatex.exe", "/Library/TeX/texbin/pdflatex"])
        .ok_or("Showing LaTeX as PDF needs pdflatex (on Ubuntu: sudo apt install texlive-latex-recommended texlive-fonts-recommended cm-super), which is not installed")?;
    let work = WorkDir::new()?;
    // Twice: the second run fills in references and the contents.
    for _ in 0..2 {
        let mut command = Command::new(&latex);
        command
            .current_dir(path.parent().unwrap_or(Path::new(".")))
            .args(["-no-shell-escape", "-interaction=nonstopmode", "-jobname=document"])
            .arg(format!("-output-directory={}", work.0.display()))
            .arg(path);
        run(&mut command, Duration::from_secs(60))?;
    }
    // Documents with mistakes still give a PDF, only with some parts missing.
    std::fs::read(work.0.join("document.pdf")).map_err(|_| {
        let log = std::fs::read(work.0.join("document.log")).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let reason = log.lines().find(|l| l.starts_with('!')).unwrap_or("only complete documents can be shown as PDF");
        format!("LaTeX: {}", reason.trim_start_matches("! "))
    })
}

/// Word documents and templates, old and new, through LibreOffice.
pub fn office_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    office_convert(path, "pdf")
}

/// Convert a document with LibreOffice to "pdf" or "xlsx".
pub fn office_convert(path: &Path, to: &str) -> Result<Vec<u8>, String> {
    if crate::slides::is_encrypted(path) {
        return Err(PROTECTED.into());
    }
    static OFFICE: Mutex<()> = Mutex::new(()); // one at a time per profile
    let office = installed(&[
        "soffice",
        "libreoffice",
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        "C:\\Program Files\\LibreOffice\\program\\soffice.exe",
    ])
    .ok_or("Opening this document needs LibreOffice, which is not installed")?;
    let _guard = OFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let work = WorkDir::new()?;
    // A profile of its own: LibreOffice may be open, and the default settings
    // never run a document's macros.
    let profile = url::Url::from_file_path(work.0.join("profile")).map_err(|_| "Bad temporary folder")?;
    let mut command = Command::new(office);
    command
        .arg(format!("-env:UserInstallation={profile}"))
        .args(["--headless", "--norestore"]);
    // LibreOffice does not recognize this type by itself.
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dotm")) {
        command.arg("--infilter=MS Word 2007 XML Template");
    }
    command
        .args(["--convert-to", to, "--outdir"])
        .arg(&work.0)
        .arg(path);
    let output = work.0.join(path.file_stem().unwrap_or_default()).with_added_extension(to);
    convert(command, &output, Duration::from_secs(120))
}

/// Whether a file starts as its extension says, for the formats that only
/// Calibre reads; it would not tell. Other programs use their names too.
fn check_ebook(path: &Path) -> Result<(), String> {
    let mut start = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(8).read_to_end(&mut start)).map_err(|e| e.to_string())?;
    match crate::file_types::extension_of(path).as_str() {
        "kfx" if start.starts_with(b"\xeaDRMION\xee") => Err("This Kindle book is protected (DRM)".to_string()),
        "kfx" if !start.starts_with(b"CONT") && !start.starts_with(b"PK") => Err("It is not a Kindle book".to_string()),
        "chm" if !start.starts_with(b"ITSF") => Err("It is not a compiled HTML Help file".to_string()),
        _ => Ok(()),
    }
}

/// Convert an e-book with Calibre, for formats without an open reader.
pub fn ebook_to_epub(path: &Path) -> Result<Vec<u8>, String> {
    check_ebook(path)?;
    let calibre = installed(&[
        "ebook-convert",
        "ebook-convert.exe",
        "/Applications/calibre.app/Contents/MacOS/ebook-convert",
        "C:\\Program Files\\Calibre2\\ebook-convert.exe",
    ])
    .ok_or("Opening this e-book needs Calibre (for KFX, with its \"KFX Input\" plugin), which is not installed")?;
    let output = temp_output("epub");
    let mut command = Command::new(calibre);
    command.arg(path).arg(&output).arg("--no-default-epub-cover");
    convert(command, &output, Duration::from_secs(300)).map_err(|e| {
        let kfx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kfx"));
        if kfx { format!("{e}. KFX files also need the \"KFX Input\" plugin in Calibre") } else { e }
    })
}

/// "djvu" for a real document; "djvutext" for DjVu-XML, which only holds the
/// text of one. None for anything else with the extension.
pub fn djvu_type(path: &Path) -> Option<&'static str> {
    let mut start = Vec::new();
    std::fs::File::open(path).ok()?.take(1000).read_to_end(&mut start).ok()?;
    if start.starts_with(b"AT&TFORM") {
        Some("djvu")
    } else {
        memchr::memmem::find(&start, b"<DjVuXML").map(|_| "djvutext")
    }
}

pub fn djvu_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let mut data = std::fs::read(path).map_err(|e| e.to_string())?;
    // Some files state an impossible resolution, which would make their pages
    // kilometers wide. As in DjVuLibre, it counts as 300 dpi.
    let info = b"INFO\0\0\0\x0a";
    for at in memchr::memmem::find_iter(&data, info).collect::<Vec<_>>() {
        if let Some(dpi) = data.get_mut(at + 14..at + 16) {
            if !(25..=6000).contains(&u16::from_le_bytes([dpi[0], dpi[1]])) {
                dpi.copy_from_slice(&300u16.to_le_bytes());
            }
        }
    }
    // Large documents may keep their pages in files next to this one.
    let dir = path.parent().unwrap_or(Path::new("."));
    // A mistake in the library must not take the app down.
    std::panic::catch_unwind(|| {
        let document = djvu_rs::DjVuDocument::parse_from_dir(&data, dir).map_err(|_| damaged(path))?;
        djvu_rs::pdf::djvu_to_pdf(&document, &Default::default()).map_err(|e| e.to_string())
    })
    .unwrap_or_else(|_| Err(NOT_CONVERTED.to_string()))
}

/// The text in a file that cannot be shown: what is left of a damaged DVI file,
/// or all of a small text file that only has the name of another format.
pub fn found_text(path: &Path) -> Result<String, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 1 << 20 {
        return Ok(String::new());
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dvi")) {
        return Ok(dvi_text(&data));
    }
    let Ok(text) = String::from_utf8(data) else { return Ok(String::new()) };
    let odd = |c: &char| c.is_control() && !c.is_whitespace();
    let mostly_text = text.chars().filter(odd).count() * 20 < text.chars().count();
    Ok(if mostly_text { text.chars().filter(|c| !odd(c)).collect::<String>().trim().to_string() } else { String::new() })
}

/// The readable text of a DVI file that is too damaged to show as pages:
/// runs of letters, with new lines where the file moves down.
pub fn dvi_text(data: &[u8]) -> String {
    const PAGE: u8 = 139;
    // Skip the header: its length is in byte 14, and font names follow.
    let Some(start) = data.iter().enumerate().skip(15 + data.get(14).map_or(0, |n| *n as usize)).find(|(_, b)| **b == PAGE) else {
        return String::new();
    };
    let end = data.iter().rposition(|b| *b == 248).filter(|end| *end > start.0).unwrap_or(data.len());
    let mut out = String::new();
    let (mut at, mut last) = (start.0, start.0);
    for run in data[start.0..end].chunk_by(|a, b| (32..127).contains(a) == (32..127).contains(b)) {
        at += run.len();
        // Single letters are mostly parts of numbers.
        if run.len() < 2 || !(32..127).contains(&run[0]) {
            continue;
        }
        let gap = &data[last..at - run.len()];
        last = at;
        if !out.is_empty() {
            let page = gap.contains(&PAGE);
            out.push_str(if page { "\n\n" } else if gap.iter().any(|b| (157..=170).contains(b)) { "\n" } else { " " });
        }
        out.extend(run.iter().map(|b| *b as char));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A RAR 4 archive with uncompressed entries.
    fn rar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let block = |body: Vec<u8>| {
            let crc = crc32fast::hash(&body) as u16;
            [crc.to_le_bytes().to_vec(), body].concat()
        };
        let mut out = b"Rar!\x1a\x07\x00".to_vec();
        out.extend(block([&[0x73, 0, 0, 13, 0][..], &[0; 6]].concat()));
        for (name, data) in entries {
            let mut h = vec![0x74, 0x00, 0x80];
            h.extend((32 + name.len() as u16).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.push(3); // Unix
            h.extend(crc32fast::hash(data).to_le_bytes());
            h.extend([0, 0, 0x21, 0x50, 20, 0x30]);
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0o100644u32.to_le_bytes());
            h.extend(name.as_bytes());
            out.extend(block(h));
            out.extend(*data);
        }
        out.extend(block(vec![0x7b, 0, 0x40, 7, 0]));
        out
    }

    #[test]
    fn books_without_their_end() {
        let dir = tempfile::tempdir().unwrap();
        let cut = |bytes: &[u8]| {
            let file = dir.path().join("a");
            std::fs::write(&file, bytes).unwrap();
            is_cut_off(&file)
        };
        let rar4 = rar(&[("p1.png", b"one page"), ("p2.png", b"another page")]);
        assert!(!cut(&rar4));
        assert!(!cut(&rar4[..rar4.len() - 7]), "the last block is optional");
        assert!(cut(&rar4[..rar4.len() - 10]));
        // Main block, a file with 5 bytes, end block.
        let rar5 = [&b"Rar!\x1a\x07\x01\x00"[..], &[0, 0, 0, 0, 3, 1, 0, 0], &[0, 0, 0, 0, 4, 2, 2, 5, 0], b"pages", &[0, 0, 0, 0, 3, 5, 0, 0]].concat();
        assert!(!cut(&rar5));
        assert!(cut(&rar5[..rar5.len() - 8]));
        assert!(cut(&rar5[..rar5.len() - 10]));
        let mut mobi = vec![0; 60];
        mobi.extend(b"BOOKMOBI\0\0\0\0\0\0\0\0\0\x02\0\0\0\x60\0\0\0\0\0\0\0\x68\0\0\0\0\0\0");
        mobi.extend(b"text...\0end");
        assert!(!cut(&mobi));
        assert!(cut(&mobi[..0x66]));
        assert!(!cut(b"PK"));
        assert!(!cut(b""));
    }

    #[test]
    fn damaged_comics() {
        let dir = tempfile::tempdir().unwrap();
        for (name, start) in [("a.cbz", &b"PK\x03\x04"[..]), ("a.cbr", b"Rar!\x1a\x07\0"), ("a.cb7", b"7z\xbc\xaf\x27\x1c"), ("a.cbt", b"\x1f\x8b\x08")] {
            let file = dir.path().join(name);
            std::fs::write(&file, [start, b"cut off"].concat()).unwrap();
            let error = comic_pages(&file).unwrap_err();
            assert!(error.contains("damaged") || error.contains("no pictures"), "{name}: {error}");
        }
    }

    #[test]
    fn ebooks_with_the_wrong_name() {
        let dir = tempfile::tempdir().unwrap();
        let check = |name: &str, bytes: &[u8]| {
            let file = dir.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            check_ebook(&file)
        };
        assert!(check("a.kfx", b"CONT\x02\0").is_ok());
        assert!(check("a.kfx", b"PK\x03\x04").is_ok());
        assert!(check("a.KFX", b"fx[1] = {").is_err());
        assert!(check("a.kfx", b"\xeaDRMION\xee\0").unwrap_err().contains("DRM"));
        assert!(check("a.chm", b"ITSF\x03\0").is_ok());
        assert!(check("a.chm", b"<!DOCTYPE HTML>").is_err());
        assert!(check("a.chm", b"").is_err());
        assert!(check("a.mobi", b"x").is_ok());
    }

    #[test]
    fn comics_list_pages_in_reading_order() {
        let dir = tempfile::tempdir().unwrap();
        let entries: &[(&str, &[u8])] = &[("p10.png", b"ten"), ("p9.PNG", b"nine"), ("info.xml", b"x"), (".p1.png", b"h")];
        let cbz = dir.path().join("a.cbr"); // ZIP despite its name
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&cbz).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        let cbr = dir.path().join("b.cbr");
        std::fs::write(&cbr, rar(entries)).unwrap();
        for file in [&cbz, &cbr] {
            assert_eq!(comic_pages(file).unwrap(), ["p9.PNG", "p10.png"], "{file:?}");
            assert_eq!(comic_page(file, "p10.png").unwrap(), b"ten");
            assert!(comic_page(file, "nope").is_err());
        }
    }

    #[test]
    fn comics_open_from_7z_and_tar() {
        let dir = tempfile::tempdir().unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        for (name, data) in [("./b/p10.png", "ten"), ("./b/p9.png", "nine"), ("./x.txt", "x"), ("./.p.png", "h")] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, name, data.as_bytes()).unwrap();
        }
        let tar = tar.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        gz.write_all(&tar).unwrap();
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), Default::default());
        bz.write_all(&tar).unwrap();
        for (name, bytes) in [("a.cbt", tar), ("b.cbt", gz.finish().unwrap()), ("c.cbt", bz.finish().unwrap())] {
            let file = dir.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            let pages = comic_pages(&file).unwrap();
            assert_eq!(pages.len(), 2, "{name}: {pages:?}");
            assert!(pages[0].ends_with("p9.png"));
            assert_eq!(comic_page(&file, &pages[1]).unwrap(), b"ten");
            assert!(comic_page(&file, "nope").is_err());
            // A changed file is read again.
            std::fs::write(&file, "no archive").unwrap();
            assert!(comic_pages(&file).is_err());
        }
    }

    #[test]
    fn damaged_dvi_files_still_give_their_text() {
        let mut dvi = [&[247, 2][..], &[0; 12], &[3], b"abc", &[243, 0], &[0; 13], &[5], b"cmr10", &[139], &[0; 44], &[171]].concat();
        dvi.extend(b"First line\x9d\x00\x01_\x90second\x8f\x05one\x8c\x8b\x00page\xf8\x00tail");
        assert_eq!(dvi_text(&dvi), "First line\nsecond one\n\npage");
        assert_eq!(dvi_text(b""), "");
    }

    #[test]
    fn text_with_the_name_of_another_format_is_found() {
        let dir = tempfile::tempdir().unwrap();
        for (name, data, text) in [("a.avro", &b"Obj\x01\nAvro routing fixture.\n"[..], "Obj\nAvro routing fixture."), ("a.orc", b"ORC\x00\x01\x02ab", ""), ("a.mp4", b"\xff\xfe", ""), ("a.zip", b"", "")] {
            let file = dir.path().join(name);
            std::fs::write(&file, data).unwrap();
            assert_eq!(found_text(&file).unwrap(), text, "{name}");
        }
    }

    #[test]
    fn djvu_and_its_xml_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        for (data, kind) in [("AT&TFORM....", Some("djvu")), ("<?xml version=\"1.0\"?>\n<DjVuXML>", Some("djvutext")), ("hello", None)] {
            let file = dir.path().join("a.djv");
            std::fs::write(&file, data).unwrap();
            assert_eq!(djvu_type(&file), kind);
        }
    }

    #[test]
    fn broken_djvu_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.djvu");
        std::fs::write(&file, b"AT&TFORM\0\0\0\x20DJVUINFO\0\0\0\x0a\0\x10").unwrap();
        assert!(djvu_to_pdf(&file).is_err());
    }

    #[test]
    fn word_documents_convert_when_libreoffice_is_installed() {
        if installed(&["soffice"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for name in ["my report v1.2.docx", "a.dotm"] {
            let file = dir.path().join(name);
            std::fs::write(&file, crate::export::markdown_to_docx("# Hello", "t").unwrap()).unwrap();
            assert!(office_to_pdf(&file).unwrap().starts_with(b"%PDF"), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn slow_programs_are_stopped_with_their_children() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 77.125; true"]);
        assert!(run(&mut command, Duration::from_millis(200)).is_err());
        let left = Command::new("pgrep").args(["-f", "^sleep 77.125"]).output().unwrap();
        assert!(left.stdout.is_empty());
    }

    #[test]
    fn calibre_converts_when_installed() {
        if installed(&["ebook-convert"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "Hello book\n").unwrap();
        assert!(ebook_to_epub(&file).unwrap().starts_with(b"PK"));
        let kfx = dir.path().join("a.kfx");
        std::fs::write(&kfx, "CONT").unwrap();
        assert!(ebook_to_epub(&kfx).unwrap_err().contains("KFX Input"));
    }

    #[test]
    fn postscript_converts_when_ghostscript_is_installed() {
        if installed(&["gs"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.ps");
        std::fs::write(&file, "%!PS\n/Helvetica findfont 20 scalefont setfont 50 50 moveto (hi) show showpage\n").unwrap();
        assert!(postscript_to_pdf(&file).unwrap().starts_with(b"%PDF"));
        std::fs::write(&file, "%!PS\nnonsense_operator\n").unwrap();
        assert!(postscript_to_pdf(&file).is_err());
    }
}
