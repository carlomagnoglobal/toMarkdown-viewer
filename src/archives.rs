//! What is inside archives, disk images and packages. They are told apart by
//! their content, not by their name. Nothing in them is ever run.

use crate::file_types::extension_of;
use crate::programs;
use crate::tables::{self, Entry};
use serde::Serialize;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

#[derive(Serialize, Debug, Default)]
pub struct Report {
    /// "ZIP archive", "Linux program", …
    pub format: String,
    /// What the user should know, such as a name that does not fit.
    pub note: String,
    pub facts: Vec<(String, String)>,
    pub entries: Vec<Entry>,
    pub sheets: Vec<Sheet>,
    /// Whether its files can be opened and unpacked.
    pub unpacks: bool,
}

#[derive(Serialize, Debug)]
pub struct Sheet {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Rows in all; `rows` may have fewer.
    pub total: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    Gzip,
    Bzip2,
    Xz,
    Lzma,
    Zstd,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Zip,
    SevenZip,
    Rar,
    Tar,
    Cpio,
    Packed(Codec),
    Ar,
    Rpm,
    Iso,
    Compound,
    Xar,
    Dmg,
    Elf,
    Pe,
    MachO,
    Wasm,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Zip => "ZIP archive",
            Kind::SevenZip => "7-Zip archive",
            Kind::Rar => "RAR archive",
            Kind::Tar => "TAR archive",
            Kind::Cpio => "CPIO archive",
            Kind::Packed(Codec::Gzip) => "gzip file",
            Kind::Packed(Codec::Bzip2) => "bzip2 file",
            Kind::Packed(Codec::Xz) => "XZ file",
            Kind::Packed(Codec::Lzma) => "LZMA file",
            Kind::Packed(Codec::Zstd) => "Zstandard file",
            Kind::Ar => "AR archive",
            Kind::Rpm => "RPM package",
            Kind::Iso => "disc image (ISO 9660)",
            Kind::Compound => "Windows Installer package",
            Kind::Xar => "macOS installer package",
            Kind::Dmg => "macOS disk image",
            Kind::Elf => "Linux program",
            Kind::Pe => "Windows program",
            Kind::MachO => "macOS program",
            Kind::Wasm => "WebAssembly module",
        }
    }
}

/// Types that are opened here by their name.
pub const EXTENSIONS: &[&str] = &[
    "zip", "jar", "war", "ear", "apk", "aab", "ipa", "whl", "nupkg", "vsix", "xpi", "7z", "rar", "tar", "tgz", "tbz", "tbz2", "txz", "tzst", "gz", "bz2", "xz",
    "zst", "lzma", "cpio", "deb", "rpm", "iso", "msi", "msix", "appx", "pkg", "dmg", "exe", "dll", "so", "dylib", "appimage", "wasm",
];

/// What a name promises.
fn promised(ext: &str) -> Option<(Kind, &'static str)> {
    Some(match ext {
        "zip" => (Kind::Zip, "a ZIP archive"),
        "jar" | "war" | "ear" => (Kind::Zip, "a Java archive"),
        "apk" | "aab" => (Kind::Zip, "an Android app"),
        "ipa" => (Kind::Zip, "an iPhone app"),
        "7z" => (Kind::SevenZip, "a 7-Zip archive"),
        "rar" => (Kind::Rar, "a RAR archive"),
        "tar" => (Kind::Tar, "a TAR archive"),
        "gz" | "tgz" => (Kind::Packed(Codec::Gzip), "a gzip file"),
        "bz2" | "tbz" | "tbz2" => (Kind::Packed(Codec::Bzip2), "a bzip2 file"),
        "xz" | "txz" => (Kind::Packed(Codec::Xz), "an XZ file"),
        "zst" | "tzst" => (Kind::Packed(Codec::Zstd), "a Zstandard file"),
        "lzma" => (Kind::Packed(Codec::Lzma), "an LZMA file"),
        "cpio" => (Kind::Cpio, "a CPIO archive"),
        "deb" => (Kind::Ar, "a Debian package"),
        "rpm" => (Kind::Rpm, "an RPM package"),
        "iso" => (Kind::Iso, "a disc image"),
        "msi" => (Kind::Compound, "a Windows Installer package"),
        "pkg" => (Kind::Xar, "a macOS installer package"),
        "dmg" => (Kind::Dmg, "a macOS disk image"),
        "exe" => (Kind::Pe, "a Windows program"),
        "dll" => (Kind::Pe, "a Windows library"),
        "so" => (Kind::Elf, "a Linux library"),
        "appimage" => (Kind::Elf, "a Linux program"),
        "dylib" => (Kind::MachO, "a macOS library"),
        "wasm" => (Kind::Wasm, "a WebAssembly module"),
        _ => return None,
    })
}

fn is_tar(start: &[u8]) -> bool {
    if start.len() < 512 {
        return false;
    }
    let sum = start[..512].iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u64 }).sum::<u64>();
    octal(&start[148..156]) == Some(sum)
}

fn octal(field: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(field).ok()?.trim_matches(['\0', ' ']);
    u64::from_str_radix(text, 8).ok()
}

fn stream_kind(start: &[u8]) -> Option<Kind> {
    Some(match start {
        _ if start.starts_with(b"\x1f\x8b\x08") => Kind::Packed(Codec::Gzip),
        [b'B', b'Z', b'h', b'1'..=b'9', 0x31, 0x41, ..] | [b'B', b'Z', b'h', b'1'..=b'9', 0x17, 0x72, ..] => Kind::Packed(Codec::Bzip2),
        _ if start.starts_with(b"\xfd7zXZ\0") => Kind::Packed(Codec::Xz),
        _ if start.starts_with(b"\x28\xb5\x2f\xfd") => Kind::Packed(Codec::Zstd),
        _ if start.starts_with(b"\x5d\0\0") && start.len() > 13 => Kind::Packed(Codec::Lzma),
        _ if start.starts_with(b"070701") || start.starts_with(b"070702") || start.starts_with(b"070707") => Kind::Cpio,
        _ => return None,
    })
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut start = Vec::new();
    file.by_ref().take(4096).read_to_end(&mut start).ok()?;
    if let Some(kind) = stream_kind(&start) {
        return Some(kind);
    }
    let long = |at: usize| start.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    Some(match &start[..] {
        s if s.starts_with(b"PK\x03\x04") || s.starts_with(b"PK\x05\x06") || s.starts_with(b"PK\x07\x08") => Kind::Zip,
        s if s.starts_with(b"7z\xbc\xaf\x27\x1c") => Kind::SevenZip,
        s if s.starts_with(b"Rar!\x1a\x07") => Kind::Rar,
        s if s.starts_with(b"!<arch>\n") => Kind::Ar,
        s if s.starts_with(b"\xed\xab\xee\xdb") => Kind::Rpm,
        s if s.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") => Kind::Compound,
        s if s.starts_with(b"xar!") => Kind::Xar,
        s if s.starts_with(b"\x7fELF") => Kind::Elf,
        s if s.starts_with(b"\0asm") => Kind::Wasm,
        s if s.starts_with(b"MZ") && long(0x3c).is_some_and(|at| start.get(at as usize..at as usize + 4).is_none_or(|p| p == b"PE\0\0")) => Kind::Pe,
        s if [&b"\xfe\xed\xfa\xce"[..], b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe"].iter().any(|m| s.starts_with(m)) => Kind::MachO,
        // Java classes begin so too, with a version where this has a count.
        s if s.starts_with(b"\xca\xfe\xba\xbe") && s.get(4..8).is_some_and(|n| n[..3] == [0, 0, 0] && n[3] < 30) => Kind::MachO,
        s if is_tar(s) => Kind::Tar,
        _ => {
            let at = |file: &mut std::fs::File, from: SeekFrom, magic: &[u8]| {
                let mut found = vec![0; magic.len()];
                file.seek(from).and_then(|_| file.read_exact(&mut found)).is_ok() && found == magic
            };
            if at(&mut file, SeekFrom::Start(0x8001), b"CD001") {
                Kind::Iso
            } else if at(&mut file, SeekFrom::End(-512), b"koly") {
                Kind::Dmg
            } else if start.len() >= 1024 && start.iter().all(|b| *b == 0) && extension_of(path) == "tar" {
                Kind::Tar // without files
            } else {
                return None;
            }
        }
    })
}

pub fn is_program(path: &Path) -> bool {
    matches!(kind_of(path), Some(Kind::Elf | Kind::Pe | Kind::MachO))
}

/// "2026-05-01 12:00" from seconds since 1970; empty for none.
fn date(seconds: i64) -> String {
    if seconds <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(seconds, 0).map_or(String::new(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

enum Step {
    Skip,
    Read,
    Stop,
}

/// Is shown each entry of an archive, and may read it.
trait Visitor {
    fn entry(&mut self, entry: Entry) -> Step;
    fn data(&mut self, data: &mut dyn Read) -> Result<(), String>;
}

/// `size` of an entry whose size is only known after unpacking.
const UNKNOWN: u64 = u64::MAX;

#[derive(Default)]
struct List(Vec<Entry>);
impl Visitor for List {
    fn entry(&mut self, entry: Entry) -> Step {
        let step = if entry.size == UNKNOWN { Step::Read } else { Step::Skip };
        self.0.push(entry);
        step
    }
    fn data(&mut self, data: &mut dyn Read) -> Result<(), String> {
        let size = std::io::copy(&mut data.take(tables::MAX_UNPACKED), &mut std::io::sink()).map_err(|e| e.to_string())?;
        self.0.last_mut().expect("entry() was called").size = size;
        Ok(())
    }
}

/// Unpacks the entry with this number.
struct One {
    index: usize,
    next: usize,
    to: PathBuf,
    done: bool,
}
impl Visitor for One {
    fn entry(&mut self, entry: Entry) -> Step {
        let found = self.next == self.index;
        self.next += 1;
        if self.done {
            return Step::Stop;
        }
        if !found || entry.dir || entry.link.is_some() {
            return Step::Skip;
        }
        self.to.push(tables::safe_name(entry.name.trim_end_matches('/').rsplit('/').next().unwrap_or_default()));
        Step::Read
    }
    fn data(&mut self, data: &mut dyn Read) -> Result<(), String> {
        self.done = true;
        write(&self.to, data, &mut { tables::MAX_UNPACKED })
    }
}

/// Unpacks everything. Symbolic links are left out: they could lead anywhere.
struct All {
    to: PathBuf,
    left: u64,
    current: PathBuf,
    failed: Option<String>,
}
impl Visitor for All {
    fn entry(&mut self, entry: Entry) -> Step {
        if self.failed.is_some() {
            return Step::Stop;
        }
        let Some(name) = inside(&entry.name) else {
            self.failed = Some(format!("Unsafe name in the archive: {}", entry.name));
            return Step::Stop;
        };
        self.current = self.to.join(name);
        if entry.dir {
            if let Err(e) = std::fs::create_dir_all(&self.current) {
                self.failed = Some(e.to_string());
            }
            return Step::Skip;
        }
        let Some(link) = entry.link else { return Step::Read };
        if entry.same {
            // Its content was unpacked before, under the other name.
            let from = inside(&link).map(|name| self.to.join(name)).filter(|from| from.is_file() && *from != self.current);
            let copied = from.ok_or_else(|| format!("{} has the content of {link}, which is not in the archive", entry.name)).and_then(|from| write(&self.current, &mut std::fs::File::open(from).map_err(|e| e.to_string())?, &mut self.left));
            if let Err(e) = copied {
                self.failed = Some(e);
                return Step::Stop;
            }
        }
        Step::Skip
    }
    fn data(&mut self, data: &mut dyn Read) -> Result<(), String> {
        write(&self.current, data, &mut self.left)
    }
}

fn write(to: &Path, data: &mut dyn Read, left: &mut u64) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let written = std::io::copy(&mut data.take(*left + 1), &mut file).map_err(|e| e.to_string())?;
    *left = left.checked_sub(written).ok_or("The archive unpacks to more than 8 GB")?;
    Ok(())
}

/// The path of an entry below the folder it is unpacked to. None if it would
/// lead out of it.
fn inside(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let mut out = PathBuf::new();
    for part in Path::new(name.trim_start_matches('/')).components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty() || name.trim_matches(['.', '/']).is_empty()).then_some(out)
}

/// What is packed as a whole in a file.
fn inner_kind(path: &Path, codec: Codec) -> Option<Kind> {
    let file = BufReader::new(std::fs::File::open(path).ok()?);
    let start = peek(&mut *unpacker(codec, file).ok()?, 512).ok()?;
    if is_tar(&start) { Some(Kind::Tar) } else { stream_kind(&start) }
}

/// Gives no more than an archive may unpack to: a small file can hold
/// endless zeros.
fn unpacker<'a>(codec: Codec, data: impl BufRead + 'a) -> Result<Box<dyn Read + 'a>, String> {
    let data: Box<dyn Read + 'a> = match codec {
        Codec::Gzip => Box::new(flate2::bufread::MultiGzDecoder::new(data)),
        Codec::Bzip2 => Box::new(bzip2::bufread::MultiBzDecoder::new(data)),
        Codec::Xz => Box::new(liblzma::bufread::XzDecoder::new_multi_decoder(data)),
        Codec::Lzma => {
            let stream = liblzma::stream::Stream::new_lzma_decoder(1 << 30).map_err(|e| e.to_string())?;
            Box::new(liblzma::bufread::XzDecoder::new_stream(data, stream))
        }
        Codec::Zstd => Box::new(zstd::stream::read::Decoder::with_buffer(data).map_err(|e| e.to_string())?),
    };
    Ok(Box::new(data.take(tables::MAX_UNPACKED + 1)))
}

/// Reads as much as there is, up to `count`.
fn peek(data: &mut dyn Read, count: usize) -> Result<Vec<u8>, String> {
    let mut start = Vec::new();
    data.take(count as u64).read_to_end(&mut start).map_err(|e| e.to_string())?;
    Ok(start)
}

/// The files in a stream: of the archive in it, or itself, named `name`.
fn stream(data: &mut dyn Read, name: &str, prefix: &str, out: &mut dyn Visitor) -> Result<bool, String> {
    let start = peek(data, 512)?;
    let kind = if is_tar(&start) { Some(Kind::Tar) } else { stream_kind(&start) };
    let mut data = Cursor::new(start).chain(data);
    match kind {
        Some(Kind::Tar) => tar(&mut data, prefix, out),
        Some(Kind::Cpio) => cpio(&mut data, prefix, out),
        _ => {
            let entry = Entry { name: format!("{prefix}{name}"), dir: false, size: UNKNOWN, packed: 0, modified: String::new(), encrypted: false, link: None, same: false };
            match out.entry(entry) {
                Step::Read => out.data(&mut data).map(|_| true),
                Step::Skip => Ok(true),
                Step::Stop => Ok(false),
            }
        }
    }
}

/// These return whether to go on.
fn tar(data: &mut dyn Read, prefix: &str, out: &mut dyn Visitor) -> Result<bool, String> {
    let mut archive = tar::Archive::new(data);
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue;
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = name.strip_prefix("./").unwrap_or(&name);
        if name.is_empty() || name == "." {
            continue;
        }
        let same = kind.is_hard_link();
        let link = match entry.link_name_bytes() {
            Some(to) if same => {
                let to = String::from_utf8_lossy(&to);
                Some(format!("{prefix}{}", to.strip_prefix("./").unwrap_or(&to)))
            }
            Some(to) if kind.is_symlink() => Some(String::from_utf8_lossy(&to).into_owned()),
            _ if kind.is_character_special() || kind.is_block_special() || kind.is_fifo() => Some("(device)".to_string()),
            _ => None,
        };
        let found = Entry {
            name: format!("{prefix}{name}"),
            dir: kind.is_dir(),
            size: if link.is_some() { 0 } else { entry.size() },
            packed: 0,
            modified: date(entry.header().mtime().unwrap_or(0) as i64),
            encrypted: false,
            link,
            same,
        };
        match out.entry(found) {
            Step::Read => out.data(&mut entry)?,
            Step::Skip => {}
            Step::Stop => return Ok(false),
        }
    }
    Ok(true)
}

/// Files with several names have their content only at the last one in CPIO
/// archives. The others wait here until it has been read.
#[derive(Default)]
struct Names(std::collections::HashMap<(u64, u64), Vec<Entry>>);
impl Names {
    /// False to stop.
    fn give(&mut self, key: (u64, u64), content: &str, out: &mut dyn Visitor) -> bool {
        self.0.remove(&key).unwrap_or_default().into_iter().all(|e| !matches!(out.entry(Entry { link: Some(content.to_string()), same: true, ..e }), Step::Stop))
    }
    /// Those whose content did not come were empty.
    fn rest(&mut self, out: &mut dyn Visitor) -> Result<bool, String> {
        let mut left: Vec<_> = std::mem::take(&mut self.0).into_values().flatten().collect();
        left.sort_by(|a, b| a.name.cmp(&b.name));
        for e in left {
            match out.entry(e) {
                Step::Read => out.data(&mut std::io::empty())?,
                Step::Skip => {}
                Step::Stop => return Ok(false),
            }
        }
        Ok(true)
    }
}

fn cpio(data: &mut dyn Read, prefix: &str, out: &mut dyn Visitor) -> Result<bool, String> {
    const DAMAGED: &str = "The archive is damaged";
    let skip = |data: &mut dyn Read, n: u64| -> Result<(), String> {
        let skipped = std::io::copy(&mut data.take(n), &mut std::io::sink()).map_err(|e| e.to_string())?;
        if skipped == n { Ok(()) } else { Err(DAMAGED.into()) }
    };
    let mut names = Names::default();
    loop {
        let mut magic = [0; 6];
        data.read_exact(&mut magic).map_err(|_| DAMAGED)?;
        let old = &magic == b"070707";
        if !old && &magic != b"070701" && &magic != b"070702" {
            return Err(DAMAGED.into());
        }
        let mut head = vec![0; if old { 70 } else { 104 }];
        data.read_exact(&mut head).map_err(|_| DAMAGED)?;
        let number = |from: usize, len: usize| std::str::from_utf8(&head[from..from + len]).ok().and_then(|t| u64::from_str_radix(t, if old { 8 } else { 16 }).ok()).ok_or(DAMAGED);
        let (mode, time, name_len, size) = if old { (number(12, 6)?, number(42, 11)?, number(53, 6)?, number(59, 11)?) } else { (number(8, 8)?, number(40, 8)?, number(88, 8)?, number(48, 8)?) };
        if name_len > 65536 {
            return Err(DAMAGED.into());
        }
        let mut name = vec![0; name_len as usize];
        data.read_exact(&mut name).map_err(|_| DAMAGED)?;
        let pad = |n: u64| if old { 0 } else { (4 - n % 4) % 4 };
        skip(data, pad(110 + name_len))?;
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        if name == "TRAILER!!!" {
            return names.rest(out);
        }
        let mut rest = data.take(size);
        let name = name.strip_prefix("./").or(name.strip_prefix('/')).unwrap_or(&name);
        if name != "." && !name.is_empty() {
            let link = match mode & 0o170000 {
                0o120000 => {
                    let mut to = Vec::new();
                    rest.by_ref().take(4096).read_to_end(&mut to).map_err(|e| e.to_string())?;
                    Some(String::from_utf8_lossy(&to).into_owned())
                }
                0o040000 | 0o100000 | 0 => None,
                _ => Some("(device)".to_string()),
            };
            let entry = Entry { name: format!("{prefix}{name}"), dir: mode & 0o170000 == 0o040000, size: if link.is_some() { 0 } else { size }, packed: 0, modified: date(time as i64), encrypted: false, link, same: false };
            // Old archives have the content at every name.
            let key = (number(0, 8)?, if old { 0 } else { number(56, 8)? << 32 | number(64, 8)? });
            let several = !old && entry.link.is_none() && !entry.dir && number(32, 8)? > 1;
            if several && size == 0 {
                names.0.entry(key).or_default().push(entry);
            } else {
                let name = entry.name.clone();
                match out.entry(entry) {
                    Step::Read => out.data(&mut rest)?,
                    Step::Skip => {}
                    Step::Stop => return Ok(false),
                }
                if several && !names.give(key, &name, out) {
                    return Ok(false);
                }
            }
        }
        let left = rest.limit();
        skip(data, left + pad(size))?;
    }
}

/// Runs `each` for the members of an AR archive (.deb, .a), with their data.
fn ar(path: &Path, each: &mut dyn FnMut(&str, u64, i64, &mut dyn Read) -> Result<bool, String>) -> Result<(), String> {
    const DAMAGED: &str = "The archive is damaged";
    let mut file = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    file.seek(SeekFrom::Start(8)).map_err(|e| e.to_string())?;
    let mut long_names = String::new();
    loop {
        let head = peek(&mut file, 60)?;
        if head.is_empty() {
            return Ok(());
        }
        if head.len() < 60 || &head[58..] != b"`\n" {
            return Err(DAMAGED.into());
        }
        let field = |r: std::ops::Range<usize>| String::from_utf8_lossy(&head[r]).trim().to_string();
        let size: u64 = field(48..58).parse().map_err(|_| DAMAGED)?;
        let mut name = field(0..16);
        let mut data = file.by_ref().take(size);
        if name == "//" {
            data.read_to_string(&mut long_names).map_err(|_| DAMAGED)?;
        } else {
            if let Some(n) = name.strip_prefix("#1/").and_then(|n| n.parse::<usize>().ok()) {
                name = String::from_utf8_lossy(&peek(&mut data, n.min(65536))?).trim_end_matches('\0').to_string();
            } else if let Some(at) = name.strip_prefix('/').and_then(|n| n.parse::<usize>().ok()) {
                name = long_names.get(at..).and_then(|t| t.lines().next()).unwrap_or_default().trim_end_matches('/').to_string();
            }
            let is_index = matches!(name.as_str(), "/" | "/SYM64/") || name.starts_with("__.SYMDEF");
            let left = data.limit();
            if !is_index && !each(name.trim_end_matches('/'), left, field(16..28).parse().unwrap_or(0), &mut data)? {
                return Ok(());
            }
        }
        let left = data.limit() + size % 2;
        file.seek_relative(left as i64).map_err(|e| e.to_string())?;
    }
}

/// The headers of an RPM package: number → texts. The file is left at its content.
fn rpm_header(file: &mut (impl Read + Seek)) -> Result<std::collections::HashMap<u32, Vec<String>>, String> {
    const DAMAGED: &str = "The package is damaged";
    let mut read = |last: bool| -> Result<_, String> {
        let mut head = [0; 16];
        file.read_exact(&mut head).map_err(|_| DAMAGED)?;
        let long = |b: &[u8]| u32::from_be_bytes(b[..4].try_into().unwrap());
        let (count, size) = (long(&head[8..]) as usize, long(&head[12..]) as usize);
        if head[..3] != [0x8e, 0xad, 0xe8] || count > 100_000 || size > 256 << 20 {
            return Err(DAMAGED.to_string());
        }
        let index = peek(file, count * 16)?;
        let data = peek(file, size)?;
        if data.len() < size {
            return Err(DAMAGED.to_string());
        }
        if !last {
            file.seek_relative(((8 - size % 8) % 8) as i64).map_err(|e| e.to_string())?;
        }
        let mut found = std::collections::HashMap::new();
        for e in index.chunks_exact(16) {
            let (tag, kind, at, n) = (long(e), long(&e[4..]), long(&e[8..]) as usize, long(&e[12..]) as usize);
            let from = data.get(at..).unwrap_or_default();
            let values: Vec<String> = match kind {
                3 => from.chunks_exact(2).take(n).map(|b| u16::from_be_bytes([b[0], b[1]]).to_string()).collect(),
                4 => from.chunks_exact(4).take(n).map(|b| long(b).to_string()).collect(),
                5 => from.chunks_exact(8).take(n).map(|b| u64::from_be_bytes(b.try_into().unwrap()).to_string()).collect(),
                6 | 8 | 9 => from.split(|b| *b == 0).take(n).map(|t| String::from_utf8_lossy(t).into_owned()).collect(),
                _ => continue,
            };
            found.insert(tag, values);
        }
        Ok(found)
    };
    read(false)?;
    read(true)
}

fn open_rpm(path: &Path) -> Result<(std::collections::HashMap<u32, Vec<String>>, BufReader<std::fs::File>), String> {
    let mut file = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    file.seek(SeekFrom::Start(96)).map_err(|e| e.to_string())?;
    Ok((rpm_header(&mut file)?, file))
}

/// Newer packages leave out what their headers already say of each file.
fn rpm_content(data: &mut dyn Read, head: &std::collections::HashMap<u32, Vec<String>>, out: &mut dyn Visitor) -> Result<(), String> {
    const DAMAGED: &str = "The package is damaged";
    let of = |tag: u32, i: usize| head.get(&tag).and_then(|v| v.get(i));
    let number = |tag: u32, i: usize| of(tag, i).and_then(|n| n.parse::<u64>().ok());
    let skip = |data: &mut dyn Read, n: u64| -> Result<(), String> {
        let skipped = std::io::copy(&mut data.take(n), &mut std::io::sink()).map_err(|e| e.to_string())?;
        if skipped == n { Ok(()) } else { Err(DAMAGED.into()) }
    };
    // The number of the last name of each file.
    let file_of = |i: usize| number(1096, i).map(|n| (n, number(1095, i).unwrap_or(0)));
    let mut last = std::collections::HashMap::new();
    let mut i = 0;
    while let Some(key) = file_of(i) {
        last.insert(key, i);
        i += 1;
    }
    let mut names = Names::default();
    loop {
        let mut start = [0; 16];
        data.read_exact(&mut start).map_err(|_| DAMAGED)?;
        if start.starts_with(b"070701") {
            return names.rest(out).map(|_| ()); // the end
        }
        let i = std::str::from_utf8(&start[6..14]).ok().filter(|_| start.starts_with(b"07070X")).and_then(|n| usize::from_str_radix(n, 16).ok()).ok_or(DAMAGED)?;
        let folder = number(1116, i).and_then(|d| of(1118, d as usize)).ok_or(DAMAGED)?;
        let name = format!("{}{}", folder.trim_start_matches('/'), of(1117, i).ok_or(DAMAGED)?);
        let mode = number(1030, i).unwrap_or(0) & 0o170000;
        let dir = mode == 0o040000;
        let size = if dir { 0 } else { number(5008, i).or(number(1028, i)).unwrap_or(0) };
        let link = match mode {
            0o120000 => Some(of(1036, i).cloned().unwrap_or_default()),
            0o040000 | 0o100000 | 0 => None,
            _ => Some("(device)".to_string()),
        };
        let shown = if link.is_some() { 0 } else { size };
        let key = file_of(i).filter(|_| !dir && link.is_none());
        let waits = key.is_some_and(|k| last.get(&k).is_some_and(|n| *n > i));
        let entry = Entry { name: name.clone(), dir, size: shown, packed: 0, modified: date(number(1034, i).unwrap_or(0) as i64), encrypted: false, link, same: false };
        if let Some(key) = key.filter(|_| waits) {
            names.0.entry(key).or_default().push(entry);
            continue;
        }
        let mut rest = data.take(size);
        match out.entry(entry) {
            Step::Read => out.data(&mut rest)?,
            Step::Skip => {}
            Step::Stop => return Ok(()),
        }
        if key.is_some_and(|key| !names.give(key, &name, out)) {
            return Ok(());
        }
        let left = rest.limit();
        skip(data, left + (4 - size % 4) % 4)?;
    }
}

struct IsoFile {
    entry: Entry,
    at: u64,
}

fn iso_files(file: &mut std::fs::File, facts: &mut Vec<(String, String)>) -> Result<Vec<IsoFile>, String> {
    const DAMAGED: &str = "The disc image is damaged";
    let long = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap()) as u64;
    let mut read = |at: u64, len: usize| -> Result<Vec<u8>, String> {
        file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        let data = peek(file, len)?;
        if data.len() < len { Err(DAMAGED.into()) } else { Ok(data) }
    };
    let (mut main, mut wide) = (None, None);
    for i in 16..64 {
        let d = read(i * 2048, 2048)?;
        match d[0] {
            _ if &d[1..6] != b"CD001" => break,
            1 if main.is_none() => main = Some(d),
            2 if [b"%/@", b"%/C", b"%/E"].iter().any(|e| d[88..91] == e[..]) => wide = Some(d),
            255 => break,
            _ => {}
        }
    }
    let main = main.ok_or(DAMAGED)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim_matches(['\0', ' ']).to_string();
    let made = text(&main[813..829]);
    for (name, value) in [("Volume", text(&main[40..72])), ("Publisher", text(&main[318..446])), ("Made with", text(&main[574..702]))] {
        if !value.is_empty() {
            facts.push((name.to_string(), value));
        }
    }
    if made.len() >= 14 && made.bytes().all(|b| b.is_ascii_digit()) && !made.starts_with("0000") {
        let zone = if main[829] == 0 { " UTC" } else { "" };
        facts.push(("Created".into(), format!("{}-{}-{} {}:{}{zone}", &made[..4], &made[4..6], &made[6..8], &made[8..10], &made[10..12])));
    }
    // Long names are in the "Rock Ridge" fields, or in a second list.
    let root = long(&main[158..]) * 2048;
    let first = read(root, 2048)?;
    let rock = first[..first[0] as usize].windows(2).any(|w| w == b"SP" || w == b"RR" || w == b"PX");
    let (top, joliet) = match &wide {
        Some(d) if !rock => (d, true),
        _ => (&main, false),
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut folders = vec![(String::new(), long(&top[158..]), long(&top[166..]))];
    while let Some((folder, at, size)) = folders.pop() {
        if !seen.insert(at) || size > 64 << 20 || out.len() > 1_000_000 {
            continue;
        }
        let data = read(at * 2048, size as usize)?;
        let mut i = 0;
        while i < data.len() {
            let len = data[i] as usize;
            if len == 0 {
                i = (i / 2048 + 1) * 2048; // the rest of a block is empty
                continue;
            }
            let Some(r) = data.get(i..i + len).filter(|r| r.len() > 33 && r.len() >= 33 + r[32] as usize) else { return Err(DAMAGED.into()) };
            i += len;
            let raw = &r[33..33 + r[32] as usize];
            if raw == [0] || raw == [1] {
                continue;
            }
            let mut name = if joliet { raw.chunks_exact(2).map(|c| char::from_u32(u16::from_be_bytes([c[0], c[1]]) as u32).unwrap_or('\u{fffd}')).collect() } else { String::from_utf8_lossy(raw).into_owned() };
            name = name.split(';').next().unwrap_or_default().trim_end_matches('.').to_string();
            let mut link = None;
            let mut fields = &r[(33 + raw.len() + (raw.len() + 1) % 2).min(r.len())..];
            let mut long_name = String::new();
            while rock && fields.len() >= 4 && fields[2] >= 4 && fields[2] as usize <= fields.len() {
                let (field, rest) = fields.split_at(fields[2] as usize);
                match &field[..2] {
                    b"NM" if field.len() > 5 => long_name.push_str(&String::from_utf8_lossy(&field[5..])),
                    b"SL" => link = Some("(link)".to_string()),
                    _ => {}
                }
                fields = rest;
            }
            if !long_name.is_empty() {
                name = long_name;
            }
            let dir = r[25] & 2 != 0;
            let (at, size) = (long(&r[2..]), long(&r[10..]));
            let name = format!("{folder}{name}");
            if dir {
                folders.push((format!("{name}/"), at, size));
            }
            let modified = format!("{:04}-{:02}-{:02} {:02}:{:02}", 1900 + r[18] as u32, r[19], r[20], r[21], r[22]);
            out.push(IsoFile { entry: Entry { name, dir, size: if dir { 0 } else { size }, packed: 0, modified, encrypted: false, link, same: false }, at: at * 2048 });
        }
    }
    out.sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
    Ok(out)
}

struct XarFile {
    entry: Entry,
    at: u64,
    length: u64,
    packed: Option<Codec>,
    zlib: bool,
}

fn xar_files(file: &mut std::fs::File) -> Result<Vec<XarFile>, String> {
    const DAMAGED: &str = "The package is damaged";
    let head = peek(file, 28)?;
    if head.len() < 28 {
        return Err(DAMAGED.into());
    }
    let start = u16::from_be_bytes([head[4], head[5]]) as u64;
    let length = u64::from_be_bytes(head[8..16].try_into().unwrap());
    file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut list = String::new();
    flate2::read::ZlibDecoder::new(file.by_ref().take(length)).take(64 << 20).read_to_string(&mut list).map_err(|_| DAMAGED)?;
    let doc = roxmltree::Document::parse(&list).map_err(|_| DAMAGED)?;
    let mut out = Vec::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("file")) {
        let text = |parent: roxmltree::Node, name: &str| parent.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).unwrap_or_default().trim().to_string();
        let mut names: Vec<String> = node.ancestors().filter(|n| n.has_tag_name("file")).map(|n| text(n, "name")).collect();
        names.reverse();
        let data = node.children().find(|c| c.has_tag_name("data"));
        let number = |name: &str| data.map_or(0, |d| text(d, name).parse().unwrap_or(0));
        let style = data.and_then(|d| d.children().find(|c| c.has_tag_name("encoding"))).and_then(|e| e.attribute("style")).unwrap_or_default().to_string();
        let kind = text(node, "type");
        out.push(XarFile {
            entry: Entry {
                name: names.join("/"),
                dir: kind == "directory",
                size: number("size"),
                packed: number("length"),
                modified: text(node, "mtime").replace('T', " ").chars().take(16).collect(),
                encrypted: false,
                link: (kind != "directory" && kind != "file" && !kind.is_empty()).then(|| format!("({kind})")),
                same: false,
            },
            at: start + length + number("offset"),
            length: number("length"),
            packed: if style.contains("bzip2") { Some(Codec::Bzip2) } else if style.contains("lzma") { Some(Codec::Lzma) } else if style.contains("xz") { Some(Codec::Xz) } else { None },
            zlib: style.contains("gzip"), // they mean zlib
        });
    }
    Ok(out)
}

/// The tables of a Windows Installer package, as (name, columns, rows).
type Tables = Vec<(String, Vec<String>, Vec<Vec<String>>)>;

/// Names of streams in installers are packed: two letters in one character.
fn msi_name(name: &str) -> (bool, String) {
    const LETTERS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._";
    let letter = |n: u32| LETTERS[(n & 63) as usize] as char;
    let table = name.starts_with('\u{4840}');
    let mut out = String::new();
    for c in name.trim_start_matches('\u{4840}').chars() {
        match c as u32 {
            n @ 0x3800..0x4800 => out.extend([letter(n - 0x3800), letter((n - 0x3800) >> 6)]),
            n @ 0x4800..0x4840 => out.push(letter(n - 0x4800)),
            _ => out.push(c),
        }
    }
    (table, out)
}

fn msi_tables(file: &mut cfb::CompoundFile<std::fs::File>) -> Option<Tables> {
    let paths: Vec<_> = file.walk().filter(|e| e.is_stream()).map(|e| (msi_name(e.name()), e.path().to_path_buf())).collect();
    let mut stream = |name: &str| -> Option<Vec<u8>> {
        let (_, path) = paths.iter().find(|((table, n), _)| *table && n == name)?;
        let mut data = Vec::new();
        file.open_stream(path).ok()?.take(64 << 20).read_to_end(&mut data).ok()?;
        Some(data)
    };
    let short = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as usize;
    let (pool, text) = (stream("_StringPool")?, stream("_StringData")?);
    let wide = pool.len() >= 4 && pool[3] & 0x80 != 0;
    let (mut strings, mut at) = (vec![String::new()], 0);
    let mut chunks = pool.chunks_exact(4).skip(1);
    while let Some(c) = chunks.next() {
        let (mut len, uses) = (short(c), short(&c[2..]));
        if len == 0 && uses != 0 {
            let more = chunks.next()?; // longer than 64 KB
            len = (uses << 16) + short(more);
        }
        strings.push(String::from_utf8_lossy(text.get(at..at + len)?).into_owned());
        at += len;
    }
    let index = if wide { 3 } else { 2 };
    // Columns follow each other, each with all its rows.
    let read = |data: &[u8], kinds: &[usize]| -> Vec<Vec<String>> {
        let widths: Vec<usize> = kinds.iter().map(|k| if k & 0x800 != 0 { if k & 0x100 != 0 || k & 0xff == 0 && k & 0x400 != 0 { index } else { 2 } } else { if k & 0xff == 4 { 4 } else { 2 } }).collect();
        let row = widths.iter().sum::<usize>().max(1);
        let count = data.len() / row;
        (0..count.min(20_000))
            .map(|r| {
                let mut from = 0;
                kinds
                    .iter()
                    .zip(&widths)
                    .map(|(kind, width)| {
                        let cell = &data[from + r * width..][..*width];
                        from += width * count;
                        let n = cell.iter().rev().fold(0usize, |n, b| (n << 8) | *b as usize);
                        if kind & 0x800 != 0 {
                            strings.get(n).cloned().unwrap_or_default()
                        } else if n == 0 {
                            String::new()
                        } else if *width == 4 {
                            (n as i64 - 0x8000_0000).to_string()
                        } else {
                            (n as i64 - 0x8000).to_string()
                        }
                    })
                    .collect()
            })
            .collect()
    };
    const TEXT: usize = 0x900;
    let columns = read(&stream("_Columns")?, &[TEXT, 2, TEXT, 2]);
    let mut out = Tables::new();
    for name in read(&stream("_Tables")?, &[TEXT]).into_iter().flatten() {
        let mine: Vec<_> = columns.iter().filter(|c| c[0] == name).collect();
        let kinds: Vec<usize> = mine.iter().map(|c| c[3].parse::<i64>().unwrap_or(0) as usize & 0xffff).map(|k| if k & 0x800 != 0 { k | 0x100 } else { k }).collect();
        if let Some(data) = stream(&name).filter(|_| !kinds.is_empty()) {
            out.push((name, mine.iter().map(|c| c[2].clone()).collect(), read(&data, &kinds)));
        }
    }
    Some(out)
}

pub fn sheet(title: &str, columns: Vec<String>, mut rows: Vec<Vec<String>>) -> Sheet {
    let total = rows.len();
    rows.truncate(2000);
    Sheet { title: title.to_string(), columns, rows, total }
}

/// Goes through the files of an archive.
fn visit(path: &Path, kind: Kind, out: &mut dyn Visitor) -> Result<(), String> {
    let open = || std::fs::File::open(path).map_err(|e| e.to_string());
    match kind {
        Kind::Packed(codec) => {
            let mut file = BufReader::new(open()?);
            // gzip can hold the name that the file had.
            let named = (codec == Codec::Gzip).then(|| {
                let start = file.fill_buf().ok()?;
                flate2::bufread::GzDecoder::new(start).header()?.filename().map(|n| String::from_utf8_lossy(n).into_owned())
            });
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let name = named.flatten().map(|n| tables::safe_name(n.rsplit('/').next().unwrap_or_default())).unwrap_or(stem);
            stream(&mut *unpacker(codec, file)?, &name, "", out)?;
        }
        Kind::Tar => {
            tar(&mut BufReader::new(open()?), "", out)?;
        }
        Kind::Cpio => {
            cpio(&mut BufReader::new(open()?), "", out)?;
        }
        Kind::SevenZip => {
            let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).map_err(|e| e.to_string())?;
            let mut failed = None;
            reader
                .for_each_entries(|e, data| {
                    let entry = seven_entry(e);
                    let go_on = match out.entry(entry) {
                        Step::Read => out.data(data).map(|_| true),
                        Step::Skip => Ok(true),
                        Step::Stop => Ok(false),
                    };
                    match go_on {
                        // Files of a block follow each other: read past this one.
                        Ok(true) => std::io::copy(data, &mut std::io::sink()).map(|_| true).map_err(Into::into),
                        Ok(false) => Ok(false),
                        Err(e) => {
                            failed = Some(e);
                            Ok(false)
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            if let Some(e) = failed {
                return Err(e);
            }
        }
        Kind::Rar => {
            let links = rar_links(path);
            let mut archive = unrar::Archive::new(path).open_for_processing().map_err(|e| e.to_string())?;
            while let Some(header) = archive.read_header().map_err(|e| e.to_string())? {
                archive = match out.entry(rar_entry(header.entry(), &links)) {
                    Step::Read => {
                        if header.entry().unpacked_size > 2 << 30 {
                            return Err("This file is too large to unpack here".into());
                        }
                        let (data, archive) = header.read().map_err(|e| e.to_string())?;
                        out.data(&mut &data[..])?;
                        archive
                    }
                    Step::Skip => header.skip().map_err(|e| e.to_string())?,
                    Step::Stop => return Ok(()),
                };
            }
        }
        Kind::Ar => {
            let deb = is_deb(path);
            ar(path, &mut |name, size, time, data| {
                let part = name.split('.').next().unwrap_or_default();
                if deb && name.contains(".tar") {
                    let start = peek(data, 512)?;
                    let whole = BufReader::new(Cursor::new(start.clone()).chain(data));
                    let prefix = format!("{part}/");
                    return match stream_kind(&start) {
                        Some(Kind::Packed(codec)) => stream(&mut *unpacker(codec, whole)?, name, &prefix, out),
                        _ => stream(&mut { whole }, name, &prefix, out),
                    };
                }
                match out.entry(Entry { name: name.to_string(), dir: false, size, packed: size, modified: date(time), encrypted: false, link: None, same: false }) {
                    Step::Read => out.data(data).map(|_| true),
                    Step::Skip => Ok(true),
                    Step::Stop => Ok(false),
                }
            })?;
        }
        Kind::Rpm => {
            let (head, mut file) = open_rpm(path)?;
            let kind = stream_kind(file.fill_buf().map_err(|e| e.to_string())?);
            let mut data: Box<dyn Read> = match kind {
                Some(Kind::Packed(codec)) => unpacker(codec, file)?,
                _ => Box::new(file),
            };
            let start = peek(&mut *data, 16)?;
            let is_short = start.starts_with(b"07070X");
            let mut data = Cursor::new(start).chain(data);
            if is_short {
                rpm_content(&mut data, &head, out)?;
            } else {
                stream(&mut data, "content", "", out)?;
            }
        }
        Kind::Iso => {
            let mut file = open()?;
            for f in iso_files(&mut file, &mut Vec::new())? {
                let size = f.entry.size;
                match out.entry(f.entry) {
                    Step::Read => {
                        file.seek(SeekFrom::Start(f.at)).map_err(|e| e.to_string())?;
                        out.data(&mut file.by_ref().take(size))?;
                    }
                    Step::Skip => {}
                    Step::Stop => break,
                }
            }
        }
        Kind::Xar => {
            let mut file = open()?;
            for f in xar_files(&mut file)? {
                match out.entry(f.entry) {
                    Step::Read => {
                        file.seek(SeekFrom::Start(f.at)).map_err(|e| e.to_string())?;
                        let data = BufReader::new(file.by_ref().take(f.length));
                        match f.packed {
                            _ if f.zlib => out.data(&mut flate2::bufread::ZlibDecoder::new(data))?,
                            Some(codec) => out.data(&mut *unpacker(codec, data)?)?,
                            None => out.data(&mut { data })?,
                        }
                    }
                    Step::Skip => {}
                    Step::Stop => break,
                }
            }
        }
        Kind::Compound => {
            let mut file = cfb::open(path).map_err(|e| e.to_string())?;
            let streams: Vec<_> = file.walk().filter(|e| e.is_stream()).map(|e| (msi_name(e.name()), e.len(), e.path().to_path_buf())).collect();
            for ((table, name), size, at) in streams {
                // The tables are shown as such.
                if table || name.starts_with('\u{5}') {
                    continue;
                }
                match out.entry(Entry { name, dir: false, size, packed: size, modified: String::new(), encrypted: false, link: None, same: false }) {
                    Step::Read => out.data(&mut file.open_stream(&at).map_err(|e| e.to_string())?)?,
                    Step::Skip => {}
                    Step::Stop => break,
                }
            }
        }
        Kind::Zip | Kind::Dmg | Kind::Elf | Kind::Pe | Kind::MachO | Kind::Wasm => {}
    }
    Ok(())
}

fn seven_entry(e: &sevenz_rust2::ArchiveEntry) -> Entry {
    let modified = if e.has_last_modified_date { std::time::SystemTime::from(e.last_modified_date).duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) } else { 0 };
    Entry { name: e.name().to_string(), dir: e.is_directory(), size: e.size(), packed: e.compressed_size, modified: date(modified as i64), encrypted: false, link: None, same: false }
}

/// The links in a RAR 5 archive, by name; the library gives them as files
/// without content. True for another name of a file.
type RarLinks = std::collections::HashMap<String, (String, bool)>;

fn rar_links(path: &Path) -> RarLinks {
    fn number(b: &mut &[u8]) -> Option<u64> {
        let mut n = 0;
        for shift in (0..63).step_by(7) {
            let (first, rest) = b.split_first()?;
            *b = rest;
            n |= u64::from(first & 0x7f) << shift;
            if first & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }
    fn part<'a>(b: &mut &'a [u8], n: u64) -> Option<&'a [u8]> {
        let (part, rest) = b.split_at_checked(usize::try_from(n).ok()?)?;
        *b = rest;
        Some(part)
    }
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\\', "/");
    let mut out = RarLinks::new();
    let mut read = || -> Option<()> {
        let mut file = BufReader::new(std::fs::File::open(path).ok()?);
        if peek(&mut file, 8).ok()? != b"Rar!\x1a\x07\x01\x00" {
            return None;
        }
        let mut at = 8;
        loop {
            file.seek(SeekFrom::Start(at)).ok()?;
            let start = peek(&mut file, 14).ok()?;
            let mut b = start.get(4..)?; // after the checksum
            let length = number(&mut b).filter(|n| *n <= 2 << 20)?;
            let from = at + (start.len() - b.len()) as u64;
            file.seek(SeekFrom::Start(from)).ok()?;
            let head = peek(&mut file, length as usize).ok()?;
            let mut b = &head[..];
            let (kind, flags) = (number(&mut b)?, number(&mut b)?);
            let extra = if flags & 1 != 0 { number(&mut b)? } else { 0 };
            let data = if flags & 2 != 0 { number(&mut b)? } else { 0 };
            at = from.checked_add(length)?.checked_add(data)?;
            if kind == 2 && extra > 0 {
                let has = number(&mut b)?;
                (number(&mut b)?, number(&mut b)?); // size, attributes
                part(&mut b, if has & 2 != 0 { 4 } else { 0 } + if has & 4 != 0 { 4 } else { 0 })?; // time, checksum
                (number(&mut b)?, number(&mut b)?); // method, system
                let length = number(&mut b)?;
                let name = text(part(&mut b, length)?);
                let mut b = &head[head.len().checked_sub(extra as usize)?..];
                while !b.is_empty() {
                    let length = number(&mut b)?;
                    let mut record = part(&mut b, length)?;
                    if number(&mut record)? == 5 {
                        let how = number(&mut record)?;
                        number(&mut record)?;
                        let length = number(&mut record)?;
                        out.insert(name.clone(), (text(part(&mut record, length)?), how >= 4));
                    }
                }
            } else if !(1..=3).contains(&kind) {
                return None; // the end, or encrypted
            }
        }
    };
    read();
    out
}

fn rar_entry(e: &unrar::FileHeader, links: &RarLinks) -> Entry {
    let t = e.file_time;
    let modified = if t == 0 { String::new() } else { format!("{:04}-{:02}-{:02} {:02}:{:02}", 1980 + (t >> 25), t >> 21 & 15, t >> 16 & 31, t >> 11 & 31, t >> 5 & 63) };
    let name = e.filename.to_string_lossy().replace('\\', "/");
    let link = links.get(&name).cloned();
    Entry { dir: e.is_directory(), size: if link.is_some() { 0 } else { e.unpacked_size }, packed: 0, modified, encrypted: e.is_encrypted(), same: link.as_ref().is_some_and(|l| l.1), link: link.map(|l| l.0), name }
}

fn is_deb(path: &Path) -> bool {
    let mut first = false;
    let _ = ar(path, &mut |name, _, _, _| {
        first = name == "debian-binary";
        Ok(false)
    });
    first
}

/// The fields of a "Name: value" text, with their continued lines.
fn control_facts(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = out.last_mut() {
                value.push('\n');
                value.push_str(if line.trim() == "." { "" } else { line.trim() });
            }
        } else if let Some((name, value)) = line.split_once(':') {
            out.push((name.to_string(), value.trim().to_string()));
        }
    }
    out
}

/// The text of the first file that `wanted` picks.
fn small_file(path: &Path, kind: Kind, wanted: &dyn Fn(&str) -> bool) -> Option<Vec<u8>> {
    struct Find<'a>(&'a dyn Fn(&str) -> bool, Option<Vec<u8>>);
    impl Visitor for Find<'_> {
        fn entry(&mut self, entry: Entry) -> Step {
            if self.1.is_some() { Step::Stop } else if !entry.dir && self.0(&entry.name) { Step::Read } else { Step::Skip }
        }
        fn data(&mut self, data: &mut dyn Read) -> Result<(), String> {
            self.1 = Some(peek(data, 1 << 20)?);
            Ok(())
        }
    }
    let mut find = Find(wanted, None);
    let _ = visit(path, kind, &mut find);
    find.1
}

/// The entries, and whether the end of the archive was reached.
fn list(path: &Path, kind: Kind) -> Result<(Vec<Entry>, bool), String> {
    match kind {
        Kind::Zip => Ok((tables::zip_entries(path)?, true)),
        // Without unpacking everything.
        Kind::SevenZip => {
            let reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).map_err(|e| format!("{e:?}"))?;
            let archive = reader.archive();
            Ok((archive.files.iter().enumerate().map(|(i, e)| Entry { encrypted: archive.is_file_encrypted(i), ..seven_entry(e) }).collect(), true))
        }
        Kind::Rar => {
            let entries = unrar::Archive::new(path).open_for_listing().map_err(|e| e.to_string())?;
            let links = rar_links(path);
            let entries = entries.map(|e| e.map(|e| rar_entry(&e, &links)).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
            Ok((entries, !crate::books::is_cut_off(path)))
        }
        _ => {
            let mut out = List::default();
            let end = visit(path, kind, &mut out);
            // Show what is left of an archive that is cut off.
            let whole = end.is_ok();
            if out.0.len() < 2 || out.0.iter().any(|e| e.size == UNKNOWN) {
                end?;
            }
            // Of a file that is packed as a whole, the size is known.
            if let (Kind::Packed(_), [only]) = (kind, &mut out.0[..]) {
                only.packed = std::fs::metadata(path).map_or(0, |m| m.len());
            }
            Ok((out.0, whole))
        }
    }
}

pub fn report(path: &Path) -> Result<Report, String> {
    let ext = extension_of(path);
    let shown = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.rsplit_once('.')).map_or(String::new(), |(_, e)| e.to_string());
    let damaged = || format!("This {} file is damaged or incomplete.", if ext.is_empty() { "archive".to_string() } else { ext.to_uppercase() });
    let kind = kind_of(path).ok_or_else(damaged)?;
    let mut out = Report { format: kind.title().to_string(), ..Default::default() };
    let mut facts = Vec::new();
    let mut fact = |name: &str, value: String| {
        if !value.trim().is_empty() {
            facts.push((name.to_string(), value));
        }
    };
    let failed = |e: String| {
        let text = e.to_lowercase();
        if ["password", "encrypt", "aes"].iter().any(|w| text.contains(w)) { crate::books::PROTECTED.to_string() } else if text.contains("unsupported") { format!("This {} file uses a compression that cannot be read here.", ext.to_uppercase()) } else { damaged() }
    };
    let mut known_as = "";
    let mut whole = true;
    match kind {
        Kind::Elf | Kind::Pe | Kind::MachO => {
            let data = std::fs::File::open(path).and_then(|f| { let mut d = Vec::new(); f.take(1 << 30).read_to_end(&mut d).map(|_| d) }).map_err(|e| e.to_string())?;
            let about = std::panic::catch_unwind(|| programs::about(&data)).unwrap_or(None).ok_or_else(damaged)?;
            (out.format, out.facts, out.sheets) = about;
            if data.get(8..11) == Some(b"AI\x02") {
                out.format = "Linux AppImage program".into();
            }
            known_as = "program";
        }
        Kind::Wasm => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            (out.facts, out.sheets) = programs::wasm(&data).ok_or_else(damaged)?;
        }
        Kind::Dmg => {
            (out.facts, out.sheets) = dmg(path).ok_or_else(damaged)?;
            out.note = "Only a Mac can open the files in this disk image.".into();
        }
        _ => {
            (out.entries, whole) = std::panic::catch_unwind(|| list(path, kind)).unwrap_or_else(|_| Err(String::new())).map_err(failed)?;
            out.unpacks = true;
        }
    }
    match kind {
        Kind::Ar if is_deb(path) => {
            out.format = "Debian package".into();
            let text = small_file(path, kind, &|n| n == "control/control").unwrap_or_default();
            out.facts = control_facts(&String::from_utf8_lossy(&text));
            out.entries.retain(|e| e.name != "debian-binary");
        }
        Kind::Rpm => {
            let (head, _) = open_rpm(path).map_err(|_| damaged())?;
            for (tag, name) in [(1000, "Name"), (1001, "Version"), (1002, "Release"), (1022, "Architecture"), (1004, "Summary"), (1005, "Description"), (1014, "License"), (1011, "Vendor"), (1020, "Website"), (1049, "Needs")] {
                let mut values = head.get(&tag).cloned().unwrap_or_default();
                values.retain(|v| !v.starts_with("rpmlib("));
                values.dedup();
                fact(name, values.join(if tag == 1049 { ", " } else { "\n" }));
            }
        }
        Kind::Iso => {
            iso_files(&mut std::fs::File::open(path).map_err(|e| e.to_string())?, &mut out.facts).map_err(|_| damaged())?;
        }
        Kind::Compound => {
            let mut file = cfb::open(path).map_err(|_| damaged())?;
            match msi_tables(&mut file) {
                Some(tables) => {
                    let of = |name: &str| tables.iter().find(|t| t.0 == name);
                    let property = |name: &str| of("Property").and_then(|t| t.2.iter().find(|r| r[0] == name)).map(|r| r[1].clone()).unwrap_or_default();
                    for (name, value) in [("Name", "ProductName"), ("Version", "ProductVersion"), ("Publisher", "Manufacturer"), ("Product code", "ProductCode")] {
                        fact(name, property(value));
                    }
                    for (name, columns, rows) in tables {
                        if !rows.is_empty() {
                            out.sheets.push(sheet(&name, columns, rows));
                        }
                    }
                }
                None => out.format = "compound file (OLE)".into(),
            }
        }
        Kind::Zip => {
            let has = |f: &dyn Fn(&str) -> bool| out.entries.iter().any(|e| f(&e.name));
            let (real, missing, title) = match ext.as_str() {
                "apk" => (has(&|n| n == "AndroidManifest.xml"), "AndroidManifest.xml", "Android app"),
                "aab" => (has(&|n| n.ends_with("manifest/AndroidManifest.xml")), "AndroidManifest.xml", "Android app bundle"),
                "ipa" => (has(&|n| n.starts_with("Payload/") && n.ends_with(".app/Info.plist")), "Info.plist", "iPhone app"),
                _ => (true, "", ""),
            };
            if !real {
                out.note = format!("This is a plain ZIP archive, not an app: it has no {missing}.");
            } else if !title.is_empty() {
                out.format = title.into();
            } else {
                match ext.as_str() {
                    "jar" => out.format = "Java archive".into(),
                    "war" => out.format = "Java web application".into(),
                    "ear" => out.format = "Java enterprise application".into(),
                    _ => {}
                }
            }
        }
        Kind::Packed(codec) if inner_kind(path, codec) == Some(Kind::Tar) => {
            out.format = format!("TAR archive ({})", kind.title().trim_end_matches(" file"));
        }
        _ => {}
    }
    out.facts.extend(facts);
    if let Some((_, name)) = promised(&ext).filter(|(expected, _)| *expected != kind || (ext == "deb" && out.format != "Debian package") || (ext == "msi" && out.sheets.is_empty())) {
        let is = if known_as == "program" { out.format.clone() } else { kind.title().to_string() };
        let article = if is.starts_with(['A', 'E', 'I', 'O', 'X']) && !is.starts_with("ZIP") || is.starts_with("RPM") || is.starts_with("LZMA") { "an" } else { "a" };
        out.note = format!("This file is not what its name says: .{shown} stands for {name}, but this is {article} {is}.");
    }
    if !whole {
        out.note += if out.note.is_empty() { "" } else { " " };
        out.note += "This archive is incomplete, or too large to read here. Only the files found are shown.";
    }
    Ok(out)
}

fn dmg(path: &Path) -> Option<(Vec<(String, String)>, Vec<Sheet>)> {
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::End(-512)).ok()?;
    let mut end = [0; 512];
    file.read_exact(&mut end).ok()?;
    let long = |b: &[u8], at: usize| Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().unwrap()));
    let (at, length) = (long(&end, 216)?, long(&end, 224)?);
    let mut facts = vec![("Size when open".to_string(), bytes_text(long(&end, 492)?.checked_mul(512)?))];
    let mut rows = Vec::new();
    let mut methods = Vec::new();
    if length > 0 && length < 64 << 20 {
        file.seek(SeekFrom::Start(at)).ok()?;
        let list = plist::Value::from_reader(Cursor::new(peek(&mut file, length as usize).ok()?)).ok()?;
        for part in list.as_dictionary()?.get("resource-fork")?.as_dictionary()?.get("blkx")?.as_array()? {
            let part = part.as_dictionary()?;
            let data = part.get("Data")?.as_data()?;
            for block in data.get(204..)?.chunks_exact(40) {
                let method = match u32::from_be_bytes(block[..4].try_into().unwrap()) {
                    0x8000_0004 => "ADC",
                    0x8000_0005 => "zlib",
                    0x8000_0006 => "bzip2",
                    0x8000_0007 => "LZFSE",
                    0x8000_0008 => "LZMA",
                    _ => continue,
                };
                if !methods.contains(&method) {
                    methods.push(method);
                }
            }
            rows.push(vec![part.get("Name").and_then(|n| n.as_string()).unwrap_or_default().to_string(), bytes_text(long(data, 16)?.checked_mul(512)?)]);
        }
    }
    if !methods.is_empty() {
        facts.push(("Compression".into(), methods.join(", ")));
    }
    Some((facts, if rows.is_empty() { Vec::new() } else { vec![sheet("Parts of the disk", vec!["Name".into(), "Size".into()], rows)] }))
}

pub fn bytes_text(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", n as f64 / 1_073_741_824.0),
    }
}

/// Unpack one file to a temporary folder to look at it.
pub fn view(path: &Path, name: &str) -> Result<PathBuf, String> {
    let kind = kind_of(path).ok_or("This archive cannot be read")?;
    let (entries, _) = list(path, kind)?;
    let find = |name: &str| entries.iter().position(|e| e.name == name).ok_or_else(|| format!("{name} is not in the archive"));
    let mut index = find(name)?;
    if let Some(content) = entries[index].link.as_ref().filter(|_| entries[index].same) {
        index = find(content)?;
    }
    if kind == Kind::Zip {
        return tables::zip_view(path, index).map_err(protected);
    }
    let mut one = One { index, next: 0, to: tables::temporary_place(), done: false };
    visit(path, kind, &mut one).map_err(protected)?;
    if !one.done {
        return Err("This entry cannot be opened".into());
    }
    tables::make_readonly(&one.to)?;
    Ok(one.to)
}

/// Unpack everything into a new folder next to the archive.
pub fn extract(path: &Path) -> Result<PathBuf, String> {
    let kind = kind_of(path).ok_or("This archive cannot be read")?;
    if kind == Kind::Zip {
        return tables::zip_extract(path).map_err(protected);
    }
    let to = tables::new_folder(path)?;
    let mut all = All { to: to.clone(), left: tables::MAX_UNPACKED, current: PathBuf::new(), failed: None };
    let result = visit(path, kind, &mut all);
    if let Err(e) = all.failed.map_or(result, Err) {
        let _ = std::fs::remove_dir_all(&to); // made above, so nothing else is in it
        return Err(protected(e));
    }
    Ok(to)
}

/// What the libraries say when a password is missing, in plain words.
fn protected(e: String) -> String {
    let text = e.to_lowercase();
    let missing = !text.starts_with("unsafe name") && ["password", "aes256", "encrypted"].iter().any(|w| text.contains(w));
    if missing { crate::books::PROTECTED.to_string() } else { e }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = tar::Builder::new(Vec::new());
        for (name, data) in files {
            let mut head = tar::Header::new_ustar();
            // Not set_path: that refuses unsafe names.
            head.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
            head.set_size(data.len() as u64);
            head.set_mtime(1_777_636_800);
            head.set_cksum();
            out.append(&head, *data).unwrap();
        }
        out.into_inner().unwrap()
    }
    fn gz(data: &[u8]) -> Vec<u8> {
        let mut out = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        out.write_all(data).unwrap();
        out.finish().unwrap()
    }
    fn names(r: &Report) -> Vec<&str> {
        r.entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn packed_tars_are_listed_viewed_and_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let tar = tar_of(&[("a/one.txt", b"first"), ("two.txt", b"second")]);
        let mut xz = liblzma::write::XzEncoder::new(Vec::new(), 1);
        xz.write_all(&tar).unwrap();
        for (name, data) in [("x.tar", tar.clone()), ("x.tar.gz", gz(&tar)), ("x.txz", xz.finish().unwrap()), ("x.tar.zst", zstd::encode_all(&tar[..], 1).unwrap())] {
            let file = dir.path().join(name);
            std::fs::write(&file, data).unwrap();
            let r = report(&file).unwrap();
            assert_eq!((names(&r), r.entries[1].size, r.entries[0].modified.as_str(), r.note.as_str()), (vec!["a/one.txt", "two.txt"], 6, "2026-05-01 12:00", ""), "{name}");
            assert_eq!(std::fs::read(view(&file, "two.txt").unwrap()).unwrap(), b"second");
            let to = extract(&file).unwrap();
            assert!(to.file_name().unwrap().to_str().unwrap().starts_with('x') && !to.to_str().unwrap().contains(".tar"), "{to:?}");
            assert_eq!(std::fs::read(to.join("a/one.txt")).unwrap(), b"first");
        }
        let cut = dir.path().join("cut.tar");
        std::fs::write(&cut, &tar[..1100]).unwrap();
        assert!(report(&cut).unwrap_err().starts_with("This TAR file is damaged") || report(&cut).unwrap().note.contains("incomplete"));
    }

    #[test]
    fn nothing_is_written_outside_the_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("e.tar");
        std::fs::write(&file, tar_of(&[("ok.txt", b"x"), ("../out.txt", b"x")])).unwrap();
        assert!(extract(&file).unwrap_err().contains("Unsafe name"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        // A link to a folder outside, and a file "in" it.
        let mut tar = tar::Builder::new(Vec::new());
        let mut head = tar::Header::new_gnu();
        head.set_entry_type(tar::EntryType::Symlink);
        head.set_size(0);
        let outside = tempfile::tempdir().unwrap();
        tar.append_link(&mut head, "d", outside.path()).unwrap();
        let mut head = tar::Header::new_gnu();
        head.set_size(1);
        tar.append_data(&mut head, "d/f.txt", &b"x"[..]).unwrap();
        std::fs::write(&file, tar.into_inner().unwrap()).unwrap();
        let to = extract(&file).unwrap();
        assert!(to.join("d/f.txt").is_file() && std::fs::read_dir(outside.path()).unwrap().count() == 0);
        assert_eq!(inside("/a/./b"), Some(PathBuf::from("a/b")));
        assert_eq!(inside("a\\..\\..\\b"), None);
    }

    #[test]
    fn names_that_do_not_fit_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"hi").unwrap();
        let zip = zip.finish().unwrap().into_inner();
        for (name, data, note) in [
            ("a.7z", &zip[..], "This file is not what its name says: .7z stands for a 7-Zip archive, but this is a ZIP archive."),
            ("a.zip", &zip, ""),
            ("a.apk", &zip, "This is a plain ZIP archive, not an app: it has no AndroidManifest.xml."),
            ("a.iso", &tar_of(&[("a", b"x")]), "This file is not what its name says: .iso stands for a disc image, but this is a TAR archive."),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, data).unwrap();
            assert_eq!(report(&file).unwrap().note, note);
        }
        std::fs::write(dir.path().join("b.rar"), b"text only").unwrap();
        assert_eq!(report(&dir.path().join("b.rar")).unwrap_err(), "This RAR file is damaged or incomplete.");
    }

    #[test]
    fn single_files_and_debian_packages() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.txt.gz");
        std::fs::write(&file, gz(b"hello")).unwrap();
        let r = report(&file).unwrap();
        assert_eq!((names(&r), r.entries[0].size, r.format.as_str()), (vec!["notes.txt"], 5, "gzip file"));
        let member = |name: &str, data: &[u8]| {
            let mut out = format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 100644, data.len()).into_bytes();
            out.extend(data);
            if data.len() % 2 == 1 { out.push(b'\n') }
            out
        };
        let control = b"Package: x\nDescription: short\n long\n .\n end\n";
        let deb = [b"!<arch>\n".to_vec(), member("debian-binary", b"2.0\n"), member("control.tar.gz", &gz(&tar_of(&[("./control", control)]))), member("data.tar", &tar_of(&[("./usr/f", b"1")]))].concat();
        let file = dir.path().join("a.deb");
        std::fs::write(&file, deb).unwrap();
        let r = report(&file).unwrap();
        assert_eq!((names(&r), r.format.as_str(), r.note.as_str()), (vec!["control/control", "data/usr/f"], "Debian package", ""));
        assert_eq!(r.facts[1].1, "short\nlong\n\nend");
        assert_eq!(std::fs::read(view(&file, "data/usr/f").unwrap()).unwrap(), b"1");
    }

    #[test]
    fn cpio_and_installer_names() {
        let entry = |name: &str, mode: u32, data: &str| {
            let mut out = format!("070701{:08x}{mode:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{name}\0", 1, 0, 0, 1, 0, data.len(), 0, 0, 0, 0, name.len() + 1, 0);
            while out.len() % 4 != 0 { out.push('\0') }
            out += data;
            while out.len() % 4 != 0 { out.push('\0') }
            out
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.cpio");
        std::fs::write(&file, entry("d", 0o40755, "") + &entry("d/f", 0o100644, "abcde") + &entry("l", 0o120777, "d/f") + &entry("TRAILER!!!", 0, "")).unwrap();
        let r = report(&file).unwrap();
        assert_eq!((names(&r), r.entries[2].link.as_deref()), (vec!["d", "d/f", "l"], Some("d/f")));
        assert_eq!(std::fs::read(view(&file, "d/f").unwrap()).unwrap(), b"abcde");
        assert_eq!(msi_name("\u{4840}\u{3b3f}\u{43f2}\u{4438}\u{45b1}"), (true, "_Columns".into()));
    }

    #[test]
    fn programs_are_described_by_their_headers() {
        let r = report(&std::env::current_exe().unwrap()).unwrap();
        assert!(!r.unpacks && r.format.ends_with("program"), "{}", r.format);
        assert!(r.sheets.iter().any(|s| s.title == "Sections"));
        // (func (export "main") (param i32) (result f64))
        let wasm = b"\0asm\x01\0\0\0\x01\x06\x01\x60\x01\x7f\x01\x7c\x03\x02\x01\x00\x07\x08\x01\x04main\0\0";
        let (facts, sheets) = programs::wasm(wasm).unwrap();
        assert_eq!((facts[1].1.as_str(), &sheets[0].rows[0][..]), ("1", &["main".to_string(), "function".into(), "(i32) → f64".into()][..]));
        assert!(programs::wasm(&wasm[..19]).is_none());
    }

    #[test]
    fn files_with_two_names_keep_their_content() {
        let dir = tempfile::tempdir().unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        let mut head = tar::Header::new_gnu();
        head.set_size(2);
        tar.append_data(&mut head, "./a.txt", &b"hi"[..]).unwrap();
        for (kind, name, to) in [(tar::EntryType::Link, "sub/b.txt", "./a.txt"), (tar::EntryType::Symlink, "c", "a.txt")] {
            let mut head = tar::Header::new_gnu();
            head.set_entry_type(kind);
            head.set_size(0);
            tar.append_link(&mut head, name, to).unwrap();
        }
        let cpio = |name: &str, links: u32, data: &str| {
            let mut out = format!("070701{:08x}{:08x}{:08x}{:08x}{links:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{name}\0", 5, 0o100644, 0, 0, 1, data.len(), 0, 0, 0, 0, name.len() + 1, 0);
            while out.len() % 4 != 0 { out.push('\0') }
            out += data;
            while out.len() % 4 != 0 { out.push('\0') }
            out
        };
        let cpio = cpio("sub/b.txt", 2, "") + &cpio("a.txt", 2, "hi") + &cpio("TRAILER!!!", 1, "");
        for (name, bytes) in [("x.tar", tar.into_inner().unwrap()), ("x.cpio", cpio.into_bytes())] {
            let file = dir.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            let r = report(&file).unwrap();
            let b = r.entries.iter().find(|e| e.name == "sub/b.txt").unwrap();
            assert_eq!((b.same, b.link.as_deref()), (true, Some("a.txt")), "{name}");
            assert_eq!(std::fs::read(view(&file, "sub/b.txt").unwrap()).unwrap(), b"hi");
            let to = extract(&file).unwrap();
            assert_eq!((std::fs::read(to.join("a.txt")).unwrap(), std::fs::read(to.join("sub/b.txt")).unwrap()), (b"hi".to_vec(), b"hi".to_vec()));
            assert!(!to.join("c").exists());
        }
        // The start of a RAR 5 archive, and the header of a hard link (without checksum).
        let mut bytes = b"Rar!\x1a\x07\x01\0\xf3\xe1\x82\xeb\x0b\x01\x05\x07\0\x06\x01\x01\x80\x80\x80\0\0\0\0\0".to_vec();
        let mut body = b"\x02\x01\x0a\0\x02\x20\x80\0\0\x05b.txt".to_vec();
        body.extend(b"\x09\x05\x04\0\x05a.txt");
        bytes.push(body.len() as u8);
        bytes.extend(body);
        let file = dir.path().join("x.rar");
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(rar_links(&file).get("b.txt"), Some(&("a.txt".to_string(), true)));
    }

    #[test]
    fn missing_passwords_are_told_in_plain_words() {
        assert_eq!(protected("UnsupportedCompressionMethod(\"AES256_SHA256\")".into()), crate::books::PROTECTED);
        assert_eq!(protected("Unsafe name in the archive: ../password.txt".into()), "Unsafe name in the archive: ../password.txt");
    }
}
