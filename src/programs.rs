//! What the headers of programs, libraries and WebAssembly modules say about
//! them. Nothing is run.

use crate::archives::{bytes_text, sheet, Sheet};
use object::read::{Object, ObjectKind, ObjectSection, ObjectSymbol};

type About = (String, Vec<(String, String)>, Vec<Sheet>);

fn machine(a: object::Architecture) -> String {
    use object::Architecture::*;
    match a {
        X86_64 => "Intel/AMD 64-bit (x86-64)".into(),
        I386 => "Intel/AMD 32-bit (x86)".into(),
        Aarch64 => "ARM 64-bit".into(),
        Arm => "ARM 32-bit".into(),
        Unknown => String::new(),
        Riscv64 => "RISC-V 64-bit".into(),
        other => format!("{other:?}"),
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn columns(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

pub fn about(data: &[u8]) -> Option<About> {
    use object::read::macho::{FatArch, MachOFatFile32, MachOFatFile64};
    // A macOS program may hold one for each kind of processor.
    let mut parts: Vec<(String, &[u8])> = Vec::new();
    if let Ok(fat) = MachOFatFile32::parse(data) {
        for a in fat.arches() {
            parts.push((machine(a.architecture()), a.data(data).ok()?));
        }
    } else if let Ok(fat) = MachOFatFile64::parse(data) {
        for a in fat.arches() {
            parts.push((machine(a.architecture()), a.data(data).ok()?));
        }
    }
    let whole = parts.first().map_or(data, |p| p.1);
    let file = object::File::parse(whole).ok()?;
    let system = match file.format() {
        object::BinaryFormat::Elf => "Linux",
        object::BinaryFormat::Pe => "Windows",
        object::BinaryFormat::MachO => "macOS",
        _ => return None,
    };
    let mut facts: Vec<(String, String)> = Vec::new();
    let mut fact = |name: &str, value: String| {
        if !value.is_empty() {
            facts.push((name.to_string(), value));
        }
    };
    let elf = (file.format() == object::BinaryFormat::Elf).then(|| elf_facts(&file, whole)).unwrap_or_default();
    // Programs that can be loaded anywhere are libraries to ELF; those have a loader, or a mark.
    let kind = match file.kind() {
        ObjectKind::Dynamic if elf.loader.is_empty() && !elf.program => "library",
        ObjectKind::Relocatable => "object file",
        ObjectKind::Core => "memory dump",
        _ => "program",
    };
    fact("Processor", if parts.is_empty() { machine(file.architecture()) } else { parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>().join(", ") });
    fact("Byte order", if file.is_little_endian() { "little endian".into() } else { "big endian".into() });
    if let Some((subsystem, made, version, dotnet)) = pe_facts(whole) {
        if kind == "program" {
            fact("Runs as", subsystem);
        }
        if dotnet {
            fact("Made for", ".NET".into());
        }
        fact("Built", made);
        fact("Needs Windows", version);
    }
    fact("Name for the linker", elf.soname);
    fact("Loader", elf.loader);
    if file.entry() != 0 {
        fact("Starts at", format!("0x{:x}", file.entry()));
    }
    if let Ok(Some(id)) = file.build_id() {
        fact("Build ID", id.iter().map(|b| format!("{b:02x}")).collect());
    }
    if let Ok(Some(id)) = file.mach_uuid() {
        fact("UUID", id.iter().map(|b| format!("{b:02x}")).collect());
    }
    fact("Debug information", if file.has_debug_symbols() { "yes".into() } else { "no".into() });

    let imports = file.imports().unwrap_or_default();
    let mut libraries = elf.needed;
    match &file {
        object::File::MachO64(f) => libraries.extend(mac_libraries(f)),
        object::File::MachO32(f) => libraries.extend(mac_libraries(f)),
        _ => {}
    }
    for i in &imports {
        let name = text(i.library());
        if !name.is_empty() && !libraries.contains(&name) {
            libraries.push(name);
        }
    }
    let mut sheets = Vec::new();
    let mut add = |title: &str, names: &[&str], rows: Vec<Vec<String>>| {
        if !rows.is_empty() {
            sheets.push(sheet(title, columns(names), rows));
        }
    };
    add("Libraries it needs", &["Library"], libraries.into_iter().map(|l| vec![l]).collect());
    add(
        "Sections",
        &["Name", "Address", "Size", "Kind"],
        file.sections().map(|s| vec![s.name().unwrap_or("?").to_string(), format!("0x{:x}", s.address()), bytes_text(s.size()), format!("{:?}", s.kind())]).collect(),
    );
    add("Functions it uses", &["Name", "Library"], imports.iter().map(|i| vec![text(i.name()), text(i.library())]).collect());
    let mut exports: Vec<Vec<String>> = file.exports().unwrap_or_default().iter().map(|e| vec![text(e.name()), format!("0x{:x}", e.address())]).collect();
    if exports.is_empty() {
        exports = file.dynamic_symbols().filter(|s| s.is_definition() && s.is_global()).map(|s| vec![s.name().unwrap_or("?").to_string(), format!("0x{:x}", s.address())]).collect();
    }
    add("Functions it offers", &["Name", "Address"], exports);
    Some((format!("{system} {kind}"), facts, sheets))
}

fn mac_libraries<'a, M: object::read::macho::MachHeader>(file: &object::read::macho::MachOFile<'a, M>) -> Vec<String> {
    let endian = file.endian();
    let Ok(commands) = file.macho_load_commands() else { return Vec::new() };
    commands
        .map_while(Result::ok)
        .filter_map(|c| c.dylib().ok().flatten().and_then(|d| c.string(endian, d.dylib.name).ok()).map(text))
        .collect()
}

#[derive(Default)]
struct Elf {
    loader: String,
    /// Marked as a program that needs no loader.
    program: bool,
    soname: String,
    needed: Vec<String>,
}

fn elf_facts(file: &object::File, data: &[u8]) -> Elf {
    let mut out = Elf::default();
    let section = |name: &str| file.section_by_name(name).and_then(|s| s.data().ok());
    if let Some(d) = section(".interp") {
        out.loader = text(d).trim_end_matches('\0').to_string();
    }
    let (Some(dynamic), Some(strings)) = (section(".dynamic"), section(".dynstr")) else { return out };
    let wide = data.get(4) == Some(&2);
    let little = file.is_little_endian();
    let size = if wide { 8 } else { 4 };
    let number = |b: &[u8]| {
        let join = |n: u64, b: &u8| (n << 8) | *b as u64;
        if little { b.iter().rev().fold(0, join) } else { b.iter().fold(0, join) }
    };
    for e in dynamic.chunks_exact(size * 2) {
        let name = || strings.get(number(&e[size..]) as usize..).and_then(|s| s.split(|b| *b == 0).next()).map(text).unwrap_or_default();
        match number(&e[..size]) {
            0 => break,
            1 => out.needed.push(name()),
            14 => out.soname = name(),
            0x6fff_fffb => out.program = number(&e[size..]) & 0x0800_0000 != 0,
            _ => {}
        }
    }
    out
}

/// What kind of window a Windows program has, when it was made, and for which version.
fn pe_facts(data: &[u8]) -> Option<(String, String, String, bool)> {
    if !data.starts_with(b"MZ") {
        return None;
    }
    let short = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let pe = long(0x3c)? as usize;
    let head = pe.checked_add(24)?;
    let subsystem = match short(head + 68)? {
        1 => "driver",
        2 => "windowed program",
        3 => "command line program",
        10..=13 => "EFI program (runs before the system starts)",
        _ => "",
    };
    // Reproducible builds put a checksum here: only believe likely dates.
    let made = long(pe + 8)? as i64;
    let made = if (631_152_000..1_900_000_000).contains(&made) { chrono::DateTime::from_timestamp(made, 0)?.format("%Y-%m-%d %H:%M").to_string() } else { String::new() };
    let version = match (short(head + 48)?, short(head + 50)?) {
        (0, _) => String::new(),
        (major, minor) => format!("{major}.{minor} or later"),
    };
    // The 15th of the folders in the header is that of .NET.
    let folders = head + if short(head)? == 0x20b { 112 } else { 96 };
    let dotnet = long(folders - 4)? > 14 && long(folders + 14 * 8)? > 0;
    Some((subsystem.to_string(), made, version, dotnet))
}

/// Reads the numbers and names in a WebAssembly module.
struct Wasm<'a>(&'a [u8]);
impl<'a> Wasm<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }
    fn number(&mut self) -> Option<u64> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= ((b & 127) as u64) << shift;
            if b < 128 {
                return Some(n);
            }
        }
        None
    }
    fn take(&mut self, n: u64) -> Option<&'a [u8]> {
        let n = usize::try_from(n).ok().filter(|n| *n <= self.0.len())?;
        let (first, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(first)
    }
    fn name(&mut self) -> Option<String> {
        let n = self.number()?;
        self.take(n).map(text)
    }
    fn value_type(&mut self) -> Option<String> {
        Some(match self.byte()? {
            0x7f => "i32".into(),
            0x7e => "i64".into(),
            0x7d => "f32".into(),
            0x7c => "f64".into(),
            0x7b => "v128".into(),
            0x70 => "funcref".into(),
            0x6f => "externref".into(),
            0x63 | 0x64 => {
                self.number()?;
                "ref".into()
            }
            other => format!("0x{other:02x}"),
        })
    }
    fn limits(&mut self) -> Option<String> {
        let flags = self.byte()?;
        let least = self.number()?;
        Some(if flags & 1 != 0 { format!("{least} to {}", self.number()?) } else { format!("{least} or more") })
    }
    /// What an import or export is.
    fn described(&mut self, kind: u8, types: &[String]) -> Option<String> {
        Some(match kind {
            0 => types.get(self.number()? as usize).cloned().unwrap_or_default(),
            1 => {
                self.value_type()?;
                self.limits()?
            }
            2 => format!("{} pages of 64 KB", self.limits()?),
            3 => {
                let kind = self.value_type()?;
                if self.byte()? == 1 { format!("{kind}, can change") } else { kind }
            }
            4 => {
                self.byte()?;
                types.get(self.number()? as usize).cloned().unwrap_or_default()
            }
            _ => return None,
        })
    }
}

const WASM_KINDS: [&str; 5] = ["function", "table", "memory", "global", "tag"];

pub fn wasm(data: &[u8]) -> Option<(Vec<(String, String)>, Vec<Sheet>)> {
    let mut file = Wasm(data.strip_prefix(b"\0asm")?);
    let version = file.take(4)?;
    let mut facts = vec![("Version".to_string(), u16::from_le_bytes([version[0], version[1]]).to_string())];
    let (mut parts, mut imports, mut exports) = (Vec::new(), Vec::new(), Vec::new());
    if version[2] != 0 {
        facts.push(("Kind".into(), "component".into())); // sections mean something else there
    }
    let (mut types, mut functions): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut made_with = Vec::new();
    while !file.0.is_empty() {
        let id = file.byte()?;
        let size = file.number()?;
        let mut s = Wasm(file.take(size)?);
        const NAMES: [&str; 14] = ["custom", "types", "imports", "functions", "tables", "memory", "globals", "exports", "start", "elements", "code", "data", "data count", "tags"];
        let mut title = NAMES.get(id as usize).map_or(format!("section {id}"), |n| n.to_string());
        let mut count = String::new();
        if version[2] == 0 {
            let mut inner = Wasm(s.0);
            if id == 0 {
                let name = s.name()?;
                if name == "producers" {
                    made_with = producers(&mut s).unwrap_or_default();
                }
                title = format!("custom: {name}");
            } else if id != 8 {
                count = inner.number()?.to_string();
            }
            // A section with something newer than this knows is left at that.
            let _ = match id {
                1 => wasm_types(&mut s, &mut types),
                2 => (|| {
                    for _ in 0..s.number()? {
                        let (module, name, kind) = (s.name()?, s.name()?, s.byte()?);
                        let what = s.described(kind, &types)?;
                        if kind == 0 {
                            functions.push(what.clone());
                        }
                        imports.push(vec![name, module, WASM_KINDS[kind as usize].to_string(), what]);
                    }
                    Some(())
                })(),
                3 => (|| {
                    for _ in 0..s.number()? {
                        functions.push(types.get(s.number()? as usize).cloned().unwrap_or_default());
                    }
                    Some(())
                })(),
                5 => (|| {
                    for _ in 0..s.number()? {
                        facts.push(("Memory".into(), format!("{} pages of 64 KB", s.limits()?)));
                    }
                    Some(())
                })(),
                7 => (|| {
                    for _ in 0..s.number()? {
                        let (name, kind, index) = (s.name()?, s.byte()?, s.number()?);
                        let what = if kind == 0 { functions.get(index as usize).cloned().unwrap_or_default() } else { String::new() };
                        exports.push(vec![name, WASM_KINDS.get(kind as usize)?.to_string(), what]);
                    }
                    Some(())
                })(),
                _ => Some(()),
            };
        }
        parts.push(vec![title, count, bytes_text(size)]);
    }
    if version[2] == 0 {
        facts.push(("Functions".into(), functions.len().to_string()));
    }
    facts.extend(made_with);
    let mut sheets = Vec::new();
    for (title, names, rows) in [
        ("What it offers", &["Name", "Kind", "Type"][..], exports),
        ("What it needs", &["Name", "Module", "Kind", "Type"], imports),
        ("Sections", &["Section", "Entries", "Size"], parts),
    ] {
        if !rows.is_empty() {
            sheets.push(sheet(title, columns(names), rows));
        }
    }
    Some((facts, sheets))
}

fn wasm_types(s: &mut Wasm, types: &mut Vec<String>) -> Option<()> {
    for _ in 0..s.number()? {
        if s.byte()? != 0x60 {
            return None;
        }
        let mut list = || -> Option<String> {
            let n = s.number()?;
            (0..n).map(|_| s.value_type()).collect::<Option<Vec<_>>>().map(|v| v.join(", "))
        };
        let (takes, gives) = (list()?, list()?);
        types.push(format!("({takes}) → {}", if gives.is_empty() { "nothing" } else { &gives }));
    }
    Some(())
}

fn producers(s: &mut Wasm) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    for _ in 0..s.number()? {
        let field = match s.name()?.as_str() {
            "language" => "Language".to_string(),
            "processed-by" => "Made with".to_string(),
            other => other.to_string(),
        };
        let mut values = Vec::new();
        for _ in 0..s.number()? {
            values.push(format!("{} {}", s.name()?, s.name()?).trim().to_string());
        }
        out.push((field, values.join(", ")));
    }
    Some(out)
}
