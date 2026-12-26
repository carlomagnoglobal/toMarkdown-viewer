//! Tables for the viewer: spreadsheets, CSV, SQLite, Parquet, ORC and Avro, a
//! page of rows at a time; and what is inside ZIP archives.

use crate::number_format::{self, Formats};
use calamine::{Data, Reader};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

type Row = Vec<Option<String>>;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Column {
    name: String,
    /// The type as the file states it; may be empty.
    kind: String,
}

#[derive(Serialize, Debug)]
pub struct Table {
    /// Names of the sheets or tables in the file.
    sheets: Vec<String>,
    sheet: usize,
    columns: Vec<Column>,
    /// Row numbers and cells; no cell means NULL or empty.
    rows: Vec<(u64, Row)>,
    /// Rows in all, after filtering.
    total: u64,
}

pub struct Page {
    pub sheet: usize,
    pub offset: u64,
    pub limit: u64,
    /// Only rows with this text, in lower case; empty for all.
    pub filter: String,
}

/// Longer cells are cut: they would make the page too heavy.
const MAX_CELL: usize = 2000;
const MAX_COLUMNS: usize = 500;

fn cut(mut text: String) -> String {
    if let Some((at, _)) = text.char_indices().nth(MAX_CELL) {
        text.truncate(at);
        text.push('…');
    }
    text
}

/// Collects one page of the rows it is given.
struct Collect<'a> {
    page: &'a Page,
    seen: u64,
    rows: Vec<(u64, Row)>,
}

impl<'a> Collect<'a> {
    fn new(page: &'a Page) -> Self {
        Self { page, seen: 0, rows: Vec::new() }
    }

    fn wants(&self) -> bool {
        self.seen >= self.page.offset && (self.rows.len() as u64) < self.page.limit
    }

    fn add(&mut self, number: u64, row: impl FnOnce() -> Row) {
        let filter = &self.page.filter;
        if filter.is_empty() {
            if self.wants() {
                self.rows.push((number, row().into_iter().map(|c| c.map(cut)).collect()));
            }
            self.seen += 1;
            return;
        }
        let row = row();
        // "1234" also finds "1,234".
        let digits = filter.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-'));
        if row.iter().flatten().any(|c| c.to_lowercase().contains(filter) || (digits && c.contains(',') && c.replace(',', "").contains(filter))) {
            if self.wants() {
                self.rows.push((number, row.into_iter().map(|c| c.map(cut)).collect()));
            }
            self.seen += 1;
        }
    }
}

pub const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

pub fn read(path: &Path, page: &Page) -> Result<Table, String> {
    let mut start = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(16).read_to_end(&mut start)).map_err(|e| e.to_string())?;
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if start == SQLITE_MAGIC {
        sqlite(path, page)
    } else if start.starts_with(b"PAR1") || ext == "parquet" {
        parquet(path, page)
    } else if start.starts_with(b"ORC") || ext == "orc" {
        guarded(|| orc(path, page))
    } else if start.starts_with(b"Obj\x01") || ext == "avro" {
        guarded(|| avro(path, page))
    } else if start.starts_with(b"PK") || ext == "fods" || start.starts_with(b"\xd0\xcf\x11\xe0") {
        spreadsheet(path, page)
    } else {
        csv(path, page)
    }
}

/// "A", "B", … "Z", "AA", …
fn letters(mut n: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return out;
        }
        n = n / 26 - 1;
    }
}

/// `shown`: how a number looks in the spreadsheet, if known.
fn cell_text(cell: &Data, shown: impl FnOnce(f64) -> Option<String>) -> Option<String> {
    match cell {
        Data::Empty => None,
        Data::Float(n) => shown(*n).or_else(|| Some(cell.to_string())),
        Data::Int(n) => shown(*n as f64).or_else(|| Some(cell.to_string())),
        Data::DateTimeIso(text) => Some(text.replacen('T', " ", 1)),
        // "PT01H30M00S"
        Data::DurationIso(text) => {
            let parts: Vec<_> = text.strip_prefix("PT").unwrap_or("").split_inclusive(['H', 'M', 'S']).collect();
            Some(match parts[..] {
                [h, m, s] if h.ends_with('H') && m.ends_with('M') && s.ends_with('S') => format!("{}:{}:{}", &h[..h.len() - 1], &m[..m.len() - 1], &s[..s.len() - 1]),
                _ => text.clone(),
            })
        }
        // Below one day, it is a time of day.
        Data::DateTime(d) if d.is_datetime() && d.as_f64() >= 1.0 => {
            let (y, mo, d, h, mi, s, _) = d.to_ymd_hms_milli();
            let date = format!("{y:04}-{mo:02}-{d:02}");
            Some(if (h, mi, s) == (0, 0, 0) { date } else { format!("{date} {h:02}:{mi:02}:{s:02}") })
        }
        Data::DateTime(d) => {
            let seconds = (d.as_f64() * 86400.0).round() as i64;
            Some(format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60))
        }
        Data::Bool(b) => Some(if *b { "TRUE" } else { "FALSE" }.to_string()),
        other => Some(other.to_string()),
    }
}

struct Sheet {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    index: usize,
    names: Vec<String>,
    cells: calamine::Range<Data>,
    formats: Formats,
}

/// A file as LibreOffice converted it, with its path, size and time.
type Converted = ((PathBuf, u64, Option<SystemTime>), Arc<[u8]>);

/// The names of the sheets, and the cells of one with their number formats.
fn sheet_of<R: Read + std::io::Seek>(path: &Path, mut book: calamine::Sheets<R>, index: usize) -> Result<(Vec<String>, calamine::Range<Data>, Formats), String> {
    let names = book.sheet_names().to_vec();
    let name = names.get(index).or(names.first()).ok_or("This workbook has no sheets")?;
    let cells = book.worksheet_range(name).map_err(|e| e.to_string())?;
    // Without them, the plain numbers are shown.
    let formats = match &mut book {
        calamine::Sheets::Xlsx(book) => book.worksheet_style(name).ok().map(Formats::Styles),
        calamine::Sheets::Ods(_) => number_format::of_ods(path, index),
        calamine::Sheets::Xls(_) => number_format::of_xls(path, name),
        calamine::Sheets::Xlsb(_) => None,
    };
    Ok((names, cells, formats.unwrap_or_default()))
}

fn spreadsheet(path: &Path, page: &Page) -> Result<Table, String> {
    // Every page needs the whole sheet read, so the last one is kept.
    static LAST: Mutex<Option<Arc<Sheet>>> = Mutex::new(None);
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let (size, modified) = (meta.len(), meta.modified().ok());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let kept = last.clone().filter(|s| s.path == path && s.size == size && s.modified == modified && s.index == page.sheet);
    let sheet = match kept {
        Some(sheet) => sheet,
        None => {
            *last = None;
            let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let unreadable = |e: calamine::Error| {
                if e.to_string().to_lowercase().contains("password") {
                    return crate::books::PROTECTED.to_string();
                }
                format!("This {} file is damaged or incomplete.", ext.to_uppercase())
            };
            let (names, cells, formats) = if matches!(ext.as_str(), "numbers" | "fods") {
                // Kept, so that the other sheets open at once.
                static CONVERTED: Mutex<Option<Converted>> = Mutex::new(None);
                let mut converted = CONVERTED.lock().unwrap_or_else(|e| e.into_inner());
                let key = (path.to_path_buf(), size, modified);
                let data = match converted.as_ref().filter(|(k, _)| *k == key) {
                    Some((_, data)) => data.clone(),
                    None => {
                        let data: Arc<[u8]> = crate::books::office_convert(path, "xlsx")?.into();
                        *converted = Some((key, data.clone()));
                        data
                    }
                };
                sheet_of(path, calamine::open_workbook_auto_from_rs(std::io::Cursor::new(data)).map_err(unreadable)?, page.sheet)?
            } else if crate::slides::is_encrypted(path) {
                return Err(crate::books::PROTECTED.into());
            } else {
                sheet_of(path, calamine::open_workbook_auto(path).map_err(unreadable)?, page.sheet)?
            };
            let sheet = Arc::new(Sheet { path: path.to_path_buf(), size, modified, index: page.sheet, names, cells, formats });
            *last = Some(sheet.clone());
            sheet
        }
    };
    drop(last);
    let (first_row, first_column) = sheet.cells.start().unwrap_or((0, 0));
    let width = sheet.cells.width().min(MAX_COLUMNS);
    let mut out = Collect::new(page);
    for (i, row) in sheet.cells.rows().enumerate() {
        out.add(first_row as u64 + i as u64 + 1, || {
            let at = |j: usize| (first_row + i as u32, first_column + j as u32);
            row.iter().take(width).enumerate().map(|(j, cell)| cell_text(cell, |n| sheet.formats.text(at(j), n))).collect()
        });
    }
    Ok(Table {
        sheets: sheet.names.clone(),
        sheet: page.sheet.min(sheet.names.len() - 1),
        columns: (0..width).map(|i| Column { name: letters(first_column as usize + i), kind: String::new() }).collect(),
        rows: out.rows,
        total: out.seen,
    })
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

fn csv(path: &Path, page: &Page) -> Result<Table, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).unwrap_or_else(|e| e.as_bytes().iter().map(|b| *b as char).collect());
    let text = text.trim_start_matches('\u{feff}');
    let tabs = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(if tabs { b'\t' } else { separator(text) })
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
    Ok(Table {
        sheets: Vec::new(),
        sheet: 0,
        columns: names.into_iter().map(|name| Column { name, kind: String::new() }).collect(),
        rows: out.rows,
        total: out.seen,
    })
}

fn sqlite(path: &Path, page: &Page) -> Result<Table, String> {
    use rusqlite::{types::ValueRef, Connection, OpenFlags};
    let fail = |e: rusqlite::Error| format!("This database cannot be read: {e}");
    let mut url = url::Url::from_file_path(path).map_err(|_| "Not a full path")?;
    // Reading must not leave files next to the database. Only one that is in
    // use, with changes still in its log, needs the usual way of opening.
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let in_use = std::fs::metadata(&log).is_ok_and(|m| m.len() > 0);
    url.set_query(Some(if in_use { "mode=ro" } else { "mode=ro&immutable=1" }));
    let db = Connection::open_with_flags(url.as_str(), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).map_err(fail)?;
    // Views can take forever.
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let handle = db.get_interrupt_handle();
    std::thread::spawn(move || {
        if wait.recv_timeout(Duration::from_secs(30)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            handle.interrupt();
        }
    });
    let sheets = db
        .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name COLLATE NOCASE")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>())
        .map_err(fail)?;
    let sheet = page.sheet.min(sheets.len().saturating_sub(1));
    let Some(name) = sheets.get(sheet) else {
        return Err("This database has no tables".to_string());
    };
    let table = format!("\"{}\"", name.replace('"', "\"\""));
    let mut query = if page.filter.is_empty() {
        db.prepare(&format!("SELECT * FROM {table} LIMIT {} OFFSET {}", page.limit, page.offset))
    } else {
        db.prepare(&format!("SELECT * FROM {table}"))
    }
    .map_err(fail)?;
    let columns: Vec<Column> = query
        .columns()
        .take(MAX_COLUMNS)
        .map(|c| Column { name: c.name().to_string(), kind: c.decl_type().unwrap_or_default().to_string() })
        .collect();
    // Without a filter, the query has skipped the rows before this page.
    let direct = Page { sheet, offset: 0, limit: page.limit, filter: String::new() };
    let mut out = Collect::new(if page.filter.is_empty() { &direct } else { page });
    let mut number = if page.filter.is_empty() { page.offset } else { 0 };
    let mut rows = query.query([]).map_err(fail)?;
    while let Some(row) = rows.next().map_err(fail)? {
        number += 1;
        let cells = (0..columns.len())
            .map(|i| {
                Ok(match row.get_ref(i)? {
                    ValueRef::Null => None,
                    ValueRef::Integer(n) => Some(n.to_string()),
                    ValueRef::Real(n) => Some(n.to_string()),
                    ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                    ValueRef::Blob(b) => Some(format!("[{} bytes]", b.len())),
                })
            })
            .collect::<Result<Row, rusqlite::Error>>()
            .map_err(fail)?;
        out.add(number, || cells);
    }
    let total = if page.filter.is_empty() {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).map_err(fail)? as u64
    } else {
        out.seen
    };
    drop(done);
    Ok(Table { sheets, sheet, columns, rows: out.rows, total })
}

fn parquet(path: &Path, page: &Page) -> Result<Table, String> {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::Field;
    let fail = |e: parquet::errors::ParquetError| format!("This Parquet file is damaged or incomplete ({e})");
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = SerializedFileReader::new(file).map_err(fail)?;
    let columns = reader.metadata().file_metadata().schema().get_fields().iter().take(MAX_COLUMNS).map(|field| {
        let kind = if field.is_primitive() {
            match field.get_basic_info().logical_type_ref() {
                Some(logical) => format!("{logical:?}").split(['(', ' ', '{']).next().unwrap_or_default().to_uppercase(),
                None => field.get_physical_type().to_string(),
            }
        } else {
            "NESTED".to_string()
        };
        Column { name: field.name().to_string(), kind }
    });
    let columns = columns.collect();
    let mut out = Collect::new(page);
    let mut number = 0;
    for i in 0..reader.num_row_groups() {
        let group = reader.get_row_group(i).map_err(fail)?;
        let count = group.metadata().num_rows() as u64;
        // Without a filter, only the parts with rows of this page are read.
        let full = out.rows.len() as u64 >= page.limit;
        if page.filter.is_empty() && (full || out.seen + count <= page.offset) {
            out.seen += count;
            number += count;
            continue;
        }
        let end = number + count;
        for row in group.get_row_iter(None).map_err(fail)? {
            let row = row.map_err(fail)?;
            number += 1;
            out.add(number, || {
                row.get_column_iter()
                    .take(MAX_COLUMNS)
                    .map(|(_, field)| match field {
                        Field::Null => None,
                        Field::Str(s) => Some(s.clone()),
                        Field::Bytes(b) => Some(match std::str::from_utf8(b.data()) {
                            Ok(text) if !text.contains(char::is_control) => text.to_string(),
                            _ => format!("[{} bytes]", b.len()),
                        }),
                        Field::TimestampMillis(_) | Field::TimestampMicros(_) => {
                            let text = field.to_string();
                            let text = text.trim_end_matches(" +00:00");
                            Some(if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text }.to_string())
                        }
                        other => Some(other.to_string()),
                    })
                    .collect()
            });
            if page.filter.is_empty() && out.rows.len() as u64 >= page.limit {
                out.seen += end - number;
                number = end;
                break;
            }
        }
    }
    Ok(Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total: out.seen })
}

/// A damaged file can make a library panic; that must not take the app down.
fn guarded(work: impl FnOnce() -> Result<Table, String>) -> Result<Table, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err("This file is damaged".to_string()))
}

/// "2026-05-01 12:00:00", with a fraction only if there is one.
fn time_text(time: Option<chrono::DateTime<chrono::Utc>>) -> String {
    time.map_or("[invalid date]".to_string(), |t| t.format("%Y-%m-%d %H:%M:%S%.f").to_string())
}

fn orc(path: &Path, page: &Page) -> Result<Table, String> {
    use arrow::util::display::{ArrayFormatter, FormatOptions};
    use orc_rust::arrow_reader::ArrowReaderBuilder;
    let fail = |e: &dyn std::fmt::Display| format!("This ORC file is damaged or incomplete ({e})");
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let builder = ArrowReaderBuilder::try_new(file).map_err(|e| fail(&e))?;
    let schema = builder.schema();
    let reader = builder.build();
    let total = reader.total_row_count();
    let columns = schema.fields().iter().take(MAX_COLUMNS).map(|f| {
        let kind = if f.data_type().is_nested() { "NESTED".to_string() } else { f.data_type().to_string().to_uppercase() };
        Column { name: f.name().clone(), kind }
    });
    let columns = columns.collect();
    let options = FormatOptions::default().with_timestamp_format(Some("%Y-%m-%d %H:%M:%S%.f"));
    let mut out = Collect::new(page);
    let mut number = 0;
    for batch in reader {
        let batch = batch.map_err(|e| fail(&e))?;
        let arrays = &batch.columns()[..batch.num_columns().min(MAX_COLUMNS)];
        let cells = arrays.iter().map(|a| ArrayFormatter::try_new(a.as_ref(), &options)).collect::<Result<Vec<_>, _>>().map_err(|e| fail(&e))?;
        for i in 0..batch.num_rows() {
            number += 1;
            out.add(number, || {
                arrays
                    .iter()
                    .zip(&cells)
                    .map(|(a, cell)| match a.data_type() {
                        _ if arrow::array::Array::is_null(a, i) => None,
                        arrow::datatypes::DataType::Binary => {
                            let bytes = arrow::array::AsArray::as_binary::<i32>(a).value(i);
                            Some(format!("[{} bytes]", bytes.len()))
                        }
                        _ => Some(cell.value(i).try_to_string().unwrap_or_else(|_| "[unreadable]".to_string())),
                    })
                    .collect()
            });
        }
        if page.filter.is_empty() && out.rows.len() as u64 >= page.limit {
            break;
        }
    }
    let total = if page.filter.is_empty() { total } else { out.seen };
    Ok(Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total })
}

fn avro(path: &Path, page: &Page) -> Result<Table, String> {
    use apache_avro::{types::Value, Reader, Schema};
    /// The type besides null, which most columns allow.
    fn main_type(schema: &Schema) -> &Schema {
        match schema {
            Schema::Union(union) => {
                let mut types = union.variants().iter().filter(|s| !matches!(s, Schema::Null));
                match (types.next(), types.next()) {
                    (Some(only), None) => only,
                    _ => schema,
                }
            }
            _ => schema,
        }
    }
    fn kind(schema: &Schema) -> String {
        match main_type(schema) {
            Schema::Record(_) | Schema::Array(_) | Schema::Map(_) | Schema::Ref { .. } => "NESTED".to_string(),
            // The name of the variant, such as "TimestampMillis".
            other => format!("{other:?}").split(['(', ' ', '{']).next().unwrap_or_default().to_uppercase(),
        }
    }
    fn text(value: &Value, schema: Option<&Schema>) -> Option<String> {
        use chrono::DateTime;
        let clock = |seconds: i64| format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
        Some(match value {
            Value::Null => return None,
            Value::Union(_, inner) => return text(inner, schema.map(main_type)),
            Value::Boolean(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Long(n) => n.to_string(),
            Value::Float(n) => n.to_string(),
            Value::Double(n) => n.to_string(),
            Value::String(s) | Value::Enum(_, s) => s.clone(),
            Value::Bytes(b) | Value::Fixed(_, b) => format!("[{} bytes]", b.len()),
            Value::Date(days) => DateTime::from_timestamp(*days as i64 * 86400, 0).map_or("[invalid date]".to_string(), |d| d.format("%Y-%m-%d").to_string()),
            Value::TimeMillis(n) => clock(*n as i64 / 1000),
            Value::TimeMicros(n) => clock(n / 1_000_000),
            Value::TimestampMillis(n) | Value::LocalTimestampMillis(n) => time_text(DateTime::from_timestamp_millis(*n)),
            Value::TimestampMicros(n) | Value::LocalTimestampMicros(n) => time_text(DateTime::from_timestamp_micros(*n)),
            Value::TimestampNanos(n) | Value::LocalTimestampNanos(n) => time_text(Some(DateTime::from_timestamp_nanos(*n))),
            Value::Uuid(id) => id.to_string(),
            Value::BigDecimal(n) => n.to_string(),
            Value::Decimal(n) => {
                let bytes = Vec::<u8>::try_from(n).ok()?;
                match schema {
                    Some(Schema::Decimal(d)) if bytes.len() <= 16 => decimal(&bytes, d.scale),
                    _ => format!("[{} bytes]", bytes.len()),
                }
            }
            nested => serde_json::Value::try_from(nested.clone()).map_or_else(|_| format!("{nested:?}"), |v| v.to_string()),
        })
    }
    let fail = |e: apache_avro::Error| format!("This Avro file is damaged or incomplete ({e})");
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = Reader::new(std::io::BufReader::new(file)).map_err(fail)?;
    let schema = reader.writer_schema().clone();
    // Files usually hold records; others have a single column.
    let fields: Vec<(&str, &Schema)> = match &schema {
        Schema::Record(record) => record.fields.iter().take(MAX_COLUMNS).map(|f| (f.name.as_str(), &f.schema)).collect(),
        other => vec![("value", other)],
    };
    let mut out = Collect::new(page);
    for (i, value) in reader.enumerate() {
        let value = value.map_err(fail)?;
        out.add(i as u64 + 1, || match &value {
            Value::Record(cells) => cells.iter().zip(&fields).map(|((_, v), (_, s))| text(v, Some(main_type(s)))).collect(),
            other => vec![text(other, fields.first().map(|f| f.1))],
        });
    }
    let columns = fields.iter().map(|(name, s)| Column { name: name.to_string(), kind: kind(s) }).collect();
    Ok(Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total: out.seen })
}

/// A big-endian two's complement number with `scale` decimals.
fn decimal(bytes: &[u8], scale: usize) -> String {
    let start = if bytes.first().is_some_and(|b| *b >= 128) { -1 } else { 0 };
    let n = bytes.iter().fold(start, |n: i128, b| (n << 8) | *b as i128);
    let digits = format!("{:0>width$}", n.unsigned_abs(), width = scale + 1);
    let (whole, part) = digits.split_at(digits.len() - scale);
    format!("{}{whole}{}{part}", if n < 0 { "-" } else { "" }, if scale > 0 { "." } else { "" })
}

// ---- ZIP archives ----

#[derive(Serialize, Debug)]
pub struct Entry {
    name: String,
    dir: bool,
    size: u64,
    packed: u64,
    modified: String,
    encrypted: bool,
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn zip(path: &Path) -> Result<Zip, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| format!("This archive cannot be read: {e}"))
}

pub fn zip_entries(path: &Path) -> Result<Vec<Entry>, String> {
    let mut archive = zip(path)?;
    (0..archive.len())
        .map(|i| {
            let entry = archive.by_index_raw(i).map_err(|e| e.to_string())?;
            Ok(Entry {
                name: entry.name().to_string(),
                dir: entry.is_dir(),
                size: entry.size(),
                packed: entry.compressed_size(),
                modified: entry
                    .last_modified()
                    .map(|d| format!("{:04}-{:02}-{:02} {:02}:{:02}", d.year(), d.month(), d.day(), d.hour(), d.minute()))
                    .unwrap_or_default(),
                encrypted: entry.encrypted(),
            })
        })
        .collect()
}

/// The most an archive may unpack to.
const MAX_UNPACKED: u64 = 8 << 30;

fn unpack(archive: &mut Zip, index: usize, to: &Path, left: &mut u64) -> Result<(), String> {
    let entry = archive.by_index(index).map_err(|e| e.to_string())?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::File::create_new(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let written = std::io::copy(&mut entry.take(*left + 1), &mut file).map_err(|e| e.to_string())?;
    *left = left.checked_sub(written).ok_or("The archive unpacks to more than 8 GB")?;
    Ok(())
}

/// Unpack one file to a temporary folder to look at it. It is read-only,
/// because changes would not go back into the archive.
pub fn zip_view(path: &Path, index: usize) -> Result<PathBuf, String> {
    let mut archive = zip(path)?;
    let name = archive.by_index_raw(index).map_err(|e| e.to_string())?.enclosed_name();
    let name = name.as_deref().and_then(Path::file_name).ok_or("This entry has no usable name")?.to_owned();
    let to = temporary_place().join(name);
    unpack(&mut archive, index, &to, &mut { MAX_UNPACKED })?;
    make_readonly(&to)?;
    Ok(to)
}

fn temporary_place() -> PathBuf {
    std::env::temp_dir().join(format!("tomarkdown-zip-{}", uuid::Uuid::new_v4()))
}

fn make_readonly(to: &Path) -> Result<(), String> {
    let mut permissions = std::fs::metadata(&to).map_err(|e| e.to_string())?.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(to, permissions).map_err(|e| e.to_string())
}

/// The name of an attachment as a plain file name: senders can write anything.
pub fn safe_name(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|\u{202e}\u{202d}\u{2066}\u{2067}".contains(c) { '_' } else { c }).collect();
    let name = name.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    // Too long for a file system: the end has the type.
    let from = name.char_indices().rev().take_while(|(i, _)| name.len() - i <= 180).last().map_or(0, |(i, _)| i);
    if name.is_empty() { "attachment".to_string() } else { name[from..].to_string() }
}

/// Put an attachment in a temporary folder to look at it, as `zip_view` does.
pub fn attachment_view(name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let to = temporary_place().join(safe_name(name));
    std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&to, data).map_err(|e| e.to_string())?;
    make_readonly(&to)?;
    Ok(to)
}

/// Unpack everything into a new folder next to the archive.
pub fn zip_extract(path: &Path) -> Result<PathBuf, String> {
    let mut archive = zip(path)?;
    let base = path.with_extension("");
    let to = (1..1000)
        .map(|n| if n == 1 { base.clone() } else { PathBuf::from(format!("{} {n}", base.display())) })
        .find(|p| !p.exists())
        .ok_or("There are too many folders with this name")?;
    std::fs::create_dir(&to).map_err(|e| e.to_string())?;
    let mut left = MAX_UNPACKED;
    let result = (0..archive.len()).try_for_each(|i| {
        let entry = archive.by_index_raw(i).map_err(|e| e.to_string())?;
        // None for names that lead out of the folder.
        let (name, dir) = (entry.enclosed_name().ok_or_else(|| format!("Unsafe name in the archive: {}", entry.name()))?, entry.is_dir());
        drop(entry);
        if dir { std::fs::create_dir_all(to.join(name)).map_err(|e| e.to_string()) } else { unpack(&mut archive, i, &to.join(name), &mut left) }
    });
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&to); // created above, so nothing else is in it
        return Err(e);
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn page(sheet: usize, offset: u64, limit: u64, filter: &str) -> Page {
        Page { sheet, offset, limit, filter: filter.to_string() }
    }
    fn cells(table: &Table) -> Vec<Vec<&str>> {
        table.rows.iter().map(|(_, r)| r.iter().map(|c| c.as_deref().unwrap_or("NULL")).collect()).collect()
    }
    fn names(table: &Table) -> Vec<&str> {
        table.columns.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn flat_spreadsheets_open_when_libreoffice_is_installed() {
        if crate::books::installed(&["soffice"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.fods");
        let sheet = |name: &str, text: &str| format!("<table:table table:name=\"{name}\"><table:table-row><table:table-cell office:value-type=\"string\"><text:p>{text}</text:p></table:table-cell></table:table-row></table:table>");
        std::fs::write(&file, format!("<?xml version=\"1.0\"?><office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\" office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\"><office:body><office:spreadsheet>{}{}</office:spreadsheet></office:body></office:document>", sheet("One", "first"), sheet("Two", "second"))).unwrap();
        assert_eq!(cells(&read(&file, &page(0, 0, 9, "")).unwrap()), [["first"]]);
        let t = read(&file, &page(1, 0, 9, "")).unwrap();
        assert_eq!((t.sheets.len(), cells(&t)), (2, vec![vec!["second"]]));
    }

    #[test]
    fn numbers_look_as_in_the_spreadsheet() {
        if crate::books::installed(&["soffice"]).is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let flat = dir.path().join("a.fods");
        // An empty row and column first; two equal rows; a percentage, and a number without format.
        let row = "<table:table-row table:number-rows-repeated=\"2\"><table:table-cell/><table:table-cell table:style-name=\"m\" office:value-type=\"float\" office:value=\"1234.5\"/><table:table-cell table:style-name=\"p\" office:value-type=\"percentage\" office:value=\"0.0725\"/><table:table-cell office:value-type=\"float\" office:value=\"0.125\"/><table:table-cell office:value-type=\"date\" office:date-value=\"2026-06-15T18:00:00\" table:style-name=\"d\"/></table:table-row>";
        std::fs::write(&flat, format!("<?xml version=\"1.0\"?><office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" office:version=\"1.2\" office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\"><office:automatic-styles><number:number-style style:name=\"N1\" number:language=\"en\" number:country=\"US\"><number:number number:decimal-places=\"2\" number:min-decimal-places=\"2\" number:min-integer-digits=\"1\" number:grouping=\"true\"/></number:number-style><number:percentage-style style:name=\"N2\" number:language=\"en\" number:country=\"US\"><number:number number:decimal-places=\"1\" number:min-decimal-places=\"1\" number:min-integer-digits=\"1\"/><number:text>%</number:text></number:percentage-style><number:date-style style:name=\"N3\"><number:year number:style=\"long\"/><number:text>-</number:text><number:month number:style=\"long\"/><number:text>-</number:text><number:day number:style=\"long\"/><number:text> </number:text><number:hours number:style=\"long\"/><number:text>:</number:text><number:minutes number:style=\"long\"/></number:date-style><style:style style:name=\"m\" style:family=\"table-cell\" style:data-style-name=\"N1\"/><style:style style:name=\"p\" style:family=\"table-cell\" style:data-style-name=\"N2\"/><style:style style:name=\"d\" style:family=\"table-cell\" style:data-style-name=\"N3\"/></office:automatic-styles><office:body><office:spreadsheet><table:table table:name=\"S\"><table:table-row><table:table-cell/></table:table-row>{row}</table:table></office:spreadsheet></office:body></office:document>")).unwrap();
        for kind in ["fods", "xlsx", "xls", "ods"] {
            let file = dir.path().join(format!("a.{kind}"));
            if kind != "fods" {
                std::fs::write(&file, crate::books::office_convert(&flat, kind).unwrap()).unwrap();
            }
            let t = read(&file, &page(0, 0, 9, "1234.5")).unwrap();
            assert_eq!(t.total, 2, "{kind}");
            let last: Vec<_> = t.rows[1].1.iter().rev().take(4).rev().map(|c| c.as_deref().unwrap_or("")).collect();
            // 7.25% has no exact binary form: programs may round it either way.
            assert_eq!([last[0], last[2], last[3]], ["1,234.50", "0.125", "2026-06-15 18:00:00"], "{kind}");
            assert!(matches!(last[1], "7.3%" | "7.2%"), "{kind} {}", last[1]);
        }
    }

    #[test]
    fn damaged_spreadsheets_say_so() {
        let dir = tempfile::tempdir().unwrap();
        for (name, data) in [("a.xlsx", &b"PK\x03\x04 cut off"[..]), ("a.ods", b"PK\x03\x04 cut off"), ("a.xls", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1 cut off")] {
            let file = dir.path().join(name);
            std::fs::write(&file, data).unwrap();
            let kind = name[2..].to_uppercase();
            assert_eq!(read(&file, &page(0, 0, 9, "")).unwrap_err(), format!("This {kind} file is damaged or incomplete."));
        }
    }

    #[test]
    fn csv_finds_separators_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.csv");
        std::fs::write(&file, "\u{feff}name;\"a,b\nc\"\nAna;1\nLuís;2;extra\nBob;\n").unwrap();
        let t = read(&file, &page(0, 1, 1, "")).unwrap();
        assert_eq!(names(&t), ["name", "a,b\nc", ""]);
        assert_eq!((t.total, cells(&t), t.rows[0].0), (3, vec![vec!["Luís", "2", "extra"]], 2));
        let t = read(&file, &page(0, 0, 10, "luís")).unwrap();
        assert_eq!((t.total, t.rows[0].0), (1, 2));
        std::fs::write(&file, b"a,b\n\xe9,1\n").unwrap();
        assert_eq!(cells(&read(&file, &page(0, 0, 9, "")).unwrap()), [["é", "1"]]);
        std::fs::write(&file, "").unwrap();
        assert_eq!(read(&file, &page(0, 0, 9, "")).unwrap().total, 0);
    }

    #[test]
    fn sqlite_is_read_without_touching_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a b?#.db");
        let db = rusqlite::Connection::open(&file).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE \"od\"\"d\" (id INTEGER PRIMARY KEY, t TEXT, b BLOB, r REAL);
             INSERT INTO \"od\"\"d\" VALUES (1, 'Uno', x'0102', 1.5), (2, NULL, NULL, 2), (3, 'tres', NULL, NULL);
             CREATE VIEW v AS SELECT id FROM \"od\"\"d\"; CREATE TABLE empty (x);",
        )
        .unwrap();
        // Still open: its rows are only in the log.
        assert_eq!(read(&file, &page(1, 0, 9, "")).unwrap().total, 3);
        drop(db);
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        let t = read(&file, &page(1, 1, 2, "")).unwrap();
        assert_eq!(t.sheets, ["empty", "od\"d", "v"]);
        assert_eq!(cells(&t), [["2", "NULL", "NULL", "2"], ["3", "tres", "NULL", "NULL"]]);
        assert_eq!((t.total, t.rows[0].0, t.columns[1].kind.as_str()), (3, 2, "TEXT"));
        assert_eq!(cells(&read(&file, &page(1, 0, 9, "uno")).unwrap()), [["1", "Uno", "[2 bytes]", "1.5"]]);
        assert_eq!(read(&file, &page(0, 0, 9, "")).unwrap().total, 0);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), before);
    }

    #[test]
    fn columns_are_lettered_like_in_a_spreadsheet() {
        assert_eq!([0, 25, 26, 701, 702].map(letters), ["A", "Z", "AA", "ZZ", "AAA"]);
    }

    #[test]
    fn avro_values_are_readable() {
        assert_eq!([decimal(&[0x04, 0xd2], 2), decimal(&[0xff], 2), decimal(&[5], 0), decimal(&[], 1)], ["12.34", "-0.01", "5", "0.0"]);
        use apache_avro::{types::Value, Schema, Writer};
        let schema = r#"{"type":"record","name":"r","fields":[{"name":"n","type":["null","string"]},{"name":"d","type":{"type":"int","logicalType":"date"}},{"name":"l","type":{"type":"array","items":"int"}}]}"#;
        let schema = Schema::parse_str(schema).unwrap();
        let mut writer = Writer::new(&schema, Vec::new()).unwrap();
        for name in [Value::Union(0, Box::new(Value::Null)), Value::Union(1, Box::new(Value::String("ñ".into())))] {
            let list = Value::Array(vec![Value::Int(1), Value::Int(2)]);
            writer.append_value(Value::Record(vec![("n".into(), name), ("d".into(), Value::Date(1)), ("l".into(), list)])).unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.avro");
        std::fs::write(&file, writer.into_inner().unwrap()).unwrap();
        let t = read(&file, &page(0, 0, 9, "")).unwrap();
        assert_eq!(cells(&t), [["NULL", "1970-01-02", "[1,2]"], ["ñ", "1970-01-02", "[1,2]"]]);
        assert_eq!(t.columns.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), ["STRING", "DATE", "NESTED"]);
        assert_eq!(read(&file, &page(0, 0, 9, "ñ")).unwrap().total, 1);
    }

    #[test]
    fn damaged_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for (name, data) in [("a.parquet", &b"PAR1 not a table"[..]), ("a.parquet", b"x"), ("a.orc", b"ORC\nnot a table"), ("a.orc", b""), ("a.avro", b"Obj\x01\nnot a table"), ("a.avro", b"x"), ("a.xlsx", b"PK\x03\x04junk"), ("a.db", b"SQLite format 3\0junk")] {
            let file = dir.path().join(name);
            std::fs::write(&file, data).unwrap();
            assert!(read(&file, &page(0, 0, 9, "")).is_err(), "{name}");
        }
    }

    #[test]
    fn attachments_get_safe_names() {
        for (name, safe) in [
            ("a b.pdf", "a b.pdf"), ("../../etc/passwd", "_.._etc_passwd"), ("C:\\x\\y.txt", "C__x_y.txt"), (".bashrc", "bashrc"),
            ("", "attachment"), ("..", "attachment"), ("a\u{202e}fdp.exe", "a_fdp.exe"), ("Список.doc", "Список.doc"),
        ] {
            assert_eq!(safe_name(name), safe);
        }
        let long = safe_name(&format!("{}.pdf", "é".repeat(400)));
        assert!(long.len() <= 180 && long.ends_with(".pdf"));
        let file = attachment_view("../x.txt", b"hi").unwrap();
        assert_eq!((file.file_name().unwrap().to_str().unwrap(), std::fs::read(&file).unwrap()), ("_x.txt", b"hi".to_vec()));
        assert!(file.starts_with(std::env::temp_dir()) && std::fs::metadata(&file).unwrap().permissions().readonly());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn zip_files_unpack_safely() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, entries: &[(&str, &str)]| {
            let file = dir.path().join(name);
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            for (name, data) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            file
        };
        let good = make("a.zip", &[("one.txt", "1"), ("sub/two.md", "# 2")]);
        let entries = zip_entries(&good).unwrap();
        assert_eq!((entries.len(), entries[1].name.as_str(), entries[1].size), (2, "sub/two.md", 3));
        let view = zip_view(&good, 1).unwrap();
        assert!(view.ends_with("two.md") && std::fs::metadata(&view).unwrap().permissions().readonly());
        std::fs::remove_dir_all(view.parent().unwrap()).unwrap();
        assert_eq!(zip_extract(&good).unwrap(), dir.path().join("a"));
        assert_eq!(std::fs::read_to_string(dir.path().join("a/sub/two.md")).unwrap(), "# 2");
        assert_eq!(zip_extract(&good).unwrap(), dir.path().join("a 2"));

        let bad = make("b.zip", &[("ok.txt", "1"), ("../evil.txt", "x")]);
        assert!(zip_extract(&bad).is_err());
        assert!(!dir.path().join("b").exists() && !dir.path().join("evil.txt").exists());
    }
}
