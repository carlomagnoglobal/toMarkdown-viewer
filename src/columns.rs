//! Tables from Arrow and Feather files, NumPy arrays and Hadoop's sequence files.

use crate::tables::{Collect, Column, Page, Table, MAX_COLUMNS};
use arrow::array::{make_array, Array, ArrayRef, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// `total`: the rows in all, if known without reading them.
pub fn batches(schema: &Schema, batches: impl Iterator<Item = Result<RecordBatch, String>>, total: Option<u64>, page: &Page) -> Result<Table, String> {
    use arrow::util::display::{ArrayFormatter, FormatOptions};
    let columns = schema.fields().iter().take(MAX_COLUMNS).map(|f| {
        let kind = match f.data_type() {
            DataType::Dictionary(_, values) => format!("{values} (dictionary)").to_uppercase(),
            t if t.is_nested() => "NESTED".to_string(),
            t => t.to_string().to_ascii_uppercase(),
        };
        Column { name: f.name().clone(), kind }
    });
    let columns = columns.collect();
    let options = FormatOptions::default().with_timestamp_format(Some("%Y-%m-%d %H:%M:%S%.f")).with_timestamp_tz_format(Some("%Y-%m-%d %H:%M:%S%.f %:z"));
    let mut out = Collect::new(page);
    let mut number = 0;
    for batch in batches {
        let batch = batch?;
        let arrays = &batch.columns()[..batch.num_columns().min(MAX_COLUMNS)];
        let cells = arrays.iter().map(|a| ArrayFormatter::try_new(a.as_ref(), &options)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        for i in 0..batch.num_rows() {
            number += 1;
            out.add(number, || {
                arrays
                    .iter()
                    .zip(&cells)
                    .map(|(a, cell)| match a.data_type() {
                        _ if a.is_null(i) => None,
                        // Written as two digits for each byte.
                        DataType::Binary | DataType::LargeBinary | DataType::FixedSizeBinary(_) | DataType::BinaryView => Some(cell.value(i).try_to_string().map_or("[unreadable]".to_string(), |hex| format!("[{} bytes]", hex.len() / 2))),
                        _ => Some(cell.value(i).try_to_string().unwrap_or_else(|_| "[unreadable]".to_string())),
                    })
                    .collect()
            });
        }
        if total.is_some() && page.filter.is_empty() && out.rows.len() as u64 >= page.limit {
            break;
        }
    }
    let total = total.filter(|_| page.filter.is_empty()).unwrap_or(out.seen);
    Ok(Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total })
}

fn damaged(path: &Path) -> String {
    format!("This {} file is damaged or incomplete.", crate::file_types::extension_of(path).to_uppercase())
}

/// The most that one part of an Arrow file may need when it is unpacked.
const PART_LIMIT: u64 = 4 << 30;

/// Whether the sizes in an Arrow file can be true. The library reserves as much
/// memory as they say, and the app would end if there is not enough.
fn sizes_fit(file: &mut (impl Read + Seek), size: u64, stream: bool) -> Option<()> {
    use arrow::ipc;
    fn bytes(file: &mut (impl Read + Seek), at: u64, count: u64, size: u64) -> Option<Vec<u8>> {
        if at.checked_add(count)? > size {
            return None;
        }
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut out = vec![0; count as usize];
        file.read_exact(&mut out).ok()?;
        Some(out)
    }
    let number = |b: &[u8]| Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?));
    let footer = if stream {
        Vec::new()
    } else {
        let tail = size.checked_sub(10)?;
        let length = number(&bytes(file, tail, 10, size)?)? as u64;
        bytes(file, tail.checked_sub(length)?, length, size)?
    };
    // One message: where what follows it starts, or 0 at the end.
    // `block`: the lengths of its head and body in the list at the end of the file;
    // the library goes by those.
    let mut message = |start: u64, block: Option<(u64, u64)>| -> Option<u64> {
        let at = start;
        let Some(first) = bytes(file, at, 4, size) else { return Some(0) };
        let (length, at) = match number(&first)? {
            u32::MAX => (number(&bytes(file, at + 4, 4, size)?)? as u64, at + 8),
            n => (n as u64, at + 4),
        };
        if length == 0 {
            return Some(0);
        }
        let head = bytes(file, at, length, size)?;
        let message = ipc::root_as_message(&head).ok()?;
        let (at, held) = match block {
            Some((head, body)) => (start.checked_add(head)?, body),
            None => (at + length, u64::try_from(message.bodyLength()).ok()?),
        };
        let end = at.checked_add(held).filter(|end| *end <= size)?;
        let batch = message.header_as_record_batch().or_else(|| message.header_as_dictionary_batch()?.data());
        let Some(batch) = batch else { return Some(end) };
        let mut unpacked = 0u64;
        for buffer in batch.buffers().into_iter().flatten() {
            let (offset, length) = (u64::try_from(buffer.offset()).ok()?, u64::try_from(buffer.length()).ok()?);
            offset.checked_add(length).filter(|end| *end <= held)?;
            let mut needs = length;
            if batch.compression().is_some() && length > 0 {
                let stated = i64::from_le_bytes(bytes(file, at + offset, 8, size)?.try_into().ok()?);
                // -1: not packed.
                needs = if stated == -1 { length } else { u64::try_from(stated).ok()? };
            }
            unpacked = unpacked.checked_add(needs).filter(|n| *n <= PART_LIMIT)?;
        }
        // Columns without values take no room, whatever their number of rows.
        let rows = u64::try_from(batch.length()).ok()?;
        (rows <= (unpacked * 8).max(100_000_000)).then_some(end)
    };
    if stream {
        let mut at = 0;
        loop {
            at = message(at, None)?;
            if at == 0 {
                return Some(());
            }
        }
    }
    let footer = ipc::root_as_footer(&footer).ok()?;
    for block in footer.dictionaries().into_iter().flatten().chain(footer.recordBatches().into_iter().flatten()) {
        let (at, head, body) = (u64::try_from(block.offset()).ok()?, u64::try_from(block.metaDataLength()).ok()?, u64::try_from(block.bodyLength()).ok()?);
        // The library would look for a message here as well.
        if message(at, Some((head, body)))? == 0 {
            return None;
        }
    }
    Some(())
}

/// Arrow files, Arrow streams, and both versions of Feather.
pub fn arrow(path: &Path, page: &Page) -> Result<Table, String> {
    use arrow::ipc::reader::{FileReader, StreamReader};
    let fail = |_| damaged(path);
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut start = Vec::new();
    file.by_ref().take(6).read_to_end(&mut start).map_err(|e| e.to_string())?;
    file.rewind().map_err(|e| e.to_string())?;
    if start.starts_with(b"FEA1") {
        let mut data = Vec::new();
        file.take(2 << 30).read_to_end(&mut data).map_err(|e| e.to_string())?;
        let batch = feather(&data).ok_or_else(|| damaged(path))?;
        return batches(&batch.schema(), std::iter::once(Ok(batch.clone())), Some(batch.num_rows() as u64), page);
    }
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let stream = start != b"ARROW1";
    sizes_fit(&mut file, size, stream).ok_or_else(|| damaged(path))?;
    file.rewind().map_err(|e| e.to_string())?;
    let file = std::io::BufReader::new(file);
    if !stream {
        let reader = FileReader::try_new(file, None).map_err(fail)?;
        batches(&reader.schema(), reader.map(|b| b.map_err(fail)), None, page)
    } else {
        if start.len() < 6 {
            return Err(damaged(path));
        }
        let reader = StreamReader::try_new(file, None).map_err(fail)?;
        batches(&reader.schema(), reader.map(|b| b.map_err(fail)), None, page)
    }
}

/// A table of a FlatBuffer: where it is, in its buffer.
#[derive(Clone, Copy)]
struct Flat<'a>(&'a [u8], usize);

impl<'a> Flat<'a> {
    fn int(&self, at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(self.0.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
    }
    fn root(data: &'a [u8]) -> Option<Self> {
        let at = Flat(data, 0).int(0)?;
        Some(Flat(data, at))
    }
    /// Where the value of a field is.
    fn field(&self, n: usize) -> Option<usize> {
        let short = |at: usize| Some(u16::from_le_bytes(self.0.get(at..at + 2)?.try_into().ok()?) as usize);
        let list = (self.1 as i64).checked_sub(self.int(self.1)? as i32 as i64).and_then(|n| usize::try_from(n).ok())?;
        let at = 4 + n * 2;
        let offset = if at < short(list)? { short(list + at)? } else { 0 };
        (offset > 0).then_some(self.1 + offset)
    }
    fn long(&self, n: usize) -> Option<usize> {
        let Some(at) = self.field(n) else { return Some(0) };
        usize::try_from(i64::from_le_bytes(self.0.get(at..at + 8)?.try_into().ok()?)).ok()
    }
    fn byte(&self, n: usize) -> u8 {
        self.field(n).and_then(|at| self.0.get(at)).copied().unwrap_or(0)
    }
    fn follow(&self, at: usize) -> Option<usize> {
        at.checked_add(self.int(at)?)
    }
    fn table(&self, n: usize) -> Option<Self> {
        Some(Flat(self.0, self.follow(self.field(n)?)?))
    }
    fn text(&self, n: usize) -> Option<String> {
        let at = self.follow(self.field(n)?)?;
        let bytes = self.0.get(at + 4..)?.get(..self.int(at)?)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
    fn tables(&self, n: usize) -> Option<Vec<Self>> {
        let at = self.follow(self.field(n)?)?;
        (0..self.int(at)?).map(|i| Some(Flat(self.0, self.follow(at + 4 + i * 4)?))).collect()
    }
}

/// Feather version 1.
fn feather(data: &[u8]) -> Option<RecordBatch> {
    let body = data.strip_suffix(b"FEA1")?;
    let (body, length) = body.split_at(body.len().checked_sub(4)?);
    let length = u32::from_le_bytes(length.try_into().ok()?) as usize;
    let table = Flat::root(body.get(body.len().checked_sub(length)?..)?)?;
    let rows = table.long(1)?;
    let (mut fields, mut arrays) = (Vec::new(), Vec::<ArrayRef>::new());
    let unit = |f: Flat| [TimeUnit::Second, TimeUnit::Millisecond, TimeUnit::Microsecond, TimeUnit::Nanosecond][(f.byte(0) & 3) as usize];
    for column in table.tables(2)? {
        let values = column.table(1)?;
        let about = column.table(3);
        let array = match (column.byte(2), about) {
            (1, Some(about)) => {
                let levels = feather_values(data, about.table(0)?, None)?;
                let codes = feather_values(data, values, None)?;
                let kind = DataType::Dictionary(Box::new(codes.data_type().clone()), Box::new(levels.data_type().clone()));
                let whole = codes.to_data().into_builder().data_type(kind).add_child_data(levels.to_data()).build().ok()?;
                make_array(whole)
            }
            (2, Some(about)) => feather_values(data, values, Some(DataType::Timestamp(unit(about), about.text(1).map(Arc::from))))?,
            (3, Some(about)) => feather_values(data, values, Some(if about.byte(0) == 0 { DataType::Date32 } else { DataType::Date64 }))?,
            (4, Some(about)) => feather_values(data, values, Some(if about.byte(0) < 2 { DataType::Time32(unit(about)) } else { DataType::Time64(unit(about)) }))?,
            _ => feather_values(data, values, None)?,
        };
        fields.push(Field::new(column.text(0)?, array.data_type().clone(), true));
        arrays.push(array);
    }
    if arrays.iter().any(|a| a.len() != rows) {
        return None;
    }
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays).ok()
}

/// `special`: what the numbers stand for.
fn feather_values(file: &[u8], values: Flat, special: Option<DataType>) -> Option<ArrayRef> {
    use DataType::*;
    let stored = [Boolean, Int8, Int16, Int32, Int64, UInt8, UInt16, UInt32, UInt64, Float32, Float64, Utf8, Binary].get(values.byte(0) as usize)?.clone();
    let (from, length, nulls, size) = (values.long(2)?, values.long(3)?, values.long(4)?, values.long(5)?);
    let mut data = file.get(from..from.checked_add(size)?)?;
    let mut take = |n: usize| -> Option<arrow::buffer::Buffer> {
        let part = data.get(..n)?;
        data = &data[n.next_multiple_of(8).min(data.len())..];
        Some(arrow::buffer::Buffer::from(part)) // a copy, aligned
    };
    let valid = if nulls > 0 { Some(take(length.div_ceil(8))?) } else { None };
    let mut builder = arrow::array::ArrayData::builder(special.unwrap_or(stored.clone())).len(length).null_bit_buffer(valid);
    match stored {
        Utf8 | Binary => {
            let offsets = take(length.checked_add(1)?.checked_mul(4)?)?;
            let end = i32::from_le_bytes(offsets[length * 4..][..4].try_into().ok()?);
            builder = builder.add_buffer(offsets).add_buffer(take(usize::try_from(end).ok()?)?);
        }
        Boolean => builder = builder.add_buffer(take(length.div_ceil(8))?),
        other => builder = builder.add_buffer(take(length.checked_mul(other.primitive_width()?)?)?),
    }
    builder.build().ok().map(make_array)
}

// ---- NumPy ----

trait Data: Read + Seek {}
impl<T: Read + Seek> Data for T {}

/// What a value looks like in the file: "<f8".
#[derive(Clone, Debug)]
struct Item {
    big: bool,
    kind: char,
    size: usize,
    /// Of dates: "D", "ms", …
    unit: String,
}

impl Item {
    fn of(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let mut first = chars.next()?;
        let big = first == '>';
        if matches!(first, '<' | '>' | '|' | '=') {
            first = chars.next()?;
        }
        let rest = chars.as_str();
        let (size, unit) = rest.split_once('[').unwrap_or((rest, ""));
        let size: usize = if size.is_empty() { 1 } else { size.parse().ok()? };
        Some(Item { big, kind: first, size: if first == 'U' { size.checked_mul(4)? } else if first == 'O' { 8 } else { size }, unit: unit.trim_end_matches(']').to_string() })
    }

    fn title(&self) -> String {
        let bits = self.size * 8;
        match self.kind {
            'b' if self.size == 1 => "BOOL".into(),
            '?' => "BOOL".into(),
            'i' => format!("INT{bits}"),
            'u' => format!("UINT{bits}"),
            'f' => format!("FLOAT{bits}"),
            'c' => format!("COMPLEX{bits}"),
            'U' => "TEXT".into(),
            'S' | 'a' => "BYTES".into(),
            'M' => "DATE".into(),
            'm' => "DURATION".into(),
            'O' => "PYTHON OBJECT".into(),
            _ => "RAW".into(),
        }
    }

    fn text(&self, bytes: &[u8]) -> Option<String> {
        let number = |b: &[u8]| {
            let join = |n: u64, b: &u8| (n << 8) | *b as u64;
            if self.big { b.iter().fold(0, join) } else { b.iter().rev().fold(0, join) }
        };
        let signed = |b: &[u8]| {
            let unused = 64 - b.len() as u32 * 8;
            ((number(b) << unused) as i64) >> unused
        };
        let float = |b: &[u8]| match b.len() {
            2 => half(number(b) as u16).to_string(),
            4 => f32::from_bits(number(b) as u32).to_string(),
            _ => f64::from_bits(number(b)).to_string(),
        };
        Some(match (self.kind, self.size) {
            ('b' | '?', 1) => if bytes[0] == 0 { "false" } else { "true" }.into(),
            ('i', 1 | 2 | 4 | 8) => signed(bytes).to_string(),
            ('u', 1 | 2 | 4 | 8) => number(bytes).to_string(),
            ('f', 2 | 4 | 8) => float(bytes),
            ('c', 8 | 16) => {
                let (re, im) = bytes.split_at(self.size / 2);
                let im = float(im);
                format!("{}{}{im}i", float(re), if im.starts_with('-') { "" } else { "+" })
            }
            ('U', _) => bytes.chunks_exact(4).map(|c| char::from_u32(number(c) as u32).unwrap_or('\u{fffd}')).collect::<String>().trim_end_matches('\0').to_string(),
            ('S' | 'a', _) => String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string(),
            ('M' | 'm', 8) => {
                let n = signed(bytes);
                if n == i64::MIN {
                    return None; // "not a time"
                }
                self.time(n)
            }
            ('O', _) => "[Python object]".into(), // needs running code to read
            _ => format!("[{} bytes]", bytes.len()),
        })
    }

    fn time(&self, n: i64) -> String {
        let digits = self.unit.bytes().take_while(u8::is_ascii_digit).count();
        let (times, unit) = self.unit.split_at(digits);
        let n = n.saturating_mul(times.parse().unwrap_or(1));
        if self.kind == 'm' {
            return format!("{n} {unit}");
        }
        let months = match unit {
            "Y" => Some(n.saturating_mul(12)),
            "M" => Some(n),
            _ => None,
        };
        if let Some(months) = months {
            let (year, month) = (1970 + months.div_euclid(12), months.rem_euclid(12) + 1);
            return if unit == "Y" { year.to_string() } else { format!("{year}-{month:02}") };
        }
        let (many, per_second) = match unit {
            "W" => (604_800, 1),
            "D" => (86_400, 1),
            "h" => (3600, 1),
            "m" => (60, 1),
            "ms" => (1, 1000),
            "us" => (1, 1_000_000),
            "ns" => (1, 1_000_000_000),
            _ => (1, 1),
        };
        let seconds = n.div_euclid(per_second).saturating_mul(many);
        let time = chrono::DateTime::from_timestamp(seconds, (n.rem_euclid(per_second) * (1_000_000_000 / per_second)) as u32);
        time.map_or("[invalid date]".into(), |t| t.format(if matches!(unit, "D" | "W") { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M:%S%.f" }).to_string())
    }
}

fn half(n: u16) -> f32 {
    let (sign, power, rest) = (if n >> 15 == 1 { -1.0 } else { 1.0 }, (n >> 10 & 31) as i32, (n & 1023) as f32);
    sign * match power {
        0 => rest * 2f32.powi(-24),
        31 => if rest == 0.0 { f32::INFINITY } else { f32::NAN },
        _ => (1.0 + rest / 1024.0) * 2f32.powi(power - 15),
    }
}

/// The values that NumPy writes in its headers, as Python does.
#[derive(Debug, Clone, PartialEq)]
enum Literal {
    Text(String),
    Number(usize),
    Bool(bool),
    List(Vec<Literal>),
    Map(Vec<(Literal, Literal)>),
}

fn literal(text: &mut &str, depth: usize) -> Option<Literal> {
    let skip = |text: &mut &str| *text = text.trim_start();
    skip(text);
    let first = text.chars().next().filter(|_| depth < 20)?;
    match first {
        '\'' | '"' => {
            let (word, rest) = text[1..].split_once(first)?;
            *text = rest;
            Some(Literal::Text(word.to_string()))
        }
        '(' | '[' | '{' => {
            let end = match first { '(' => ')', '[' => ']', _ => '}' };
            *text = &text[1..];
            let (mut list, mut map) = (Vec::new(), Vec::new());
            loop {
                skip(text);
                if let Some(rest) = text.strip_prefix(end) {
                    *text = rest;
                    return Some(if first == '{' { Literal::Map(map) } else { Literal::List(list) });
                }
                let value = literal(text, depth + 1)?;
                skip(text);
                if first == '{' {
                    *text = text.strip_prefix(':')?;
                    map.push((value, literal(text, depth + 1)?));
                    skip(text);
                } else {
                    list.push(value);
                }
                if let Some(rest) = text.strip_prefix(',') {
                    *text = rest;
                } else if !text.starts_with(end) {
                    return None;
                }
            }
        }
        _ => {
            let end = text.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(text.len());
            let (word, rest) = text.split_at(end);
            *text = rest.strip_prefix('L').unwrap_or(rest);
            match word {
                "True" => Some(Literal::Bool(true)),
                "False" => Some(Literal::Bool(false)),
                _ => word.trim_end_matches('L').parse().ok().map(Literal::Number),
            }
        }
    }
}

struct Array1 {
    /// Name, type and place of each field; one without name for plain arrays.
    fields: Vec<(String, Item, usize)>,
    size: usize,
    shape: Vec<usize>,
    fortran: bool,
    start: u64,
}

fn fields_of(descr: &Literal) -> Option<(Vec<(String, Item, usize)>, usize)> {
    match descr {
        Literal::Text(t) => {
            let item = Item::of(t)?;
            let size = item.size;
            Some((vec![(String::new(), item, 0)], size))
        }
        Literal::List(list) => {
            let (mut out, mut at) = (Vec::new(), 0usize);
            for field in list {
                let Literal::List(parts) = field else { return None };
                // A name can have a title: ('title', 'name').
                let name = match parts.first()? {
                    Literal::Text(n) => n.clone(),
                    Literal::List(both) => both.iter().filter_map(|n| if let Literal::Text(n) = n { Some(n.clone()) } else { None }).next_back()?,
                    _ => return None,
                };
                let count = match parts.get(2) {
                    None => None,
                    Some(Literal::Number(n)) => Some(*n),
                    Some(Literal::List(shape)) => Some(shape.iter().try_fold(1usize, |n, s| if let Literal::Number(s) = s { n.checked_mul(*s) } else { None })?),
                    _ => return None,
                };
                let (inner, size) = fields_of(parts.get(1)?)?;
                for i in 0..count.unwrap_or(1).min(MAX_COLUMNS) {
                    for (sub, item, offset) in &inner {
                        let mut full = name.clone();
                        if count.is_some() {
                            full += &format!("[{i}]");
                        }
                        if !sub.is_empty() {
                            full += &format!(".{sub}");
                        }
                        out.push((full, item.clone(), at + i * size + offset));
                    }
                }
                at = at.checked_add(size.checked_mul(count.unwrap_or(1))?)?;
            }
            out.retain(|f| !(f.0.is_empty() && f.1.kind == 'V')); // padding
            Some((out, at))
        }
        _ => None,
    }
}

fn npy_head(data: &mut dyn Data) -> Option<Array1> {
    let mut start = [0; 8];
    data.read_exact(&mut start).ok()?;
    if &start[..6] != b"\x93NUMPY" {
        return None;
    }
    let wide = start[6] > 1;
    let mut length = [0; 4];
    data.read_exact(&mut length[..if wide { 4 } else { 2 }]).ok()?;
    let length = u32::from_le_bytes(length) as u64;
    let mut head = Vec::new();
    data.take(length.min(10 << 20)).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head).into_owned();
    let Literal::Map(map) = literal(&mut &*head, 0)? else { return None };
    let get = |name: &str| map.iter().find(|(k, _)| matches!(k, Literal::Text(k) if k == name)).map(|(_, v)| v);
    let Literal::List(shape) = get("shape")? else { return None };
    let shape = shape.iter().map(|n| if let Literal::Number(n) = n { Some(*n) } else { None }).collect::<Option<Vec<_>>>()?;
    let (fields, size) = fields_of(get("descr")?)?;
    Some(Array1 { fields, size, shape, fortran: get("fortran_order") == Some(&Literal::Bool(true)), start: 8 + if wide { 4 } else { 2 } + length })
}

/// Rows are along the first dimension. Of arrays with more than two, all but
/// the last are numbered in the first column.
fn npy(data: &mut dyn Data, page: &Page) -> Option<Table> {
    let a = npy_head(data)?;
    let end = data.seek(SeekFrom::End(0)).ok()?;
    let count = a.shape.iter().try_fold(1usize, |n, s| n.checked_mul(*s))?;
    if a.fields.is_empty() || a.fields.iter().any(|f| f.1.kind != 'O' && f.2 + f.1.size > a.size) {
        return None;
    }
    // Objects are saved in another way, which needs code to be run.
    let objects = a.fields.iter().any(|f| f.1.kind == 'O');
    if !objects && a.start.checked_add(count.checked_mul(a.size)? as u64)? > end {
        return None;
    }
    let named = !a.fields[0].0.is_empty() || a.fields.len() > 1;
    let many = a.shape.len() > 1 && !named;
    let width = if many { *a.shape.last()? } else { 1 };
    let rows = count / width.max(1);
    let leading = if many { &a.shape[..a.shape.len() - 1] } else { &a.shape[..] };
    let numbered = leading.len() > 1;
    let mut columns = Vec::new();
    if numbered {
        columns.push(Column { name: "index".into(), kind: String::new() });
    }
    let shown = width.min(MAX_COLUMNS);
    if many {
        columns.extend((0..shown).map(|i| Column { name: i.to_string(), kind: a.fields[0].1.title() }));
    } else {
        columns.extend(a.fields.iter().take(MAX_COLUMNS).map(|(name, item, _)| Column { name: if name.is_empty() { "value".into() } else { name.clone() }, kind: item.title() }));
    }
    let mut out = Collect::new(page);
    for row in 0..rows {
        out.add(row as u64 + 1, || {
            let mut index = Vec::new();
            let mut rest = row;
            for n in leading.iter().rev() {
                index.push(rest % n);
                rest /= n;
            }
            index.reverse();
            let mut cells = Vec::new();
            if numbered {
                cells.push(Some(index.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")));
            }
            let mut item = |place: usize| -> Vec<u8> {
                let mut bytes = vec![0; a.size];
                let ok = !objects && data.seek(SeekFrom::Start(a.start + (place * a.size) as u64)).is_ok() && data.read_exact(&mut bytes).is_ok();
                if ok || objects { bytes } else { Vec::new() }
            };
            let text = |f: &(String, Item, usize), bytes: &[u8]| if f.1.kind == 'O' { Some("[Python object]".into()) } else { bytes.get(f.2..f.2 + f.1.size).map_or(Some("[unreadable]".into()), |b| f.1.text(b)) };
            // In Fortran's order, the first index moves fastest.
            let place = |index: &[usize], last: usize| {
                if !a.fortran {
                    return row * width + last;
                }
                let (mut at, mut step) = (0, 1);
                for (i, n) in index.iter().chain(many.then_some(&last)).zip(&a.shape) {
                    at += i * step;
                    step *= n;
                }
                at
            };
            if many {
                cells.extend((0..shown).map(|i| text(&a.fields[0], &item(place(&index, i)))));
            } else {
                let bytes = item(place(&index, 0));
                cells.extend(a.fields.iter().take(MAX_COLUMNS).map(|f| text(f, &bytes)));
            }
            cells
        });
        if page.filter.is_empty() && out.rows.len() as u64 >= page.limit {
            out.seen = rows as u64;
            break;
        }
    }
    Some(Table { sheets: Vec::new(), sheet: 0, columns, rows: out.rows, total: out.seen })
}

pub fn numpy(path: &Path, page: &Page) -> Result<Table, String> {
    let fail = || damaged(path);
    let mut file = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut start = [0; 2];
    file.read_exact(&mut start).map_err(|_| fail())?;
    file.rewind().map_err(|e| e.to_string())?;
    if &start != b"PK" {
        return npy(&mut file, page).ok_or_else(fail);
    }
    let mut archive = zip::ZipArchive::new(file).map_err(|_| fail())?;
    let sheets: Vec<String> = archive.file_names().filter(|n| n.ends_with(".npy")).map(String::from).collect();
    let sheet = page.sheet.min(sheets.len().saturating_sub(1));
    let mut data = Vec::new();
    archive.by_name(sheets.get(sheet).ok_or_else(fail)?).map_err(|_| fail())?.take(1 << 30).read_to_end(&mut data).map_err(|_| fail())?;
    let table = npy(&mut Cursor::new(data), page).ok_or_else(fail)?;
    Ok(Table { sheets: sheets.iter().map(|n| n.trim_end_matches(".npy").to_string()).collect(), sheet, ..table })
}

// ---- Hadoop sequence files ----

struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.0.get(..n)?;
        self.0 = &self.0[n..];
        Some(part)
    }
    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    /// Hadoop's numbers of variable length.
    fn vint(&mut self) -> Option<i64> {
        let first = self.take(1)?[0] as i8;
        if first >= -112 {
            return Some(first as i64);
        }
        let (count, negative) = if first < -120 { (-(first as i32) - 120, true) } else { (-(first as i32) - 112, false) };
        let n = self.take(count as usize)?.iter().fold(0i64, |n, b| (n << 8) | *b as i64);
        Some(if negative { !n } else { n })
    }
    fn text(&mut self) -> Option<String> {
        let n = usize::try_from(self.vint()?).ok()?;
        self.take(n).map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

fn writable(class: &str, bytes: &[u8]) -> Option<String> {
    let mut b = Bytes(bytes);
    let read = |b: &mut Bytes| -> Option<String> {
        Some(match class.rsplit('.').next()? {
            "Text" => b.text()?,
            "IntWritable" => b.int()?.to_string(),
            "LongWritable" => i64::from_be_bytes(b.take(8)?.try_into().ok()?).to_string(),
            "VIntWritable" | "VLongWritable" => b.vint()?.to_string(),
            "FloatWritable" => f32::from_be_bytes(b.take(4)?.try_into().ok()?).to_string(),
            "DoubleWritable" => f64::from_be_bytes(b.take(8)?.try_into().ok()?).to_string(),
            "BooleanWritable" => (b.take(1)?[0] != 0).to_string(),
            _ => return None,
        })
    };
    match class.rsplit('.').next() {
        Some("NullWritable") => None,
        Some("BytesWritable") => Some(format!("[{} bytes]", bytes.len().saturating_sub(4))),
        _ => Some(read(&mut b).unwrap_or_else(|| format!("[{} bytes]", bytes.len()))),
    }
}

pub fn sequence(path: &Path, page: &Page) -> Result<Table, String> {
    let mut data = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(1 << 30).read_to_end(&mut data)).map_err(|e| e.to_string())?;
    let mut unknown = String::new();
    sequence_rows(&data, page, &mut unknown).ok_or_else(|| {
        if unknown.is_empty() { damaged(path) } else { format!("This SEQ file is packed with {unknown}, which cannot be read here.") }
    })
}

fn sequence_rows(data: &[u8], page: &Page, unknown: &mut String) -> Option<Table> {
    let mut b = Bytes(data.strip_prefix(b"SEQ")?);
    let version = b.take(1)?[0];
    if version < 5 {
        *unknown = format!("version {version} of the format");
        return None;
    }
    let (key_class, value_class) = (b.text()?, b.text()?);
    let (packed, blocks) = (b.take(1)?[0] != 0, b.take(1)?[0] != 0);
    let codec = if packed { b.text()? } else { String::new() };
    if version >= 6 {
        for _ in 0..b.int()?.checked_mul(2)? {
            b.text()?;
        }
    }
    let sync = b.take(16)?;
    let mut unpack = |bytes: &[u8]| -> Option<Vec<u8>> {
        let mut out = Vec::new();
        const LIMIT: u64 = 256 << 20;
        match codec.rsplit('.').next()? {
            "DefaultCodec" | "DeflateCodec" => flate2::read::ZlibDecoder::new(bytes).take(LIMIT).read_to_end(&mut out).ok()?,
            "GzipCodec" => flate2::read::MultiGzDecoder::new(bytes).take(LIMIT).read_to_end(&mut out).ok()?,
            "BZip2Codec" => bzip2::read::MultiBzDecoder::new(bytes).take(LIMIT).read_to_end(&mut out).ok()?,
            "ZStandardCodec" => zstd::stream::read::Decoder::new(bytes).ok()?.take(LIMIT).read_to_end(&mut out).ok()?,
            other => {
                *unknown = other.to_string();
                return None;
            }
        };
        Some(out)
    };
    let mut out = Collect::new(page);
    let mut number = 0;
    let mut add = |key: &[u8], value: &[u8]| {
        number += 1;
        out.add(number, || vec![writable(&key_class, key), writable(&value_class, value)]);
    };
    while !b.0.is_empty() {
        let length = b.int()?;
        if length == -1 {
            if b.take(16)? != sync {
                return None;
            }
            if blocks && !b.0.is_empty() {
                let count = b.vint()?;
                let mut part = || -> Option<Vec<u8>> {
                    let n = usize::try_from(b.vint()?).ok()?;
                    unpack(b.take(n)?)
                };
                let (key_sizes, keys, value_sizes, values) = (part()?, part()?, part()?, part()?);
                let (mut ks, mut k, mut vs, mut v) = (Bytes(&key_sizes), Bytes(&keys), Bytes(&value_sizes), Bytes(&values));
                for _ in 0..count {
                    let key = k.take(usize::try_from(ks.vint()?).ok()?)?;
                    add(key, v.take(usize::try_from(vs.vint()?).ok()?)?);
                }
            }
            continue;
        }
        let key_length = usize::try_from(b.int()?).ok()?;
        let record = b.take(usize::try_from(length).ok()?)?;
        let (key, value) = (record.get(..key_length)?, record.get(key_length..)?);
        if packed { add(key, &unpack(value)?) } else { add(key, value) }
    }
    let name = |title: &str, class: &str| Column { name: title.into(), kind: class.rsplit('.').next().unwrap_or_default().trim_end_matches("Writable").to_uppercase() };
    Some(Table { sheets: Vec::new(), sheet: 0, columns: vec![name("key", &key_class), name("value", &value_class)], rows: out.rows, total: out.seen })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(t: &Table) -> Vec<Vec<&str>> {
        t.rows.iter().map(|(_, r)| r.iter().map(|c| c.as_deref().unwrap_or("NULL")).collect()).collect()
    }
    const PAGE: Page = Page { sheet: 0, offset: 0, limit: 9, filter: String::new() };
    fn array(head: &str, data: &[u8]) -> Vec<u8> {
        [&b"\x93NUMPY\x01\0"[..], &(head.len() as u16).to_le_bytes(), head.as_bytes(), data].concat()
    }

    #[test]
    fn numpy_arrays_in_both_orders() {
        let data: Vec<u8> = (0..12i16).flat_map(i16::to_be_bytes).collect();
        let t = npy(&mut Cursor::new(array("{'descr': '>i2', 'fortran_order': False, 'shape': (2, 3, 2), }", &data)), &PAGE).unwrap();
        assert_eq!((rows(&t)[4].clone(), t.total), (vec!["1, 1", "8", "9"], 6));
        let t = npy(&mut Cursor::new(array("{'descr': '>i2', 'fortran_order': True, 'shape': (3, 4), }", &data)), &PAGE).unwrap();
        assert_eq!(rows(&t)[1], ["1", "4", "7", "10"]);
        let t = npy(&mut Cursor::new(array("{'descr': [('a', '<f4'), ('b', '|S2', (2,))], 'fortran_order': False, 'shape': (1,), }", b"\0\0\xc0\x3fxyz\0")), &PAGE).unwrap();
        assert_eq!((rows(&t), t.columns[2].name.as_str()), (vec![vec!["1.5", "xy", "z"]], "b[1]"));
        assert!(npy(&mut Cursor::new(array("{'descr': '<f8', 'fortran_order': False, 'shape': (3,), }", b"short")), &PAGE).is_none());
        assert!(npy(&mut Cursor::new(array("{'descr': '<f8', 'fortran_order': False, 'shape': (99999999999, 99999999999), }", b"")), &PAGE).is_none());
    }

    #[test]
    fn dates_and_small_numbers_of_numpy() {
        let of = |t: &str, n: i64| Item::of(t).unwrap().text(&n.to_le_bytes()).unwrap_or("NULL".into());
        assert_eq!([of("<M8[D]", -1), of("<M8[ms]", 1500), of("<M8[M]", 650), of("<m8[s]", 5), of("<M8[ns]", i64::MIN)], ["1969-12-31", "1970-01-01 00:00:01.500", "2024-03", "5 s", "NULL"]);
        assert_eq!([half(0x3e00), half(0xfc00), half(1)], [1.5, f32::NEG_INFINITY, 5.9604645e-8]);
    }

    #[test]
    fn arrow_files_and_streams_page() {
        let batch = RecordBatch::try_from_iter([("n", Arc::new(arrow::array::Int64Array::from(vec![Some(1), None])) as ArrayRef)]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (file, stream) = (dir.path().join("a.arrow"), dir.path().join("a.arrows"));
        let mut w = arrow::ipc::writer::FileWriter::try_new(std::fs::File::create(&file).unwrap(), &batch.schema()).unwrap();
        w.write(&batch).unwrap();
        w.write(&batch).unwrap();
        w.finish().unwrap();
        let mut w = arrow::ipc::writer::StreamWriter::try_new(std::fs::File::create(&stream).unwrap(), &batch.schema()).unwrap();
        w.finish().unwrap();
        let t = arrow(&file, &Page { offset: 2, limit: 1, ..PAGE }).unwrap();
        assert_eq!((rows(&t), t.total, t.rows[0].0), (vec![vec!["1"]], 4, 3));
        let t = arrow(&stream, &PAGE).unwrap();
        assert_eq!((t.columns[0].name.as_str(), t.total), ("n", 0)); // names without rows
        std::fs::write(&stream, "ARRO placeholder text").unwrap();
        assert_eq!(arrow(&stream, &PAGE).unwrap_err(), "This ARROWS file is damaged or incomplete.");
        // A packed part that says it needs an impossible amount of memory.
        let options = arrow::ipc::writer::IpcWriteOptions::default().try_with_compression(Some(arrow::ipc::CompressionType::ZSTD)).unwrap();
        let many = RecordBatch::try_from_iter([("n", Arc::new(arrow::array::Int64Array::from(vec![7; 1000])) as ArrayRef)]).unwrap();
        let mut w = arrow::ipc::writer::StreamWriter::try_new_with_options(Vec::new(), &many.schema(), options).unwrap();
        w.write(&many).unwrap();
        let mut bytes = w.into_inner().unwrap();
        std::fs::write(&stream, &bytes).unwrap();
        assert_eq!(arrow(&stream, &PAGE).unwrap().total, 1000);
        let at = bytes.windows(8).rposition(|b| b == 8000i64.to_le_bytes()).unwrap();
        bytes[at..at + 8].copy_from_slice(&(1i64 << 50).to_le_bytes());
        std::fs::write(&stream, &bytes).unwrap();
        assert_eq!(arrow(&stream, &PAGE).unwrap_err(), "This ARROWS file is damaged or incomplete.");
    }

    #[test]
    fn sequence_files_plain_and_packed() {
        let head = |packed: bool| {
            let mut out = b"SEQ\x06\x19org.apache.hadoop.io.Text\x20org.apache.hadoop.io.IntWritable".to_vec();
            out.extend([packed as u8, 0]);
            if packed { out.extend(b"\x2aorg.apache.hadoop.io.compress.DefaultCodec") }
            out.extend([0; 4]);
            out.extend([7; 16]);
            out
        };
        let record = |value: &[u8]| [&(3 + value.len() as u32).to_be_bytes()[..], &3u32.to_be_bytes(), b"\x02ab", value].concat();
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        std::io::Write::write_all(&mut zlib, &5i32.to_be_bytes()).unwrap();
        let plain = [head(false), record(&(-1i32).to_be_bytes()), vec![255; 4], vec![7; 16], record(&9i32.to_be_bytes())].concat();
        for (data, want) in [(plain, vec![vec!["ab", "-1"], vec!["ab", "9"]]), ([head(true), record(&zlib.finish().unwrap())].concat(), vec![vec!["ab", "5"]])] {
            assert_eq!(rows(&sequence_rows(&data, &PAGE, &mut String::new()).unwrap()), want);
        }
    }
}
