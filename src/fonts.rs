//! What a font file (TTF, OTF, WOFF, WOFF2) contains: its name and characters.

use serde::Serialize;
use std::io::Read;

/// Larger than any real table; damaged files may ask for more memory.
const MAX_TABLE: u64 = 64 << 20;

#[derive(Serialize, Debug, PartialEq)]
pub struct FontInfo {
    pub name: String,
    /// The characters as ranges, first and last included.
    pub chars: Vec<(u32, u32)>,
}

pub fn info(data: &[u8]) -> Option<FontInfo> {
    let (cmap, name) = tables(data)?;
    let mut all = Vec::new();
    for table in ttf_parser::cmap::Table::parse(&cmap)?.subtables.into_iter().filter(|t| t.is_unicode()) {
        table.codepoints(|c| if table.glyph_index(c).is_some_and(|g| g.0 != 0) { all.push(c) });
    }
    all.sort_unstable();
    all.dedup();
    let mut chars: Vec<(u32, u32)> = Vec::new();
    for c in all {
        match chars.last_mut() {
            Some((_, last)) if *last + 1 == c => *last = c,
            _ => chars.push((c, c)),
        }
    }
    let names = name.as_deref().and_then(ttf_parser::name::Table::parse);
    let named = |id| names?.names.into_iter().filter(|n| n.name_id == id).find_map(|n| n.to_string());
    use ttf_parser::name_id::{FAMILY, FULL_NAME};
    Some(FontInfo { name: named(FULL_NAME).or_else(|| named(FAMILY)).unwrap_or_default(), chars })
}

fn number(data: &[u8], at: usize, bytes: usize) -> Option<usize> {
    Some(data.get(at..at.checked_add(bytes)?)?.iter().fold(0, |n, b| n << 8 | *b as usize))
}
fn slice(data: &[u8], at: usize, len: usize) -> Option<&[u8]> { data.get(at..at.checked_add(len)?) }

/// The tables `cmap` and, if there is one, `name`.
fn tables(data: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let find = |tag: &[u8; 4]| -> Option<Vec<u8>> {
        match data.get(..4)? {
            b"wOF2" => woff2_table(data, tag),
            b"wOFF" => {
                let entry = (0..number(data, 12, 2)?).map(|i| 44 + i * 20).find(|at| slice(data, *at, 4) == Some(tag))?;
                let (size, full) = (number(data, entry + 8, 4)?, number(data, entry + 12, 4)?);
                let table = slice(data, number(data, entry + 4, 4)?, size)?;
                if size >= full { return Some(table.to_vec()); }
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(table).take(MAX_TABLE).read_to_end(&mut out).ok()?;
                Some(out)
            }
            _ => {
                let entry = (0..number(data, 4, 2)?).map(|i| 12 + i * 16).find(|at| slice(data, *at, 4) == Some(tag))?;
                Some(slice(data, number(data, entry + 8, 4)?, number(data, entry + 12, 4)?)?.to_vec())
            }
        }
    };
    Some((find(b"cmap")?, find(b"name")))
}

/// All tables are compressed as one, in the order of the directory.
fn woff2_table(data: &[u8], tag: &[u8; 4]) -> Option<Vec<u8>> {
    let mut at = 48;
    let length = |at: &mut usize| -> Option<usize> { // UIntBase128
        let mut n = 0usize;
        for _ in 0..5 {
            let b = *data.get(*at)?;
            *at += 1;
            n = n << 7 | (b & 0x7F) as usize;
            if b & 0x80 == 0 { return Some(n); }
        }
        None
    };
    let (mut start, mut found) = (0usize, None);
    for _ in 0..number(data, 12, 2)? {
        let flags = *data.get(at)?;
        at += 1;
        // Common tags are numbers; only these are needed here.
        let (is_it, is_outline) = match flags & 0x3F {
            0x3F => {
                at += 4;
                (slice(data, at - 4, 4)? == tag, false)
            }
            n => ((n == 0 && tag == b"cmap") || (n == 5 && tag == b"name"), n == 10 || n == 11),
        };
        let mut len = length(&mut at)?;
        let version = flags >> 6;
        if if is_outline { version != 3 } else { version != 0 } { len = length(&mut at)?; }
        if is_it { found = Some((start, len)); }
        start = start.checked_add(len)?;
    }
    let (from, len) = found?;
    let packed = slice(data, at, number(data, 20, 4)?)?;
    let mut out = Vec::new();
    let end = (from as u64).checked_add(len as u64).filter(|end| *end <= MAX_TABLE)?;
    brotli_decompressor::Decompressor::new(packed, 4096).take(end).read_to_end(&mut out).ok()?;
    Some(slice(&out, from, len)?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_vendored_fonts() {
        // KaTeX ships the same font in one or more formats.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/vendor");
        let mut seen = 0;
        for file in walkdir::WalkDir::new(dir).into_iter().flatten() {
            let ext = crate::file_types::extension_of(file.path());
            if !matches!(ext.as_str(), "ttf" | "otf" | "woff" | "woff2") { continue; }
            let data = std::fs::read(file.path()).unwrap();
            let info = info(&data).unwrap_or_else(|| panic!("{}", file.path().display()));
            assert!(!info.chars.is_empty(), "{}", file.path().display());
            if file.file_name().to_string_lossy().starts_with("KaTeX_Main-Regular") {
                assert!(info.chars.iter().any(|(a, b)| (*a..=*b).contains(&('A' as u32))) && info.name.contains("KaTeX"), "{info:?}");
                for n in (0..data.len()).step_by(97) { let _ = super::info(&data[..n]); } // never panics
            }
            seen += 1;
        }
        assert!(seen > 0);
        assert_eq!(info(b"nothing"), None);
    }

    /// A font with only a table of characters: A to C.
    #[test]
    fn plain_and_woff_fonts() {
        let mut cmap: Vec<u8> = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0, 0, 0, 0, 28, 0, 0, 0, 0, 0, 0, 0, 1];
        for n in [65u32, 67, 1] { cmap.extend(n.to_be_bytes()); }
        let entry = |parts: &[u32]| -> Vec<u8> { b"cmap".iter().copied().chain(parts.iter().flat_map(|n| n.to_be_bytes())).collect() };
        let size = cmap.len() as u32;
        let ttf = [&[0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0][..], &entry(&[0, 28, size]), &cmap].concat();
        let mut packed = Vec::new();
        flate2::read::ZlibEncoder::new(&cmap[..], flate2::Compression::best()).read_to_end(&mut packed).unwrap();
        let mut woff = b"wOFF\0\x01\0\0\0\0\0\0\0\x01".to_vec();
        woff.resize(44, 0);
        woff.extend(entry(&[64, packed.len() as u32, size, 0]));
        woff.extend(&packed);
        for font in [ttf, woff] { assert_eq!(info(&font), Some(FontInfo { name: String::new(), chars: vec![(65, 67)] })); }
    }
}
