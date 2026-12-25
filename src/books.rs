//! Files the readers in `ui/js/documents.js` need help with: comic archives
//! (CBZ, CBR), and formats converted by an installed program (PostScript, DVI,
//! LaTeX, Word, KFX).

use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif", "svg"];

fn is_page(name: &str) -> bool {
    let hidden = name.split(['/', '\\']).any(|part| part.starts_with('.') || part == "__MACOSX");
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
fn is_zip(path: &Path) -> std::io::Result<bool> {
    let mut magic = Vec::new();
    std::fs::File::open(path)?.take(2).read_to_end(&mut magic)?;
    Ok(magic == b"PK")
}

fn zip_archive(path: &Path) -> Result<zip::ZipArchive<impl Read + Seek>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())
}

/// Names of a comic's pages in reading order.
pub fn comic_pages(path: &Path) -> Result<Vec<String>, String> {
    let names: Vec<String> = if is_zip(path).map_err(|e| e.to_string())? {
        zip_archive(path)?.file_names().map(String::from).collect()
    } else {
        unrar::Archive::new(path)
            .open_for_listing()
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|entry| entry.filename.to_string_lossy().into_owned())
            .collect()
    };
    let mut pages: Vec<String> = names.into_iter().filter(|n| is_page(n)).collect();
    if pages.is_empty() {
        return Err("This archive contains no pictures".to_string());
    }
    pages.sort_by_cached_key(|n| natural_key(n));
    Ok(pages)
}

pub fn comic_page(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    if is_zip(path).map_err(|e| e.to_string())? {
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

const NOT_CONVERTED: &str = "The file could not be converted; it may be damaged or protected";

/// Run a converter that writes `output`, stopping it after `limit`.
fn convert(mut command: Command, output: &Path, limit: Duration) -> Result<Vec<u8>, String> {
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

fn temp_output(ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tomarkdown-{}.{ext}", uuid::Uuid::new_v4()))
}

fn installed(names: &[&str]) -> Option<PathBuf> {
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
pub fn word_to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    static OFFICE: Mutex<()> = Mutex::new(()); // one at a time per profile
    let office = installed(&[
        "soffice",
        "libreoffice",
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        "C:\\Program Files\\LibreOffice\\program\\soffice.exe",
    ])
    .ok_or("Opening Word documents needs LibreOffice, which is not installed")?;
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
        .args(["--convert-to", "pdf", "--outdir"])
        .arg(&work.0)
        .arg(path);
    let output = work.0.join(path.file_stem().unwrap_or_default()).with_added_extension("pdf");
    convert(command, &output, Duration::from_secs(120))
}

/// Convert an e-book with Calibre, for formats without an open reader.
pub fn ebook_to_epub(path: &Path) -> Result<Vec<u8>, String> {
    let calibre = installed(&[
        "ebook-convert",
        "ebook-convert.exe",
        "/Applications/calibre.app/Contents/MacOS/ebook-convert",
        "C:\\Program Files\\Calibre2\\ebook-convert.exe",
    ])
    .ok_or("Opening this e-book needs Calibre (for KFX, with its \"KFX Input\" plugin), which is not installed")?;
    let output = temp_output("epub");
    let mut command = Command::new(calibre);
    command.arg(path).arg(&output);
    convert(command, &output, Duration::from_secs(300)).map_err(|e| {
        let kfx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kfx"));
        if kfx { format!("{e}. KFX files also need the \"KFX Input\" plugin in Calibre") } else { e }
    })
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
    fn word_documents_convert_when_libreoffice_is_installed() {
        if installed(&["soffice"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for name in ["my report v1.2.docx", "a.dotm"] {
            let file = dir.path().join(name);
            std::fs::write(&file, crate::export::markdown_to_docx("# Hello", "t").unwrap()).unwrap();
            assert!(word_to_pdf(&file).unwrap().starts_with(b"%PDF"), "{name}");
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
        std::fs::write(&kfx, "x").unwrap();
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
