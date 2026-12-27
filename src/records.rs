//! Tables from files that hold a record on each line: separated values, JSON
//! Lines, columns of a fixed width, and Weka's ARFF.

use crate::tables::{Collect, Column, Page, Table, MAX_COLUMNS};
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::collections::HashMap;

/// Their extensions. Also with ".gz" behind them.
pub const EXTENSIONS: &[&str] = &["csv", "tsv", "psv", "jsonl", "ndjson", "json-seq", "fwf", "arff"];

pub fn read(bytes: Vec<u8>, ext: &str, page: &Page) -> Result<Table, String> {
    let text = crate::file_types::decode_text(bytes).0;
    let text = text.trim_start_matches('\u{feff}');
    match ext {
        "jsonl" | "ndjson" | "json-seq" => json_lines(text, ext == "json-seq", page),
        "fwf" => fixed_width(text, page),
        "arff" => arff(text, page),
        _ => separated(text, ext, page),
    }
}

fn table(columns: Vec<Column>, out: Collect) -> Table {
    Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total: out.seen }
}

fn plain(name: &str) -> Column {
    Column { name: name.to_string(), kind: String::new() }
}

/// The separator used most in the first line, outside quotes.
fn separator(text: &str) -> u8 {
    let mut quoted = false;
    let mut counts = [(b',', 0), (b';', 0), (b'\t', 0), (b'|', 0)];
    for b in text.bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => counts.iter_mut().filter(|(s, _)| *s == b).for_each(|(_, n)| *n += 1),
            _ => {}
        }
    }
    // The first of those with the same count.
    counts.iter().rev().max_by_key(|(_, n)| *n).map_or(b',', |(s, _)| *s)
}

fn separated(text: &str, ext: &str, page: &Page) -> Result<Table, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(match ext {
            "tsv" => b'\t',
            "psv" => b'|',
            "txt" | "text" => crate::text_format::separator(text).unwrap_or_else(|| separator(text)),
            _ => separator(text),
        })
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut names: Vec<String> = reader.headers().map_err(|e| e.to_string())?.iter().map(String::from).collect();
    let mut out = Collect::new(page);
    let mut width = names.len();
    for (i, record) in reader.records().enumerate() {
        let record = record.map_err(|e| e.to_string())?;
        width = width.max(record.len());
        out.add(i as u64 + 1, || record.iter().take(MAX_COLUMNS).map(|c| Some(c.to_string())).collect());
    }
    names.resize(width, String::new()); // rows longer than the header
    names.truncate(MAX_COLUMNS);
    Ok(table(names.iter().map(|n| plain(n)).collect(), out))
}

/// The fields of a JSON object in their order, as they are written: numbers
/// keep all their digits.
struct Fields(Vec<(String, Box<RawValue>)>);

impl<'de> serde::Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(Fields(out))
            }
        }
        d.deserialize_map(V)
    }
}

fn json_text(raw: &RawValue) -> String {
    let raw = raw.get();
    if raw.starts_with('"') { serde_json::from_str(raw).unwrap_or_else(|_| raw.to_string()) } else { raw.to_string() }
}

/// Every record is read on its own. Lines that are not JSON are shown as they
/// are, in a column of their own.
fn json_lines(text: &str, sequence: bool, page: &Page) -> Result<Table, String> {
    const VALUE: &str = "(value)";
    const BAD: &str = "(not valid JSON)";
    let mut columns: Vec<String> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut records = Vec::new();
    let mut good = false;
    for (i, line) in text.split(if sequence { '\u{1e}' } else { '\n' }).enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<(String, String)> = if let Ok(Fields(fields)) = serde_json::from_str(line) {
            good = true;
            fields.into_iter().map(|(k, v)| (k, json_text(&v))).collect()
        } else if let Ok(value) = serde_json::from_str::<Box<RawValue>>(line) {
            good = true;
            vec![(VALUE.to_string(), json_text(&value))]
        } else {
            vec![(BAD.to_string(), line.to_string())]
        };
        let mut row: Vec<(usize, String)> = Vec::with_capacity(fields.len());
        for (key, value) in fields {
            let at = *places.entry(key).or_insert_with_key(|key| {
                columns.push(key.clone());
                columns.len() - 1
            });
            row.push((at, value));
        }
        records.push((if sequence { records.len() as u64 + 1 } else { i as u64 + 1 }, row));
    }
    if !good && !records.is_empty() {
        return Err("This file is damaged: none of its lines is valid JSON.".into());
    }
    columns.truncate(MAX_COLUMNS);
    let mut out = Collect::new(page);
    for (number, record) in records {
        out.add(number, || {
            let mut row = vec![None; columns.len()];
            for (at, value) in record {
                if let Some(cell) = row.get_mut(at) {
                    *cell = Some(value);
                }
            }
            row
        });
    }
    Ok(table(columns.iter().map(|n| plain(n)).collect(), out))
}

/// Columns are where the names in the first line are. Values may begin before
/// their name (numbers), so each border is put where it cuts the fewest words.
fn fixed_width(text: &str, page: &Page) -> Result<Table, String> {
    let lines: Vec<Vec<char>> = text.lines().map(|l| l.chars().collect()).collect();
    let Some(head) = lines.first() else { return Ok(table(Vec::new(), Collect::new(page))) };
    let mut words: Vec<(usize, usize)> = Vec::new();
    for (i, c) in head.iter().enumerate() {
        if c.is_whitespace() {
            continue;
        }
        match words.last_mut() {
            Some((_, end)) if *end == i => *end = i + 1,
            _ => words.push((i, i + 1)),
        }
    }
    let sample = &lines[1..lines.len().min(1000)];
    let mut borders = vec![0];
    for pair in words.windows(2) {
        let cuts = |at: usize| sample.iter().filter(|l| at > 0 && at < l.len() && !l[at - 1].is_whitespace() && !l[at].is_whitespace()).count();
        // Of equally good ones, the last.
        borders.push((pair[0].1..=pair[1].0).rev().min_by_key(|at| cuts(*at)).unwrap_or(pair[1].0));
    }
    borders.truncate(MAX_COLUMNS);
    let cells = |line: &[char]| -> Vec<String> {
        borders
            .iter()
            .enumerate()
            .map(|(i, from)| {
                let to = borders.get(i + 1).copied().unwrap_or(line.len()).min(line.len());
                line.get(*from..to.max(*from)).unwrap_or_default().iter().collect::<String>().trim().to_string()
            })
            .collect()
    };
    let mut out = Collect::new(page);
    for (i, line) in lines.iter().enumerate().skip(1).filter(|(_, l)| !l.is_empty()) {
        out.add(i as u64, || cells(line).into_iter().map(Some).collect());
    }
    Ok(table(cells(head).iter().map(|n| plain(n)).collect(), out))
}

/// Splits at commas and spaces outside quotes; quoted text may have `\'`.
fn arff_words(line: &str, commas: bool) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let (mut word, mut quote, mut quoted) = (String::new(), None, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(_), '\\') => word.extend(chars.next()),
            (Some(q), c) if q == c => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => (quote, quoted) = (Some(c), true),
            (None, c) if if commas { c == ',' || c == '\t' } else { c.is_whitespace() } => {
                if commas || quoted || !word.is_empty() {
                    out.push((std::mem::take(&mut word), quoted));
                    quoted = false;
                }
            }
            (None, c) if commas && c.is_whitespace() && word.is_empty() => {}
            (None, c) => word.push(c),
        }
    }
    if commas || quoted || !word.is_empty() {
        out.push((word, quoted));
    }
    out.into_iter().map(|(w, q)| if q { (w, q) } else { (w.trim().to_string(), q) }).collect()
}

fn arff(text: &str, page: &Page) -> Result<Table, String> {
    let mut columns = Vec::new();
    let mut lines = text.lines().enumerate();
    let mut has_data = false;
    for (_, line) in lines.by_ref() {
        let line = line.trim();
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("@attribute") {
            let rest = line["@attribute".len()..].trim();
            let name = arff_words(rest, false).first().map(|w| w.0.clone()).unwrap_or_default();
            let quotes = if rest.starts_with(['\'', '"']) { 2 } else { 0 };
            let kind = rest.get(name.len() + quotes..).unwrap_or_default().trim();
            columns.push(Column { name, kind: kind.to_string() });
        } else if lower.starts_with("@data") {
            has_data = true;
            break;
        }
    }
    if !has_data || columns.is_empty() {
        return Err("This ARFF file is damaged or incomplete: it has no columns or no data.".into());
    }
    let mut out = Collect::new(page);
    let mut number = 0;
    for (_, line) in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        number += 1;
        out.add(number, || {
            let value = |(text, quoted): (String, bool)| if text == "?" && !quoted { None } else { Some(text) };
            // Sparse rows only name what is not zero: "{1 X, 3 Y}".
            if let Some(sparse) = line.strip_prefix('{').and_then(|l| l.strip_suffix('}')) {
                let mut row: Vec<_> = columns.iter().take(MAX_COLUMNS).map(|c| Some(c.kind.strip_prefix('{').and_then(|k| k.split([',', '}']).next()).map_or("0", str::trim).to_string())).collect();
                for part in sparse.split(',') {
                    let mut words = arff_words(part, false).into_iter();
                    if let (Some(at), Some(v)) = (words.next().and_then(|w| w.0.parse::<usize>().ok()), words.next()) {
                        if let Some(cell) = row.get_mut(at) {
                            *cell = value(v);
                        }
                    }
                }
                return row;
            }
            arff_words(line, true).into_iter().take(MAX_COLUMNS).map(value).collect()
        });
    }
    columns.truncate(MAX_COLUMNS);
    Ok(table(columns, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(text: &str, ext: &str) -> (Vec<String>, Vec<Vec<String>>) {
        let t = read(text.as_bytes().to_vec(), ext, &Page { sheet: 0, offset: 0, limit: 99, filter: String::new() }).unwrap();
        (t.columns.iter().map(|c| c.name.clone()).collect(), t.rows.iter().map(|(_, r)| r.iter().map(|c| c.clone().unwrap_or("NULL".into())).collect()).collect())
    }

    #[test]
    fn json_lines_keep_digits_and_show_bad_lines() {
        let (names, rows) = show("{\"id\":9007199254740993,\"n\":42.00}\n\n{\"n\":null,\"t\":[\"a\"],\"id\":\"x\\ny\"}\n{\"id\":\n", "jsonl");
        assert_eq!(names, ["id", "n", "t", "(not valid JSON)"]);
        assert_eq!(rows, [["9007199254740993", "42.00", "NULL", "NULL"], ["x\ny", "null", "[\"a\"]", "NULL"], ["NULL", "NULL", "NULL", "{\"id\":"]]);
        assert_eq!(show("\u{1e}{\"a\":1}\n\u{1e}[2]\n", "json-seq"), (vec!["a".into(), "(value)".into()], vec![vec!["1".into(), "NULL".into()], vec!["NULL".into(), "[2]".into()]]));
        assert!(read(b"no json".to_vec(), "jsonl", &Page { sheet: 0, offset: 0, limit: 9, filter: String::new() }).is_err());
    }

    #[test]
    fn fixed_width_finds_borders_beside_the_names() {
        let (names, rows) = show("ID   NAME            AMOUNT CUR\n00001Ada Example     125.75 USD\n00003Eve Test       -980.10 GBP\n", "fwf");
        assert_eq!((names, rows), (vec!["ID".into(), "NAME".into(), "AMOUNT".into(), "CUR".into()], vec![vec!["00001".into(), "Ada Example".into(), "125.75".into(), "USD".into()], vec!["00003".into(), "Eve Test".into(), "-980.10".into(), "GBP".into()]]));
    }

    #[test]
    fn arff_reads_quotes_missing_and_sparse_values() {
        let (names, rows) = show("% note\n@RELATION r\n@attribute 'my name' string\n@attribute n numeric\n@attribute c {a,b}\n@DATA\n'O\\'Hara, X', ?, b\n'?',1.5,a\n{1 7}\n", "arff");
        assert_eq!(names, ["my name", "n", "c"]);
        assert_eq!(rows, [["O'Hara, X", "NULL", "b"], ["?", "1.5", "a"], ["0", "7", "a"]]);
    }
}
