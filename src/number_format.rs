//! Numbers of a spreadsheet as it shows them: "0.07%" and not 0.00067.

use calamine::StyleRange;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// How the number cells of one sheet are shown, by row and column from 0.
#[derive(Default)]
pub enum Formats {
    #[default]
    None,
    Styles(StyleRange),
    /// Number formats of a cell, as an index in the list.
    Codes(HashMap<(u32, u32), u16>, Vec<String>),
    /// The text that the file has for the cell.
    Shown(HashMap<(u32, u32), String>),
}

impl Formats {
    pub fn text(&self, at: (u32, u32), value: f64) -> Option<String> {
        match self {
            Formats::None => None,
            Formats::Styles(styles) => format(value, &styles.get(at)?.number_format.as_ref()?.format_code),
            Formats::Codes(cells, codes) => format(value, codes.get(*cells.get(&at)? as usize)?),
            Formats::Shown(cells) => cells.get(&at).cloned(),
        }
    }
}

/// The value rounded to some decimals, half up as spreadsheets do: whole part
/// and decimals. Spreadsheets keep 15 digits.
fn round(value: f64, places: usize) -> (String, String) {
    let text = format!("{value:.14e}");
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let mut digits: Vec<u8> = digits.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let mut whole = exponent.parse::<i32>().unwrap_or(0) + 1; // digits before the point
    while whole < 1 {
        digits.insert(0, 0);
        whole += 1;
    }
    let keep = whole as usize + places;
    let up = digits.get(keep).is_some_and(|d| *d >= 5);
    digits.resize(keep, 0);
    if up {
        let mut at = keep;
        loop {
            if at == 0 {
                digits.insert(0, 1);
                whole += 1;
                break;
            }
            at -= 1;
            if digits[at] < 9 {
                digits[at] += 1;
                break;
            }
            digits[at] = 0;
        }
    }
    let text: String = digits.iter().map(|d| (b'0' + d) as char).collect();
    let (a, b) = text.split_at(whole as usize);
    (a.trim_start_matches('0').to_string(), b.to_string())
}

/// The parts of a format for positive, negative and zero values.
fn sections(code: &str) -> Vec<&str> {
    let (mut out, mut from, mut quoted, mut escaped) = (Vec::new(), 0, false, false);
    for (i, c) in code.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' | '_' | '*' if !quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(&code[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&code[from..]);
    out
}

/// A number in a format such as `#,##0.00 "kg"`. Nothing for formats with more
/// than one number, dates, fractions or exponents.
pub fn format(value: f64, code: &str) -> Option<String> {
    if !value.is_finite() || value.abs() >= 1e15 {
        return None;
    }
    let parts = sections(code);
    let (section, sign) = match (value, parts.len()) {
        (v, 2..) if v < 0.0 => (parts[1], false),
        (0.0, 3..) => (parts[2], false),
        _ => (parts[0], value < 0.0),
    };
    // The number goes where the first digit is.
    let (mut before, mut after, mut pattern) = (String::new(), String::new(), String::new());
    let (mut percent, mut ended) = (0, false);
    let mut chars = section.chars();
    while let Some(c) = chars.next() {
        let mut literal = String::new();
        match c {
            '0' | '#' | '?' | '.' | ',' if !ended => {
                pattern.push(c);
                continue;
            }
            '0' | '#' | '?' => return None,
            '"' => literal.extend(chars.by_ref().take_while(|c| *c != '"')),
            '\\' => literal.extend(chars.next()),
            '_' | '*' => {
                // A space as wide as a character, or one that fills the cell.
                chars.next();
            }
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if let Some(symbol) = inside.strip_prefix('$') {
                    literal.push_str(symbol.split('-').next().unwrap_or(""));
                } else if !inside.chars().all(|c| c.is_ascii_alphanumeric()) || inside.len() < 3 {
                    return None; // a condition or a duration
                }
            }
            '%' => {
                percent += 1;
                literal.push('%');
            }
            c if c.is_ascii_alphabetic() || c == '/' || c == '@' => return None,
            c => literal.push(c),
        }
        ended = !pattern.is_empty();
        if ended { after.push_str(&literal) } else { before.push_str(&literal) }
    }
    if !pattern.contains(['0', '#', '?']) {
        // Such as a dash for zero.
        return Some(before.trim().to_string()).filter(|text| parts.len() > 1 && !text.is_empty());
    }
    let (whole, decimals) = pattern.split_once('.').unwrap_or((&pattern, ""));
    if decimals.contains('.') {
        return None;
    }
    let mut number = value.abs() * 100f64.powi(percent);
    // Commas at the end divide by a thousand, others separate thousands.
    let ending = if decimals.is_empty() { whole } else { decimals };
    let thousands = ending.len() - ending.trim_end_matches(',').len();
    number /= 1000f64.powi(thousands as i32);
    let grouped = whole.trim_end_matches(',').contains(',');
    let decimals = decimals.trim_end_matches(',');
    let (mut a, mut b) = round(number, decimals.len().min(30));
    let least = decimals.rfind('0').map_or(0, |i| i + 1);
    while b.len() > least && b.ends_with('0') {
        b.pop();
    }
    let zeros = whole.matches('0').count();
    if a.len() < zeros {
        a.insert_str(0, &"0".repeat(zeros - a.len()));
    }
    if grouped {
        let mut at = a.len();
        while at > 3 {
            at -= 3;
            a.insert(at, ',');
        }
    }
    let point = if b.is_empty() { "" } else { "." };
    Some(format!("{}{before}{a}{point}{b}{after}", if sign { "-" } else { "" }).trim().to_string()).filter(|text| !text.is_empty())
}

/// The text that an OpenDocument spreadsheet has for its number cells.
pub fn of_ods(path: &Path, sheet: usize) -> Option<Formats> {
    const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
    const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
    const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
    /// The whole file is kept in memory, so big ones show plain numbers.
    const MAX: u64 = 48 << 20;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let part = archive.by_name("content.xml").ok()?;
    let mut source = String::new();
    if part.size() > MAX || part.take(MAX).read_to_string(&mut source).is_err() {
        return None;
    }
    let doc = roxmltree::Document::parse(&source).ok()?;
    let table = doc.descendants().find(|n| n.has_tag_name((OFFICE, "spreadsheet")))?.children().filter(|n| n.has_tag_name((TABLE, "table"))).nth(sheet)?;
    let mut cells = HashMap::new();
    let mut row = 0u32;
    for line in table.descendants().filter(|n| n.has_tag_name((TABLE, "table-row"))) {
        let times = |n: roxmltree::Node, name| n.attribute((TABLE, name)).and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1);
        let rows = times(line, "number-rows-repeated");
        let mut column = 0u32;
        for cell in line.children().filter(|n| n.is_element()) {
            let columns = times(cell, "number-columns-repeated");
            if cell.attribute((OFFICE, "value")).is_some() {
                let shown: String = cell.children().filter(|n| n.has_tag_name((TEXT, "p"))).flat_map(|p| p.descendants()).filter_map(|n| if n.is_text() { n.text() } else { None }).collect();
                if !shown.trim().is_empty() {
                    for at in (0..rows.min(10_000)).flat_map(|r| (0..columns.min(1000)).map(move |c| (r, c))) {
                        cells.insert((row.saturating_add(at.0), column.saturating_add(at.1)), shown.trim().to_string());
                    }
                }
            }
            column = column.saturating_add(columns);
        }
        row = row.saturating_add(rows);
        if cells.len() > 2_000_000 {
            break;
        }
    }
    Some(Formats::Shown(cells))
}

/// The number formats of an Excel 97-2003 sheet.
pub fn of_xls(path: &Path, sheet: &str) -> Option<Formats> {
    let mut data = Vec::new();
    cfb::open(path).ok()?.open_stream("Workbook").ok()?.read_to_end(&mut data).ok()?;
    let short = |b: &[u8], i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]));
    let record = |at: usize| {
        let length = short(&data, at + 2)? as usize;
        Some((short(&data, at)?, data.get(at + 4..at + 4 + length)?))
    };
    // Letters of one or two bytes, as the byte before them says.
    let letters = |b: &[u8], count: usize| -> Option<String> {
        let (wide, b) = b.split_first()?;
        Some(if wide & 1 == 0 {
            b.get(..count)?.iter().map(|b| *b as char).collect()
        } else {
            String::from_utf16_lossy(&b.get(..count * 2)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())
        })
    };
    let (mut at, mut start) = (0, None);
    let mut named: HashMap<u16, String> = [(1, "0"), (2, "0.00"), (3, "#,##0"), (4, "#,##0.00"), (9, "0%"), (10, "0.00%"), (37, "#,##0;(#,##0)"), (38, "#,##0;(#,##0)"), (39, "#,##0.00;(#,##0.00)"), (40, "#,##0.00;(#,##0.00)")]
        .map(|(id, code)| (id, code.to_string()))
        .into();
    let mut styles = Vec::new();
    while let Some((kind, body)) = record(at) {
        match kind {
            0x0809 if short(body, 0) != Some(0x0600) => return None, // older than Excel 97
            0x041e => {
                if let (Some(id), Some(count)) = (short(body, 0), short(body, 2)) {
                    named.extend(letters(&body[4..], count as usize).map(|code| (id, code)));
                }
            }
            0x00e0 => styles.push(short(body, 2)?),
            0x0085 if body.len() > 7 && letters(&body[7..], body[6] as usize).as_deref() == Some(sheet) => {
                start = Some(u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize);
            }
            0x000a => break,
            _ => {}
        }
        at += 4 + body.len();
    }
    let codes = styles.iter().map(|id| named.get(id).cloned().unwrap_or_default()).collect();
    let mut cells = HashMap::new();
    let (mut at, mut depth) = (start?, 0);
    while let Some((kind, body)) = record(at) {
        match kind {
            0x0809 => depth += 1,
            0x000a if depth <= 1 => break,
            0x000a => depth -= 1, // of a chart
            0x0203 | 0x027e | 0x0006 if depth == 1 => {
                cells.insert((short(body, 0)?.into(), short(body, 2)?.into()), short(body, 4)?);
            }
            0x00bd if depth == 1 => {
                let (row, first) = (short(body, 0)?, short(body, 2)?);
                for (i, cell) in body[4..].chunks_exact(6).enumerate() {
                    cells.insert((row.into(), u32::from(first) + i as u32), short(cell, 0)?);
                }
            }
            _ => {}
        }
        at += 4 + body.len();
    }
    Some(Formats::Codes(cells, codes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_excel_formats() {
        for (value, code, shown) in [
            (0.000666667, "0.00%", "0.07%"),
            (0.5, "0%", "50%"),
            (5.4, "0.00", "5.40"),
            (1.005, "0.00", "1.01"),
            (0.995, "0.00", "1.00"),
            (999.995, "#,##0.00", "1,000.00"),
            (1234567.891, "#,##0.00", "1,234,567.89"),
            (-1234.5, "#,##0.00", "-1,234.50"),
            (-1234.5, "#,##0.00_);(#,##0.00)", "(1,234.50)"),
            (-5.0, "0;[Red]-0", "-5"),
            (0.0, "0.00;-0.00;\"-\"??", "-"),
            (0.0, "0;-0;\"none\"", "none"),
            (12.0, "\"$\"#,##0.00", "$12.00"),
            (12.0, "#,##0.00\\ [$€-40A]", "12.00 €"),
            (-3.0, "[$£-809]#,##0", "-£3"),
            (7.0, "0000", "0007"),
            (0.5, "#.##", ".5"),
            (2.5, "0.0##", "2.5"),
            (1234567.0, "#,##0,\"K\"", "1,235K"),
            (1.0, "0 \"kg; net\"", "1 kg; net"),
            (-0.4, "0", "-0"),
        ] {
            assert_eq!(format(value, code).as_deref(), Some(shown), "{value} {code}");
        }
        for code in ["General", "", "@", "0.00E+00", "# ?/?", "yyyy-mm-dd", "[h]:mm", "[>100]0", "000-0000", "\"text\""] {
            assert_eq!(format(12.5, code), None, "{code}");
        }
        assert_eq!(format(f64::NAN, "0"), None);
        assert_eq!(format(1e20, "0"), None);
    }
}
