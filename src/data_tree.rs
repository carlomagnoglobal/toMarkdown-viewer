//! Binary data as a tree: CBOR, MessagePack, BSON, Protocol Buffers, Apple's
//! binary property lists, Python pickles and Java objects. The last two can
//! run code when their own languages load them. Here they are only read.

use crate::file_types::extension_of;
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Serialize, Debug, Default, Clone, PartialEq)]
pub struct Node {
    #[serde(rename = "k", skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(rename = "t")]
    pub kind: String,
    #[serde(rename = "v", skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(rename = "c", skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// Entries left out of a very large file.
    #[serde(rename = "m", skip_serializing_if = "is_zero")]
    pub more: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Serialize, Debug)]
pub struct Data {
    pub format: String,
    pub note: String,
    pub warning: String,
    pub root: Node,
}

pub const EXTENSIONS: &[&str] = &["cbor", "msgpack", "mpk", "bson", "pb", "pkl", "pickle"];

const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 100;
const MAX_TEXT: usize = 5000;
const MAX_FILE: u64 = 256 << 20;

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn leaf(kind: &str, value: impl ToString) -> Node {
    Node { kind: kind.to_string(), value: value.to_string(), ..Default::default() }
}
fn text_node(text: &str) -> Node {
    leaf("text", cut(text))
}
fn bytes_node(bytes: &[u8]) -> Node {
    let mut value: String = bytes.iter().take(64).map(|b| format!("{b:02x} ")).collect();
    value.truncate(value.trim_end().len());
    if bytes.len() > 64 {
        value += " …";
    }
    leaf(&format!("{} {}", bytes.len(), if bytes.len() == 1 { "byte" } else { "bytes" }), value)
}
/// Always with a point, so that it does not look like a whole number.
fn float(n: f64) -> String {
    format!("{n:?}")
}
/// Seconds and nanoseconds since 1970.
fn time(seconds: i64, nanos: u32) -> String {
    chrono::DateTime::from_timestamp(seconds, nanos).map_or("[invalid date]".into(), |t| t.format("%Y-%m-%d %H:%M:%S%.f UTC").to_string())
}
/// A whole number of any length, from its bytes with the highest first.
fn big_number(bytes: &[u8], negative: bool) -> String {
    if bytes.len() > 1024 {
        return format!("[number of {} bytes]", bytes.len());
    }
    let mut digits: Vec<u32> = vec![0]; // nine digits in each, lowest first
    for b in bytes {
        let mut carry = *b as u64;
        for d in digits.iter_mut() {
            let n = *d as u64 * 256 + carry;
            *d = (n % 1_000_000_000) as u32;
            carry = n / 1_000_000_000;
        }
        if carry > 0 {
            digits.push(carry as u32);
        }
    }
    let mut out = if negative { "-".to_string() } else { String::new() };
    out += &digits.last().unwrap().to_string();
    out.extend(digits.iter().rev().skip(1).map(|d| format!("{d:09}")));
    out
}
/// The same in two's complement.
fn signed_number(bytes: &[u8]) -> String {
    if bytes.first().is_none_or(|b| *b < 128) {
        return big_number(bytes, false);
    }
    let mut n: Vec<u8> = bytes.iter().map(|b| !b).collect();
    for b in n.iter_mut().rev() {
        let (sum, over) = b.overflowing_add(1);
        *b = sum;
        if !over {
            break;
        }
    }
    big_number(&n, true)
}
fn uuid(bytes: &[u8]) -> String {
    let mut out: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    for at in [20, 16, 12, 8] {
        out.insert(at, '-');
    }
    out
}
/// How a key that is not text looks.
fn key_text(node: &Node) -> String {
    if node.children.is_empty() { cut(&node.value) } else { format!("({})", node.kind) }
}
fn many(n: usize, one: &str, more: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {more}") }
}

/// Reads bytes, and counts the nodes made.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    left: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0, left: MAX_NODES }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }
    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
    /// Highest byte first.
    fn big(&mut self, n: usize) -> Option<u64> {
        Some(self.take(n)?.iter().fold(0, |n, b| (n << 8) | *b as u64))
    }
    fn little(&mut self, n: usize) -> Option<u64> {
        Some(self.take(n)?.iter().rev().fold(0, |n, b| (n << 8) | *b as u64))
    }
    fn line(&mut self) -> Option<&'a str> {
        let end = self.data.get(self.at..)?.iter().position(|b| *b == b'\n')?;
        let line = std::str::from_utf8(self.take(end)?).ok()?;
        self.at += 1;
        Some(line)
    }
    fn size(&mut self, n: usize) -> Option<usize> {
        self.big(n).and_then(|n| usize::try_from(n).ok())
    }
    /// Adds a node, unless there are too many already.
    fn push(&mut self, parent: &mut Node, node: Node) {
        if self.left == 0 {
            parent.more += 1;
        } else {
            self.left -= 1;
            parent.children.push(node);
        }
    }
    /// Reads a list or map with `count` entries, or until `end` is true.
    fn collection(&mut self, kind: &str, map: bool, count: Option<usize>, mut item: impl FnMut(&mut Self) -> Option<Node>, end: impl Fn(&mut Self) -> bool) -> Option<Node> {
        let mut out = Node::default();
        let mut seen = 0;
        while count.map_or_else(|| !end(self), |n| seen < n) {
            let key = if map { Some(item(self)?) } else { None };
            let mut value = item(self)?;
            if let Some(key) = key {
                value.key = key_text(&key);
            }
            self.push(&mut out, value);
            seen += 1;
        }
        out.kind = format!("{kind}, {}", if map { many(seen, "entry", "entries") } else { many(seen, "item", "items") });
        Some(out)
    }
    /// One value, or several in a row.
    fn stream(&mut self, mut item: impl FnMut(&mut Self) -> Option<Node>) -> Option<Node> {
        let first = item(self)?;
        if self.done() {
            return Some(first);
        }
        let mut out = Node::default();
        let mut seen = 1;
        let is_group = |n: &Node| n.kind.contains(", ");
        let group = is_group(&first);
        self.push(&mut out, first);
        while !self.done() {
            let next = item(self)?;
            // Single numbers after a map are what is read from a damaged file.
            if group && !is_group(&next) {
                return None;
            }
            self.push(&mut out, next);
            seen += 1;
        }
        out.kind = format!("{seen} values in a row");
        Some(out)
    }
}

// ---- CBOR ----

fn half(n: u16) -> f64 {
    let (power, rest) = ((n >> 10 & 31) as i32, (n & 1023) as f64);
    let size = match power {
        0 => rest * 2f64.powi(-24),
        31 => if rest == 0.0 { f64::INFINITY } else { f64::NAN },
        _ => (1024.0 + rest) * 2f64.powi(power - 25),
    };
    if n >> 15 == 1 { -size } else { size }
}

fn cbor(r: &mut Reader, depth: usize) -> Option<Node> {
    if depth > MAX_DEPTH {
        return None;
    }
    let head = r.byte()?;
    let (major, info) = (head >> 5, head & 31);
    let endless = info == 31;
    let n = match info {
        0..24 => info as u64,
        24..28 => r.big(1 << (info - 24))?,
        31 if matches!(major, 2..=5) => 0,
        _ => return None,
    };
    let stop = |r: &mut Reader| {
        let end = r.peek() == Some(0xff);
        if end {
            r.at += 1;
        }
        end
    };
    let count = if endless { None } else { Some(usize::try_from(n).ok()?) };
    Some(match major {
        0 => leaf("number", n),
        1 => leaf("number", -1 - n as i128),
        2 | 3 => {
            let mut bytes = Vec::new();
            if endless {
                while !stop(r) {
                    let part = r.byte()?;
                    let size = match part & 31 { n @ 0..24 => n as u64, n @ 24..28 => r.big(1 << (n - 24))?, _ => return None };
                    if part >> 5 != major {
                        return None;
                    }
                    bytes.extend_from_slice(r.take(usize::try_from(size).ok()?)?);
                }
            } else {
                bytes.extend_from_slice(r.take(count?)?);
            }
            if major == 3 { text_node(std::str::from_utf8(&bytes).ok()?) } else { bytes_node(&bytes) }
        }
        4 => r.collection("list", false, count, |r| cbor(r, depth + 1), stop)?,
        5 => r.collection("map", true, count, |r| cbor(r, depth + 1), stop)?,
        6 => {
            let from = r.at;
            let mut inner = cbor(r, depth + 1)?;
            let raw = &r.data[from..r.at];
            let title = match n {
                0 => "date",
                1 => {
                    if let Some((whole, part)) = inner.value.parse::<f64>().ok().map(|s| (s.floor(), s - s.floor())) {
                        inner.value = time(whole as i64, (part * 1e9).round().min(999_999_999.0) as u32);
                    }
                    "date"
                }
                2 | 3 if raw[0] >> 5 == 2 => {
                    let mut b = Reader::new(raw);
                    let info = b.byte()? & 31;
                    if (24..28).contains(&info) {
                        b.take(1 << (info - 24))?;
                    }
                    let mut bytes = b.data[b.at..].to_vec();
                    if n == 3 {
                        // It stands for -1 - n.
                        if let Some(at) = bytes.iter().rposition(|b| *b != 255) {
                            bytes[at] += 1;
                            bytes[at + 1..].fill(0);
                        } else {
                            bytes.fill(0);
                            bytes.insert(0, 1);
                        }
                    }
                    inner.value = big_number(&bytes, n == 3);
                    "large number"
                }
                37 if raw.len() == 17 => {
                    inner.value = uuid(&raw[1..]);
                    "UUID"
                }
                4 => "decimal number",
                24 => "embedded CBOR",
                32 => "web address",
                55799 => return Some(inner), // only says that this is CBOR
                _ => {
                    inner.kind = format!("{}, tag {n}", inner.kind);
                    return Some(inner);
                }
            };
            inner.kind = if inner.children.is_empty() { title.to_string() } else { format!("{title}, {}", inner.kind) };
            inner
        }
        _ => match info {
            20 => leaf("true or false", false),
            21 => leaf("true or false", true),
            22 => leaf("null", "null"),
            23 => leaf("undefined", "undefined"),
            25 => leaf("number", float(half(n as u16))),
            26 => leaf("number", format!("{:?}", f32::from_bits(n as u32))),
            27 => leaf("number", float(f64::from_bits(n))),
            _ => leaf("simple value", n),
        },
    })
}

// ---- MessagePack ----

fn msgpack(r: &mut Reader, depth: usize) -> Option<Node> {
    if depth > MAX_DEPTH {
        return None;
    }
    let head = r.byte()?;
    let list = |r: &mut Reader, map: bool, n: usize| r.collection(if map { "map" } else { "list" }, map, Some(n), |r| msgpack(r, depth + 1), |_| false);
    let text = |r: &mut Reader, n: usize| r.take(n).map(|b| std::str::from_utf8(b).map_or_else(|_| bytes_node(b), text_node)); // old files keep bytes so
    let ext = |r: &mut Reader, n: usize| -> Option<Node> {
        let kind = r.byte()? as i8;
        let bytes = r.take(n)?;
        let mut b = Reader::new(bytes);
        Some(match (kind, n) {
            (-1, 4) => leaf("date", time(b.big(4)? as i64, 0)),
            (-1, 8) => {
                let both = b.big(8)?;
                leaf("date", time((both & ((1 << 34) - 1)) as i64, (both >> 34) as u32))
            }
            (-1, 12) => {
                let nanos = b.big(4)? as u32;
                leaf("date", time(b.big(8)? as i64, nanos))
            }
            _ => {
                let mut node = bytes_node(bytes);
                node.kind = format!("extension {kind}, {}", node.kind);
                node
            }
        })
    };
    Some(match head {
        0..0x80 => leaf("number", head),
        0x80..0x90 => list(r, true, (head & 15) as usize)?,
        0x90..0xa0 => list(r, false, (head & 15) as usize)?,
        0xa0..0xc0 => text(r, (head & 31) as usize)?,
        0xc0 => leaf("null", "null"),
        0xc1 => return None,
        0xc2 => leaf("true or false", false),
        0xc3 => leaf("true or false", true),
        0xc4..=0xc6 => {
            let n = r.size(1 << (head - 0xc4))?;
            bytes_node(r.take(n)?)
        }
        0xc7..=0xc9 => {
            let n = r.size(1 << (head - 0xc7))?;
            ext(r, n)?
        }
        0xca => leaf("number", format!("{:?}", f32::from_bits(r.big(4)? as u32))),
        0xcb => leaf("number", float(f64::from_bits(r.big(8)?))),
        0xcc..=0xcf => leaf("number", r.big(1 << (head - 0xcc))?),
        0xd0..=0xd3 => {
            let size = 1 << (head - 0xd0);
            let unused = 64 - size as u32 * 8;
            leaf("number", ((r.big(size)? << unused) as i64) >> unused)
        }
        0xd4..=0xd8 => ext(r, 1 << (head - 0xd4))?,
        0xd9..=0xdb => {
            let n = r.size(1 << (head - 0xd9))?;
            text(r, n)?
        }
        0xdc | 0xdd => {
            let n = r.size(if head == 0xdc { 2 } else { 4 })?;
            list(r, false, n)?
        }
        0xde | 0xdf => {
            let n = r.size(if head == 0xde { 2 } else { 4 })?;
            list(r, true, n)?
        }
        0xe0.. => leaf("number", head as i8),
    })
}

// ---- BSON ----

fn bson(r: &mut Reader, list: bool, depth: usize) -> Option<Node> {
    if depth > MAX_DEPTH {
        return None;
    }
    let start = r.at;
    let size = r.little(4)? as usize;
    let end = start.checked_add(size).filter(|e| size >= 5 && *e <= r.data.len())?;
    let name = |r: &mut Reader| -> Option<String> {
        let n = r.data.get(r.at..end)?.iter().position(|b| *b == 0)?;
        let text = String::from_utf8_lossy(r.take(n)?).into_owned();
        r.at += 1;
        Some(text)
    };
    let text = |r: &mut Reader| -> Option<String> {
        let n = r.little(4)? as usize;
        let bytes = r.take(n)?;
        Some(String::from_utf8_lossy(bytes.strip_suffix(&[0])?).into_owned())
    };
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut out = Node::default();
    let mut seen = 0;
    loop {
        let kind = r.byte()?;
        if kind == 0 {
            break;
        }
        let key = name(r)?;
        let mut value = match kind {
            0x01 => leaf("number", float(f64::from_bits(r.little(8)?))),
            0x02 => text_node(&text(r)?),
            0x03 => bson(r, false, depth + 1)?,
            0x04 => bson(r, true, depth + 1)?,
            0x05 => {
                let n = r.little(4)? as usize;
                let subtype = r.byte()?;
                let bytes = r.take(n)?;
                if subtype == 4 && n == 16 {
                    leaf("UUID", uuid(bytes))
                } else {
                    bytes_node(bytes)
                }
            }
            0x06 => leaf("undefined", "undefined"),
            0x07 => leaf("object ID", hex(r.take(12)?)),
            0x08 => leaf("true or false", r.byte()? != 0),
            0x09 => {
                let ms = r.little(8)? as i64;
                leaf("date", time(ms.div_euclid(1000), ms.rem_euclid(1000) as u32 * 1_000_000))
            }
            0x0a => leaf("null", "null"),
            0x0b => leaf("search pattern", format!("/{}/{}", name(r)?, name(r)?)),
            0x0c => {
                let to = text(r)?;
                leaf("reference", format!("{to} {}", hex(r.take(12)?)))
            }
            0x0d => leaf("JavaScript code", cut(&text(r)?)),
            0x0e => leaf("symbol", cut(&text(r)?)),
            0x0f => {
                r.take(4)?;
                let code = text(r)?;
                let mut scope = bson(r, false, depth + 1)?;
                scope.kind = "JavaScript code".into();
                scope.value = cut(&code);
                scope
            }
            0x10 => leaf("number", r.little(4)? as i32),
            0x11 => {
                let n = r.little(8)?;
                leaf("timestamp", format!("{} (no. {})", time((n >> 32) as i64, 0), n as u32))
            }
            0x12 => leaf("number", r.little(8)? as i64),
            0x13 => leaf("decimal number", decimal128(r.take(16)?)),
            0x7f => leaf("largest key", ""),
            0xff => leaf("smallest key", ""),
            _ => return None,
        };
        value.key = if list { String::new() } else { key };
        r.push(&mut out, value);
        seen += 1;
    }
    out.kind = if list { format!("list, {}", many(seen, "item", "items")) } else { format!("map, {}", many(seen, "entry", "entries")) };
    (r.at == end).then_some(out)
}

fn decimal128(bytes: &[u8]) -> String {
    let n = u128::from_le_bytes(bytes.try_into().unwrap());
    let sign = if n >> 127 == 1 { "-" } else { "" };
    let top = (n >> 122 & 31) as u32;
    if top == 31 {
        return "NaN".into();
    }
    if top == 30 {
        return format!("{sign}Infinity");
    }
    // Numbers with the other form are too large, and stand for zero.
    let (power, digits) = if top >> 3 == 3 { ((n >> 111 & 0x3fff) as i32, 0) } else { ((n >> 113 & 0x3fff) as i32, n & ((1 << 113) - 1)) };
    shifted(&format!("{sign}{digits}"), 6176 - power)
}

/// A whole number with its point moved `places` to the left.
fn shifted(number: &str, places: i32) -> String {
    let (sign, digits) = number.strip_prefix('-').map_or(("", number), |d| ("-", d));
    if digits.is_empty() || places < 0 || places > 40 {
        return if digits.is_empty() { String::new() } else { format!("{number}E{:+}", -places) };
    }
    let part = places as usize;
    let digits = format!("{digits:0>width$}", width = part + 1);
    let (whole, rest) = digits.split_at(digits.len() - part);
    format!("{sign}{whole}{}{rest}", if part > 0 { "." } else { "" })
}

// ---- Protocol Buffers ----

enum Wire<'a> {
    Number(u64),
    Long(u64),
    Bytes(&'a [u8]),
    Short(u32),
}

fn varint(r: &mut Reader) -> Option<u64> {
    let mut n = 0;
    for shift in (0..70).step_by(7) {
        let b = r.byte()?;
        n |= ((b & 127) as u64).checked_shl(shift)?;
        if b < 128 {
            return Some(n);
        }
    }
    None
}

/// The fields of a message; None if this is no message.
fn wire(bytes: &[u8]) -> Option<Vec<(u64, Wire<'_>)>> {
    let mut r = Reader::new(bytes);
    let mut out = Vec::new();
    while !r.done() {
        let tag = varint(&mut r)?;
        let number = tag >> 3;
        if number == 0 || number > 536_870_911 {
            return None;
        }
        out.push((
            number,
            match tag & 7 {
                0 => Wire::Number(varint(&mut r)?),
                1 => Wire::Long(r.little(8)?),
                2 => {
                    let n = usize::try_from(varint(&mut r)?).ok()?;
                    Wire::Bytes(r.take(n)?)
                }
                5 => Wire::Short(r.little(4)? as u32),
                _ => return None, // groups are long out of use
            },
        ));
    }
    Some(out)
}

struct Field {
    name: String,
    kind: u64,
    /// The full name of its message or enum.
    of: String,
    repeated: bool,
}
#[derive(Default)]
struct Schema {
    messages: Vec<(String, HashMap<u64, Field>)>,
    maps: Vec<String>,
    enums: HashMap<String, HashMap<i64, String>>,
    files: Vec<Node>,
}

const TYPES: [&str; 19] = ["", "double", "float", "int64", "uint64", "int32", "fixed64", "fixed32", "bool", "string", "group", "message", "bytes", "uint32", "enum", "sfixed32", "sfixed64", "sint32", "sint64"];

impl Schema {
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut out = Schema::default();
        for (n, file) in wire(bytes)? {
            let (1, Wire::Bytes(file)) = (n, file) else { return None };
            let fields = wire(file)?;
            let text = |n: u64| fields.iter().find_map(|f| if let (m, Wire::Bytes(b)) = f { (*m == n).then(|| String::from_utf8_lossy(b).into_owned()) } else { None }).unwrap_or_default();
            let package = text(2);
            let prefix = if package.is_empty() { String::new() } else { format!(".{package}") };
            let mut node = Node { key: text(1), kind: if package.is_empty() { "file".into() } else { format!("file, package {package}") }, ..Default::default() };
            for (n, value) in &fields {
                match (n, value) {
                    (4, Wire::Bytes(b)) => node.children.push(out.message(b, &prefix, 0)?),
                    (5, Wire::Bytes(b)) => node.children.push(out.enumeration(b, &prefix)?),
                    _ => {}
                }
            }
            if node.key.is_empty() {
                return None;
            }
            out.files.push(node);
        }
        (!out.files.is_empty()).then_some(out)
    }

    fn message(&mut self, bytes: &[u8], prefix: &str, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let parts = wire(bytes)?;
        let name = parts.iter().find_map(|p| if let (1, Wire::Bytes(b)) = p { Some(String::from_utf8_lossy(b).into_owned()) } else { None })?;
        let full = format!("{prefix}.{name}");
        let mut node = Node { key: name, kind: "message".into(), ..Default::default() };
        let mut fields = HashMap::new();
        let mut nested = Vec::new();
        for (n, value) in &parts {
            let Wire::Bytes(b) = value else { continue };
            match n {
                2 => {
                    let mut field = Field { name: String::new(), kind: 0, of: String::new(), repeated: false };
                    let mut number = 0;
                    for (n, value) in wire(b)? {
                        match (n, value) {
                            (1, Wire::Bytes(b)) => field.name = String::from_utf8_lossy(b).into_owned(),
                            (3, Wire::Number(v)) => number = v,
                            (4, Wire::Number(v)) => field.repeated = v == 3,
                            (5, Wire::Number(v)) => field.kind = v,
                            (6, Wire::Bytes(b)) => field.of = String::from_utf8_lossy(b).into_owned(),
                            _ => {}
                        }
                    }
                    let kind = if field.of.is_empty() { TYPES.get(field.kind as usize).copied().unwrap_or("?") } else { field.of.trim_start_matches('.') };
                    node.children.push(Node { key: field.name.clone(), kind: format!("{}{kind}", if field.repeated { "repeated " } else { "" }), value: format!("= {number}"), ..Default::default() });
                    fields.insert(number, field);
                }
                3 => nested.push(self.message(b, &full, depth + 1)?),
                4 => nested.push(self.enumeration(b, &full)?),
                7 if wire(b)?.iter().any(|o| matches!(o, (7, Wire::Number(1)))) => self.maps.push(full.clone()),
                _ => {}
            }
        }
        node.children.extend(nested);
        self.messages.push((full, fields));
        Some(node)
    }

    fn enumeration(&mut self, bytes: &[u8], prefix: &str) -> Option<Node> {
        let mut node = Node { kind: "enum".into(), ..Default::default() };
        let mut names = HashMap::new();
        for (n, value) in wire(bytes)? {
            match (n, value) {
                (1, Wire::Bytes(b)) => node.key = String::from_utf8_lossy(b).into_owned(),
                (2, Wire::Bytes(b)) => {
                    let (mut name, mut number) = (String::new(), 0);
                    for (n, value) in wire(b)? {
                        match (n, value) {
                            (1, Wire::Bytes(b)) => name = String::from_utf8_lossy(b).into_owned(),
                            (2, Wire::Number(v)) => number = v as i64,
                            _ => {}
                        }
                    }
                    node.children.push(Node { key: name.clone(), kind: "value".into(), value: format!("= {number}"), ..Default::default() });
                    names.insert(number, name);
                }
                _ => {}
            }
        }
        self.enums.insert(format!("{prefix}.{}", node.key), names);
        Some(node)
    }

    /// A message with the names of its fields. None if it does not fit.
    fn decode(&self, r: &mut Reader, bytes: &[u8], name: &str, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (_, fields) = self.messages.iter().find(|m| m.0 == name)?;
        let mut out = Node { kind: name.trim_start_matches('.').to_string(), ..Default::default() };
        let mut lists: Vec<(u64, Node, usize)> = Vec::new(); // where repeated fields go
        for (n, value) in wire(bytes)? {
            let field = fields.get(&n)?;
            let mut values = Vec::new();
            match (field.kind, value) {
                (9, Wire::Bytes(b)) => values.push(text_node(std::str::from_utf8(b).ok()?)),
                (12, Wire::Bytes(b)) => values.push(bytes_node(b)),
                (11, Wire::Bytes(b)) => values.push(self.decode(r, b, &field.of, depth + 1)?),
                // Several numbers can be packed together.
                (_, Wire::Bytes(b)) if field.repeated => {
                    let mut p = Reader::new(b);
                    while !p.done() {
                        let value = match field.kind {
                            1 | 6 | 16 => Wire::Long(p.little(8)?),
                            2 | 7 | 15 => Wire::Short(p.little(4)? as u32),
                            _ => Wire::Number(varint(&mut p)?),
                        };
                        values.push(self.number(field, value)?);
                    }
                }
                (_, value) => values.push(self.number(field, value)?),
            }
            if !field.repeated {
                let mut node = values.pop()?;
                node.key = field.name.clone();
                r.push(&mut out, node);
                continue;
            }
            let at = lists.iter().position(|l| l.0 == n).unwrap_or_else(|| {
                lists.push((n, Node { key: field.name.clone(), ..Default::default() }, out.children.len()));
                lists.len() - 1
            });
            for mut node in values {
                if self.maps.contains(&field.of) {
                    let part = |name: &str| node.children.iter().find(|c| c.key == name).cloned();
                    let key = part("key").map(|k| k.value).unwrap_or_default();
                    node = part("value").unwrap_or_default();
                    node.key = key;
                }
                r.push(&mut lists[at].1, node);
            }
        }
        for (n, mut node, at) in lists.into_iter().rev() {
            let count = node.children.len() + node.more as usize;
            node.kind = if self.maps.contains(&fields[&n].of) { format!("map, {}", many(count, "entry", "entries")) } else { format!("list, {}", many(count, "item", "items")) };
            out.children.insert(at.min(out.children.len()), node);
        }
        Some(out)
    }

    fn number(&self, field: &Field, value: Wire) -> Option<Node> {
        let title = TYPES.get(field.kind as usize)?;
        let zigzag = |n: u64| (n >> 1) as i64 ^ -((n & 1) as i64);
        Some(match (field.kind, value) {
            (1, Wire::Long(n)) => leaf(title, float(f64::from_bits(n))),
            (2, Wire::Short(n)) => leaf(title, format!("{:?}", f32::from_bits(n))),
            (3, Wire::Number(n)) => leaf(title, n as i64),
            (5, Wire::Number(n)) => leaf(title, n as i32),
            (4, Wire::Number(n)) => leaf(title, n),
            (13, Wire::Number(n)) => leaf(title, n as u32),
            (6, Wire::Long(n)) => leaf(title, n),
            (16, Wire::Long(n)) => leaf(title, n as i64),
            (7, Wire::Short(n)) => leaf(title, n),
            (15, Wire::Short(n)) => leaf(title, n as i32),
            (8, Wire::Number(n)) => leaf(title, n != 0),
            (17 | 18, Wire::Number(n)) => leaf(title, zigzag(n)),
            (14, Wire::Number(n)) => {
                let name = self.enums.get(&field.of).and_then(|e| e.get(&(n as i64)));
                leaf("enum", name.map_or(n.to_string(), |name| format!("{name} ({n})")))
            }
            _ => return None,
        })
    }
}

fn is_plain_text(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok().filter(|t| !t.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
}

/// Without a schema, there are only numbers, and types must be guessed.
fn unnamed(r: &mut Reader, bytes: &[u8], depth: usize) -> Option<Node> {
    let mut out = Node::default();
    let fields = wire(bytes)?;
    out.kind = format!("message, {}", many(fields.len(), "field", "fields"));
    for (n, value) in fields {
        let mut node = match value {
            Wire::Number(n) => leaf("number", if n > i64::MAX as u64 { (n as i64).to_string() } else { n.to_string() }),
            Wire::Long(n) => leaf("64 bits", format!("{} or {n}", float(f64::from_bits(n)))),
            Wire::Short(n) => leaf("32 bits", format!("{:?} or {n}", f32::from_bits(n))),
            Wire::Bytes(b) => match is_plain_text(b) {
                Some(text) => text_node(text),
                None => Some(b).filter(|_| depth < MAX_DEPTH).and_then(|b| unnamed(r, b, depth + 1)).unwrap_or_else(|| bytes_node(b)),
            },
        };
        node.key = format!("field {n}");
        r.push(&mut out, node);
    }
    Some(out)
}

/// Messages with their length before each.
fn delimited(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let mut r = Reader::new(bytes);
    let mut out = Vec::new();
    while !r.done() {
        let n = usize::try_from(varint(&mut r)?).ok()?;
        out.push(r.take(n)?);
    }
    (!out.is_empty()).then_some(out)
}

fn protobuf(path: &Path, bytes: &[u8]) -> Option<(Node, String)> {
    let list = |r: &mut Reader, items: Vec<Node>| {
        let mut out = Node { kind: format!("{}, each with its length before it", many(items.len(), "message", "messages")), ..Default::default() };
        items.into_iter().for_each(|n| r.push(&mut out, n));
        out
    };
    // Compiled schemas in the same folder.
    let mut schemas: Vec<_> = std::fs::read_dir(path.parent()?).ok()?.flatten().map(|e| e.path()).filter(|p| matches!(extension_of(p).as_str(), "desc" | "protoset")).collect();
    schemas.sort();
    let parts = delimited(bytes);
    for file in schemas.iter().take(20) {
        if std::fs::metadata(file).is_ok_and(|m| m.len() > 16 << 20) {
            continue;
        }
        let Some(schema) = std::fs::read(file).ok().and_then(|b| Schema::read(&b)) else { continue };
        let note = format!("The names come from {}, a schema in the same folder that fits.", file.file_name()?.to_string_lossy());
        // Of the messages that fit, the one with the most in it: small ones fit by chance.
        let size = |n: &Node| fn_count(n);
        let whole = schema.messages.iter().filter(|_| !bytes.is_empty()).filter_map(|m| schema.decode(&mut Reader::new(bytes), bytes, &m.0, 0)).max_by_key(size);
        if let Some(node) = whole {
            return Some((node, note));
        }
        let each = parts.as_ref().and_then(|parts| {
            let fits = |m: &(String, HashMap<u64, Field>)| {
                let mut r = Reader::new(bytes);
                let items = parts.iter().map(|p| schema.decode(&mut r, p, &m.0, 0)).collect::<Option<Vec<_>>>()?;
                Some(list(&mut r, items))
            };
            schema.messages.iter().filter_map(fits).max_by_key(size)
        });
        if let Some(node) = each {
            return Some((node, note));
        }
    }
    let note = "Without its schema, the names of the fields are not known. A compiled schema (.desc) in the same folder is used if it fits.".to_string();
    let mut r = Reader::new(bytes);
    if let Some(node) = unnamed(&mut r, bytes, 0) {
        return Some((node, note));
    }
    let mut r = Reader::new(bytes);
    let items = parts?.iter().map(|p| unnamed(&mut r, p, 1)).collect::<Option<Vec<_>>>()?;
    Some((list(&mut r, items), note))
}

fn fn_count(node: &Node) -> usize {
    1 + node.children.iter().map(fn_count).sum::<usize>()
}

// ---- Property lists ----

fn plist_node(r: &mut Reader, value: &plist::Value, depth: usize) -> Option<Node> {
    use plist::Value::*;
    if depth > MAX_DEPTH {
        return None;
    }
    Some(match value {
        Array(list) => {
            let mut out = Node { kind: format!("list, {}", many(list.len(), "item", "items")), ..Default::default() };
            for v in list {
                let node = plist_node(r, v, depth + 1)?;
                r.push(&mut out, node);
            }
            out
        }
        Dictionary(map) => {
            let mut out = Node { kind: format!("map, {}", many(map.len(), "entry", "entries")), ..Default::default() };
            for (key, v) in map {
                let mut node = plist_node(r, v, depth + 1)?;
                node.key = key.clone();
                r.push(&mut out, node);
            }
            out
        }
        Boolean(b) => leaf("true or false", b),
        Data(bytes) => bytes_node(bytes),
        Date(d) => {
            let since = std::time::SystemTime::from(*d).duration_since(std::time::UNIX_EPOCH);
            leaf("date", since.map_or_else(|e| time(-(e.duration().as_secs() as i64), 0), |t| time(t.as_secs() as i64, t.subsec_nanos())))
        }
        Real(n) => leaf("number", float(*n)),
        Integer(n) => leaf("number", n),
        String(s) => text_node(s),
        Uid(n) => leaf("reference", n.get()),
        _ => leaf("unknown", ""),
    })
}

// ---- Objects that refer to each other: pickles and Java ----

#[derive(Default)]
struct Item {
    kind: String,
    value: String,
    children: Vec<(String, usize)>,
    /// Ends in "s" or not: "item", "entry"; empty for no count.
    counts: &'static str,
}
#[derive(Default)]
struct Objects(Vec<Item>);

impl Objects {
    fn add(&mut self, node: Node) -> usize {
        self.0.push(Item { kind: node.kind, value: node.value, ..Default::default() });
        self.0.len() - 1
    }
    fn group(&mut self, kind: &str, counts: &'static str, children: Vec<(String, usize)>) -> usize {
        self.0.push(Item { kind: kind.into(), value: String::new(), children, counts });
        self.0.len() - 1
    }
    fn key(&self, id: usize) -> String {
        let item = &self.0[id];
        if item.children.is_empty() {
            return cut(&item.value);
        }
        // Tuples are common as keys.
        let parts: Vec<_> = item.children.iter().take(4).map(|(_, c)| if self.0[*c].children.is_empty() { self.0[*c].value.chars().take(100).collect() } else { "…".to_string() }).collect();
        format!("({}{})", parts.join(", "), if item.children.len() > 4 { ", …" } else { "" })
    }
    /// `path`: the objects around this one, which it may lead back to.
    fn tree(&self, id: usize, path: &mut Vec<usize>, left: &mut usize) -> Node {
        let item = &self.0[id];
        let mut out = Node { kind: item.kind.clone(), value: item.value.clone(), ..Default::default() };
        if item.counts == "item" {
            out.kind += &format!(", {}", many(item.children.len(), "item", "items"));
        } else if item.counts == "entry" {
            out.kind += &format!(", {}", many(item.children.len(), "entry", "entries"));
        }
        if path.contains(&id) {
            out.value = "(contains itself)".into();
            return out;
        }
        if path.len() > MAX_DEPTH {
            out.value = "(too deep to show)".into();
            return out;
        }
        path.push(id);
        for (i, (key, child)) in item.children.iter().enumerate() {
            if *left == 0 {
                out.more = (item.children.len() - i) as u64;
                break;
            }
            *left -= 1;
            let mut node = self.tree(*child, path, left);
            node.key = key.clone();
            out.children.push(node);
        }
        path.pop();
        out
    }
}

/// Follows the instructions of a pickle, without calling anything: where they
/// ask for a class or function, only its name is kept.
struct Pickle<'a> {
    r: Reader<'a>,
    objects: Objects,
    stack: Vec<usize>,
    marks: Vec<usize>,
    memo: HashMap<u64, usize>,
    names: Vec<String>,
}

impl Pickle<'_> {
    fn put(&mut self, node: Node) {
        let id = self.objects.add(node);
        self.stack.push(id);
    }
    fn since_mark(&mut self) -> Option<Vec<usize>> {
        let mark = self.marks.pop()?;
        (mark <= self.stack.len()).then(|| self.stack.split_off(mark))
    }
    fn list(&mut self, kind: &str, items: Vec<usize>) {
        let id = self.objects.group(kind, "item", items.into_iter().map(|i| (String::new(), i)).collect());
        self.stack.push(id);
    }
    fn entries(&self, items: &[usize]) -> Vec<(String, usize)> {
        items.chunks_exact(2).map(|p| (self.objects.key(p[0]), p[1])).collect()
    }
    fn global(&mut self, module: &str, name: &str) {
        let full = format!("{module}.{name}");
        if !self.names.contains(&full) && self.names.len() < 50 {
            self.names.push(full.clone());
        }
        self.put(leaf("class or function", full));
    }
    /// What calling `what` with `args` would make.
    fn made(&mut self, what: usize, args: usize) {
        let name = self.objects.0[what].value.clone();
        let args = std::mem::take(&mut self.objects.0[args].children); // tuples made for this
        // What older pickles use for objects, sets and bytes.
        let short = name.strip_prefix("__builtin__.").or(name.strip_prefix("builtins.")).unwrap_or(&name);
        match (short, &args[..]) {
            ("copy_reg._reconstructor" | "copyreg._reconstructor", [class, ..]) => {
                let class = self.objects.0[class.1].value.clone();
                let id = self.objects.group(&class, "", Vec::new());
                return self.stack.push(id);
            }
            ("_codecs.encode", [text, code]) if self.objects.0[code.1].value == "latin1" => {
                let bytes: Vec<u8> = self.objects.0[text.1].value.chars().map(|c| c as u32 as u8).collect();
                return self.put(bytes_node(&bytes));
            }
            ("set" | "frozenset", [items]) if self.objects.0[items.1].kind == "list" => {
                let items = self.objects.0[items.1].children.clone();
                let id = self.objects.group(short, "item", items);
                return self.stack.push(id);
            }
            ("bytearray" | "bytes", [bytes]) => {
                let node = leaf(&self.objects.0[bytes.1].kind.clone(), self.objects.0[bytes.1].value.clone());
                return self.put(node);
            }
            ("bytearray" | "bytes", []) => return self.put(bytes_node(&[])),
            ("complex", [re, im]) => {
                let value = format!("{} + {}i", self.objects.0[re.1].value, self.objects.0[im.1].value);
                return self.put(leaf("complex number", value));
            }
            _ => {}
        }
        let first = args.first().map(|a| &self.objects.0[a.1]);
        let raw = first.map(|f| f.value.split(' ').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect::<Vec<u8>>()).unwrap_or_default();
        let date = |b: &[u8]| format!("{:04}-{:02}-{:02}", (b[0] as u32) << 8 | b[1] as u32, b[2] & 127, b[3]);
        let clock = |b: &[u8]| {
            let micros = (b[3] as u32) << 16 | (b[4] as u32) << 8 | b[5] as u32;
            format!("{:02}:{:02}:{:02}{}", b[0] & 127, b[1], b[2], if micros > 0 { format!(".{micros:06}") } else { String::new() })
        };
        let simple = match (name.as_str(), raw.len()) {
            ("datetime.date", 4) => Some(date(&raw)),
            ("datetime.datetime", 10) => Some(format!("{} {}", date(&raw), clock(&raw[4..]))),
            ("datetime.time", 6) => Some(clock(&raw)),
            ("decimal.Decimal" | "_decimal.Decimal", _) => first.map(|f| f.value.clone()),
            _ => None,
        };
        if let Some(value) = simple {
            return self.put(leaf(name.trim_start_matches('_'), value));
        }
        let id = self.objects.group(&name, "", args);
        self.stack.push(id);
    }

    fn run(&mut self) -> Option<usize> {
        loop {
            if self.objects.0.len() > 5_000_000 {
                return None;
            }
            let op = self.r.byte()?;
            match op {
                b'.' => return self.stack.pop(),
                0x80 => {
                    self.r.byte().filter(|v| *v <= 5)?;
                }
                0x95 => {
                    self.r.take(8)?;
                }
                b'(' => self.marks.push(self.stack.len()),
                b'0' => {
                    if self.marks.last() == Some(&self.stack.len()) { self.marks.pop(); } else { self.stack.pop()?; }
                }
                b'1' => {
                    self.since_mark()?;
                }
                b'2' => self.stack.push(*self.stack.last()?),
                b'N' => self.put(leaf("None", "None")),
                0x88 => self.put(leaf("true or false", true)),
                0x89 => self.put(leaf("true or false", false)),
                b'I' => {
                    let line = self.r.line()?;
                    self.put(match line { "00" => leaf("true or false", false), "01" => leaf("true or false", true), n => leaf("number", n.trim()) });
                }
                b'L' => {
                    let line = self.r.line()?;
                    self.put(leaf("number", cut(line.trim().trim_end_matches('L'))));
                }
                b'F' => {
                    let line = self.r.line()?;
                    self.put(leaf("number", line.trim().parse::<f64>().map_or(line.to_string(), float)));
                }
                b'J' => {
                    let n = self.r.little(4)? as i32;
                    self.put(leaf("number", n));
                }
                b'K' | b'M' => {
                    let n = self.r.little(if op == b'K' { 1 } else { 2 })?;
                    self.put(leaf("number", n));
                }
                b'G' => {
                    let n = f64::from_bits(self.r.big(8)?);
                    self.put(leaf("number", float(n)));
                }
                0x8a | 0x8b => {
                    let n = self.r.little(if op == 0x8a { 1 } else { 4 })? as usize;
                    let mut bytes = self.r.take(n)?.to_vec();
                    bytes.reverse();
                    self.put(leaf("number", signed_number(&bytes)));
                }
                b'S' => {
                    let line = self.r.line()?.trim();
                    let inner = line.get(1..line.len().checked_sub(1)?)?;
                    self.put(text_node(&inner.replace("\\n", "\n").replace("\\'", "'").replace("\\\\", "\\")));
                }
                b'V' => {
                    let end = self.r.data.get(self.r.at..)?.iter().position(|b| *b == b'\n')?;
                    let line: String = self.r.take(end)?.iter().map(|b| *b as char).collect(); // Latin-1
                    self.r.at += 1;
                    self.put(text_node(&unescape(&line)));
                }
                b'X' | 0x8c | 0x8d => {
                    let n = usize::try_from(self.r.little(match op { b'X' => 4, 0x8c => 1, _ => 8 })?).ok()?;
                    let text = String::from_utf8_lossy(self.r.take(n)?).into_owned();
                    self.put(text_node(&text));
                }
                b'T' | b'U' | b'B' | b'C' | 0x8e | 0x96 => {
                    let n = usize::try_from(self.r.little(match op { b'T' | b'B' => 4, b'U' | b'C' => 1, _ => 8 })?).ok()?;
                    let bytes = self.r.take(n)?;
                    self.put(if matches!(op, b'T' | b'U') { is_plain_text(bytes).map_or_else(|| bytes_node(bytes), text_node) } else { bytes_node(bytes) });
                }
                0x97 => self.put(leaf("bytes kept elsewhere", "")),
                0x98 => {}
                b']' => self.list("list", Vec::new()),
                b')' => self.list("tuple", Vec::new()),
                0x8f => self.list("set", Vec::new()),
                b'}' => {
                    let id = self.objects.group("dict", "entry", Vec::new());
                    self.stack.push(id);
                }
                b'l' | b't' | 0x91 => {
                    let items = self.since_mark()?;
                    self.list(match op { b'l' => "list", b't' => "tuple", _ => "frozenset" }, items);
                }
                0x85..=0x87 => {
                    let items = self.stack.split_off(self.stack.len().checked_sub((op - 0x84) as usize)?);
                    self.list("tuple", items);
                }
                b'd' => {
                    let items = self.since_mark()?;
                    let entries = self.entries(&items);
                    let id = self.objects.group("dict", "entry", entries);
                    self.stack.push(id);
                }
                b'a' | b'e' | 0x90 => {
                    let items = if op == b'a' { vec![self.stack.pop()?] } else { self.since_mark()? };
                    let to = *self.stack.last()?;
                    self.objects.0[to].children.extend(items.into_iter().map(|i| (String::new(), i)));
                }
                b's' | b'u' => {
                    let items = if op == b's' { self.stack.split_off(self.stack.len().checked_sub(2)?) } else { self.since_mark()? };
                    let entries = self.entries(&items);
                    let to = *self.stack.last()?;
                    self.objects.0[to].children.extend(entries);
                }
                b'p' | b'q' | b'r' => {
                    let n = match op { b'p' => self.r.line()?.trim().parse().ok()?, b'q' => self.r.little(1)?, _ => self.r.little(4)? };
                    self.memo.insert(n, *self.stack.last()?);
                }
                0x94 => {
                    self.memo.insert(self.memo.len() as u64, *self.stack.last()?);
                }
                b'g' | b'h' | b'j' => {
                    let n = match op { b'g' => self.r.line()?.trim().parse().ok()?, b'h' => self.r.little(1)?, _ => self.r.little(4)? };
                    self.stack.push(*self.memo.get(&n)?);
                }
                b'c' => {
                    let (module, name) = (self.r.line()?, self.r.line()?);
                    self.global(module, name);
                }
                0x93 => {
                    let (name, module) = (self.stack.pop()?, self.stack.pop()?);
                    let (module, name) = (self.objects.0[module].value.clone(), self.objects.0[name].value.clone());
                    self.global(&module, &name);
                }
                b'R' | 0x81 => {
                    let (args, what) = (self.stack.pop()?, self.stack.pop()?);
                    self.made(what, args);
                }
                0x92 => {
                    let (named, args, what) = (self.stack.pop()?, self.stack.pop()?, self.stack.pop()?);
                    self.made(what, args);
                    let more = std::mem::take(&mut self.objects.0[named].children);
                    self.objects.0[*self.stack.last()?].children.extend(more);
                }
                b'i' | b'o' => {
                    let (what, args) = if op == b'i' {
                        let (module, name) = (self.r.line()?, self.r.line()?);
                        self.global(module, name);
                        (self.stack.pop()?, self.since_mark()?)
                    } else {
                        let mut args = self.since_mark()?;
                        if args.is_empty() {
                            return None;
                        }
                        (args.remove(0), args)
                    };
                    self.list("tuple", args);
                    let args = self.stack.pop()?;
                    self.made(what, args);
                }
                b'b' => {
                    let state = self.stack.pop()?;
                    let to = *self.stack.last()?;
                    // The attributes of an object are mostly a dict.
                    if self.objects.0[state].kind == "dict" {
                        let attributes = self.objects.0[state].children.clone();
                        self.objects.0[to].children.extend(attributes);
                    } else {
                        self.objects.0[to].children.push(("(state)".into(), state));
                    }
                }
                b'P' => {
                    let line = self.r.line()?;
                    self.put(leaf("object kept elsewhere", cut(line)));
                }
                b'Q' => {
                    let id = self.stack.pop()?;
                    let value = self.objects.key(id);
                    self.put(leaf("object kept elsewhere", value));
                }
                0x82..=0x84 => {
                    let n = self.r.little(1 << (op - 0x82))?;
                    self.put(leaf("class or function", format!("(registered no. {n})")));
                }
                _ => return None,
            }
        }
    }
}

/// `\u00e9` and `\U0001f600`, as in the oldest pickles.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let length = match rest.as_bytes().get(1) { Some(b'u') => 4, Some(b'U') => 8, _ => 0 };
        let found = rest.get(2..2 + length).filter(|h| !h.is_empty()).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
        out.push(found.unwrap_or('\\'));
        rest = &rest[if found.is_some() { 2 + length } else { 1 }..];
    }
    out + rest
}

/// What is known of a class in a Java file.
#[derive(Clone, Default)]
struct Class {
    name: String,
    flags: u8,
    fields: Vec<(u8, String)>,
    parent: Option<usize>,
}
enum Handle {
    Object(usize),
    Class(usize),
}
struct Java<'a> {
    r: Reader<'a>,
    objects: Objects,
    classes: Vec<Class>,
    handles: Vec<Handle>,
}

impl Java<'_> {
    fn utf(&mut self, long: bool) -> Option<String> {
        let n = self.r.size(if long { 8 } else { 2 })?;
        // Java writes zeros and emoji in its own way.
        let bytes = self.r.take(n)?;
        Some(match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(_) => {
                let mut units = Vec::new();
                let mut i = 0;
                while i < bytes.len() {
                    let at = |n: usize| bytes.get(i + n).map_or(0, |b| (*b & 63) as u16);
                    let (unit, size) = match bytes[i] {
                        b @ 0..0x80 => (b as u16, 1),
                        b @ 0xc0..0xe0 => ((b as u16 & 31) << 6 | at(1), 2),
                        b => ((b as u16 & 15) << 12 | at(1) << 6 | at(2), 3),
                    };
                    units.push(unit);
                    i += size;
                }
                String::from_utf16_lossy(&units)
            }
        })
    }

    fn class(&mut self, depth: usize) -> Option<Option<usize>> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.r.byte()? {
            0x70 => Some(None),
            0x71 => {
                let n = self.r.big(4)?.checked_sub(0x7e0000)? as usize;
                match self.handles.get(n)? {
                    Handle::Class(c) => Some(Some(*c)),
                    Handle::Object(_) => None,
                }
            }
            0x72 => {
                let name = self.utf(false)?;
                self.r.take(8)?;
                let id = self.classes.len();
                self.classes.push(Class { name, ..Default::default() });
                self.handles.push(Handle::Class(id));
                let flags = self.r.byte()?;
                let mut fields = Vec::new();
                for _ in 0..self.r.big(2)? {
                    let kind = self.r.byte()?;
                    let name = self.utf(false)?;
                    if matches!(kind, b'[' | b'L') {
                        self.object(depth + 1)?; // the name of its type
                    }
                    fields.push((kind, name));
                }
                self.rest(depth)?;
                let parent = self.class(depth + 1)?;
                self.classes[id] = Class { name: self.classes[id].name.clone(), flags, fields, parent };
                Some(Some(id))
            }
            0x7d => {
                let id = self.classes.len();
                self.handles.push(Handle::Class(id));
                self.classes.push(Class { name: "(proxy)".into(), flags: 2, ..Default::default() });
                for _ in 0..self.r.big(4)? {
                    self.utf(false)?;
                }
                self.rest(depth)?;
                let parent = self.class(depth + 1)?;
                self.classes[id].parent = parent;
                Some(Some(id))
            }
            _ => None,
        }
    }

    /// What a class has written on its own, up to its end.
    fn rest(&mut self, depth: usize) -> Option<Vec<usize>> {
        let mut out = Vec::new();
        while self.r.peek()? != 0x78 {
            out.push(self.object(depth + 1)?);
        }
        self.r.at += 1;
        Some(out)
    }

    fn value(&mut self, kind: u8, depth: usize) -> Option<usize> {
        let node = match kind {
            b'B' => leaf("byte", self.r.byte()? as i8),
            b'C' => leaf("character", char::from_u32(self.r.big(2)? as u32).unwrap_or('\u{fffd}')),
            b'D' => leaf("double", float(f64::from_bits(self.r.big(8)?))),
            b'F' => leaf("float", format!("{:?}", f32::from_bits(self.r.big(4)? as u32))),
            b'I' => leaf("int", self.r.big(4)? as i32),
            b'J' => leaf("long", self.r.big(8)? as i64),
            b'S' => leaf("short", self.r.big(2)? as i16),
            b'Z' => leaf("true or false", self.r.byte()? != 0),
            b'[' | b'L' => return self.object(depth + 1),
            _ => return None,
        };
        Some(self.objects.add(node))
    }

    fn object(&mut self, depth: usize) -> Option<usize> {
        if depth > MAX_DEPTH || self.objects.0.len() > 5_000_000 {
            return None;
        }
        match self.r.peek()? {
            0x71 => {
                self.r.at += 1;
                let n = self.r.big(4)?.checked_sub(0x7e0000)? as usize;
                match self.handles.get(n)? {
                    Handle::Object(o) => Some(*o),
                    Handle::Class(c) => {
                        let name = self.classes[*c].name.clone();
                        Some(self.objects.add(leaf("class", name)))
                    }
                }
            }
            0x72 | 0x7d => {
                let class = self.class(depth)??;
                let name = self.classes[class].name.clone();
                Some(self.objects.add(leaf("class", name)))
            }
            _ => match self.r.byte()? {
                0x70 => Some(self.objects.add(leaf("null", "null"))),
                kind @ (0x74 | 0x7c) => {
                    let text = self.utf(kind == 0x7c)?;
                    let id = self.objects.add(text_node(&text));
                    self.handles.push(Handle::Object(id));
                    Some(id)
                }
                kind @ (0x77 | 0x7a) => {
                    let n = self.r.size(if kind == 0x77 { 1 } else { 4 })?;
                    let bytes = self.r.take(n)?;
                    let mut node = bytes_node(bytes);
                    node.kind = format!("raw data, {}", node.kind);
                    Some(self.objects.add(node))
                }
                0x76 => {
                    let class = self.class(depth + 1)??;
                    let name = self.classes[class].name.clone();
                    let id = self.objects.add(leaf("class", name));
                    self.handles.push(Handle::Object(id));
                    Some(id)
                }
                0x7e => {
                    let class = self.class(depth + 1)??;
                    let id = self.objects.add(leaf(&self.classes[class].name.clone(), ""));
                    self.handles.push(Handle::Object(id));
                    let name = self.object(depth + 1)?;
                    self.objects.0[id].value = self.objects.0[name].value.clone();
                    Some(id)
                }
                0x75 => {
                    let class = self.class(depth + 1)??;
                    let name = self.classes[class].name.clone();
                    let id = self.objects.group("array", "item", Vec::new());
                    self.handles.push(Handle::Object(id));
                    let count = self.r.size(4)?;
                    let kind = *name.as_bytes().get(1)?;
                    if kind == b'B' {
                        let node = bytes_node(self.r.take(count)?);
                        self.objects.0[id] = Item { kind: node.kind, value: node.value, ..Default::default() };
                        return Some(id);
                    }
                    for _ in 0..count {
                        let v = self.value(kind, depth)?;
                        self.objects.0[id].children.push((String::new(), v));
                    }
                    Some(id)
                }
                0x73 => self.instance(depth),
                0x79 => {
                    self.handles.clear();
                    self.object(depth + 1)
                }
                _ => None,
            },
        }
    }

    fn instance(&mut self, depth: usize) -> Option<usize> {
        let class = self.class(depth + 1)??;
        let name = self.classes[class].name.clone();
        let id = self.objects.group(&name, "", Vec::new());
        self.handles.push(Handle::Object(id));
        let mut line = Vec::new(); // from the first ancestor down
        let mut next = Some(class);
        while let Some(c) = next {
            if line.contains(&c) {
                return None;
            }
            line.push(c);
            next = self.classes[c].parent;
        }
        let (mut fields, mut own) = (Vec::new(), Vec::new());
        for c in line.into_iter().rev() {
            let class = self.classes[c].clone();
            if class.flags & 2 != 0 {
                for (kind, name) in &class.fields {
                    let v = self.value(*kind, depth)?;
                    fields.push((name.clone(), v));
                }
                if class.flags & 1 != 0 {
                    own.extend(self.rest(depth)?);
                }
            } else if class.flags & 4 != 0 {
                if class.flags & 8 == 0 {
                    return None; // its length is not known
                }
                own.extend(self.rest(depth)?);
            }
        }
        // Common classes are shown as what they hold.
        let short = name.strip_prefix("java.util.").or(name.strip_prefix("java.lang.")).or(name.strip_prefix("java.math.")).unwrap_or(&name);
        let held: Vec<usize> = own.iter().copied().filter(|o| !self.objects.0[*o].kind.starts_with("raw data")).collect();
        let raw: Vec<u8> = own.iter().find(|o| self.objects.0[**o].kind.starts_with("raw data")).map(|o| self.objects.0[*o].value.split(' ').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect()).unwrap_or_default();
        let is_java = short.len() < name.len();
        if is_java && matches!(short, "HashMap" | "LinkedHashMap" | "TreeMap" | "Hashtable" | "concurrent.ConcurrentHashMap") {
            let mut entries: Vec<_> = held.chunks_exact(2).map(|p| (self.objects.key(p[0]), p[1])).collect();
            if short.starts_with("concurrent") {
                entries.pop(); // two empty ones mark the end
            }
            self.objects.0[id].children = entries;
            self.objects.0[id].counts = "entry";
        } else if is_java && matches!(short, "ArrayList" | "LinkedList" | "HashSet" | "LinkedHashSet" | "TreeSet" | "ArrayDeque" | "PriorityQueue") {
            self.objects.0[id].children = held.into_iter().map(|h| (String::new(), h)).collect();
            self.objects.0[id].counts = "item";
        } else if is_java && short == "Date" && raw.len() == 8 {
            let ms = i64::from_be_bytes(raw.try_into().ok()?);
            self.objects.0[id].value = time(ms.div_euclid(1000), ms.rem_euclid(1000) as u32 * 1_000_000);
        } else if is_java && matches!(short, "BigInteger" | "BigDecimal") {
            let of = |name: &str| fields.iter().find(|f| f.0 == name).map(|f| self.objects.0[f.1].value.clone()).unwrap_or_default();
            let value = if short == "BigInteger" {
                let bytes: Vec<u8> = of("magnitude").split(' ').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect();
                // Of very large ones, not all is kept.
                if bytes.len() < 64 { big_number(&bytes, of("signum") == "-1") } else { String::new() }
            } else {
                shifted(&of("intVal"), of("scale").parse().unwrap_or(0))
            };
            if value.is_empty() {
                self.objects.0[id].children = fields;
            } else {
                self.objects.0[id].value = value;
            }
        } else if is_java && fields.len() == 1 && fields[0].0 == "value" {
            self.objects.0[id].value = self.objects.0[fields[0].1].value.clone(); // numbers and such
        } else {
            fields.extend(own.into_iter().map(|o| ("(more)".to_string(), o)));
            self.objects.0[id].children = fields;
        }
        Some(id)
    }
}

fn java(bytes: &[u8]) -> Option<Node> {
    let mut j = Java { r: Reader::new(bytes), objects: Objects::default(), classes: Vec::new(), handles: Vec::new() };
    if j.r.take(4)? != b"\xac\xed\x00\x05" {
        return None;
    }
    let mut found = Vec::new();
    while !j.r.done() {
        found.push((String::new(), j.object(0)?));
    }
    let root = if found.len() == 1 { found[0].1 } else { j.objects.group("objects in a row", "item", found) };
    Some(j.objects.tree(root, &mut Vec::new(), &mut { MAX_NODES }))
}

fn pickle(bytes: &[u8]) -> Option<(Node, Vec<String>)> {
    let mut p = Pickle { r: Reader::new(bytes), objects: Objects::default(), stack: Vec::new(), marks: Vec::new(), memo: HashMap::new(), names: Vec::new() };
    let mut found = Vec::new();
    // A file can hold several, one after another.
    while found.is_empty() || !p.r.done() {
        (p.stack, p.marks, p.memo) = Default::default();
        match p.run() {
            Some(id) => found.push((String::new(), id)),
            None if found.is_empty() => return None,
            None => break,
        }
    }
    let root = if found.len() == 1 { found[0].1 } else { p.objects.group("objects in a row", "item", found) };
    Some((p.objects.tree(root, &mut Vec::new(), &mut { MAX_NODES }), p.names))
}

/// Whether a file is one of those shown here, for names that are also used
/// for other things.
pub fn recognizes(ext: &str, start: &[u8]) -> bool {
    match ext {
        "pb" => !crate::file_types::looks_like_text(start),
        "ser" => start.starts_with(b"\xac\xed\x00\x05"),
        "plist" => start.starts_with(b"bplist"),
        "desc" | "protoset" => start.first() == Some(&0x0a) && !crate::file_types::looks_like_text(start),
        _ => EXTENSIONS.contains(&ext),
    }
}

pub fn read(path: &Path) -> Result<Data, String> {
    let ext = extension_of(path);
    let damaged = || format!("This {} file is damaged or incomplete.", ext.to_uppercase());
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_FILE {
        return Err(format!("This {} file is too large to show here.", ext.to_uppercase()));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut out = Data { format: String::new(), note: String::new(), warning: String::new(), root: Node::default() };
    let mut r = Reader::new(&bytes);
    let root = if bytes.starts_with(b"bplist") {
        out.format = "Apple property list (binary)".into();
        let value = std::panic::catch_unwind(|| plist::Value::from_reader(std::io::Cursor::new(&bytes)).ok()).ok().flatten();
        value.and_then(|v| plist_node(&mut r, &v, 0))
    } else {
        match ext.as_str() {
            "cbor" => {
                out.format = "CBOR".into();
                r.stream(|r| cbor(r, 0))
            }
            "msgpack" | "mpk" => {
                out.format = "MessagePack".into();
                r.stream(|r| msgpack(r, 0))
            }
            "bson" => {
                out.format = "BSON".into();
                r.stream(|r| bson(r, false, 0))
            }
            "desc" | "protoset" => {
                out.format = "Protocol Buffers schema".into();
                Schema::read(&bytes).map(|s| Node { kind: many(s.files.len(), "file", "files"), children: s.files, ..Default::default() })
            }
            "pb" => {
                out.format = "Protocol Buffers message".into();
                protobuf(path, &bytes).map(|(root, note)| {
                    out.note = note;
                    root
                })
            }
            "ser" => {
                out.format = "Java objects".into();
                out.warning = "Loading a file like this in Java can run code. Here it was only read, and nothing in it was run.".into();
                java(&bytes)
            }
            _ => {
                out.format = "Python pickle".into();
                out.warning = "Loading a file like this in Python can run any program. Here it was only read, and nothing in it was run.".into();
                pickle(&bytes).map(|(root, names)| {
                    if !names.is_empty() {
                        out.note = format!("Python would use: {}", names.join(", "));
                    }
                    root
                })
            }
        }
    };
    out.root = root.ok_or_else(damaged)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(name: &str, bytes: &[u8]) -> Result<Data, String> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), bytes).unwrap();
        read(&dir.path().join(name))
    }
    /// "key=value" of the entries.
    fn entries(node: &Node) -> Vec<String> {
        node.children.iter().map(|c| format!("{}={}", c.key, c.value)).collect()
    }

    #[test]
    fn cbor_numbers_dates_and_endless_maps() {
        let d = open("a.cbor", b"\xbf\x61a\x20\x61b\xc1\x1a\x65\x53\xf1\x00\x61c\xf9\x3e\x00\x61d\xc2\x49\x01\0\0\0\0\0\0\0\0\x61e\xc3\x41\xff\xff").unwrap();
        assert_eq!(entries(&d.root), ["a=-1", "b=2023-11-14 22:13:20 UTC", "c=1.5", "d=18446744073709551616", "e=-256"]);
        for bad in [&b"\xa3\x61a"[..], &[0x81; 100_000], b"\x9b\x7f\xff\xff\xff\xff\xff\xff\xff", b""] {
            assert_eq!(open("a.cbor", bad).unwrap_err(), "This CBOR file is damaged or incomplete.");
        }
    }

    #[test]
    fn msgpack_reads_every_value_and_refuses_leftovers() {
        let d = open("a.msgpack", b"\x81\xa1a\xd1\xff\x00\x81\xa1a\xcf\xff\xff\xff\xff\xff\xff\xff\xff").unwrap();
        assert_eq!((d.root.kind.as_str(), entries(&d.root.children[0]), entries(&d.root.children[1])), ("2 values in a row", vec!["a=-256".to_string()], vec!["a=18446744073709551615".to_string()]));
        assert!(open("a.msgpack", b"\x81\xa5sample\xa5\xf4alue").is_err());
    }

    #[test]
    fn decimals_of_bson() {
        let bytes = |digits: u128, power: i32| ((((6176 + power) as u128) << 113) | digits).to_le_bytes();
        assert_eq!(decimal128(&bytes(110, -2)), "1.10");
        assert_eq!(decimal128(&bytes(1, -3)), "0.001");
        assert_eq!(decimal128(&bytes(1, 10)), "1E+10");
    }

    #[test]
    fn protobuf_uses_a_schema_only_if_it_fits() {
        fn field(n: u8, b: &[u8]) -> Vec<u8> {
            [&[n << 3 | 2, b.len() as u8], b].concat()
        }
        let part = |name: &str, n: u8, label: u8, kind: u8, of: &str| field(2, &[field(1, name.as_bytes()), vec![0x18, n, 0x20, label, 0x28, kind], if of.is_empty() { vec![] } else { field(6, of.as_bytes()) }].concat());
        let item = [field(1, b"Item"), part("id", 1, 1, 5, ""), part("name", 2, 1, 9, "")].concat();
        let all = [field(1, b"All"), part("items", 1, 3, 11, ".t.Item")].concat();
        let schema = field(1, &[field(1, b"a.proto"), field(2, b"t"), field(4, &item), field(4, &all)].concat());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pb");
        std::fs::write(&file, b"\x0a\x05\x08\x07\x12\x01x\x0a\x02\x08\x08").unwrap();
        let d = read(&file).unwrap();
        assert_eq!((entries(&d.root.children[0]), d.root.children[0].key.as_str()), (vec!["field 1=7".to_string(), "field 2=x".into()], "field 1"));
        std::fs::write(dir.path().join("a.desc"), &schema).unwrap();
        let d = read(&file).unwrap();
        assert!(d.note.contains("a.desc"));
        assert_eq!((d.root.kind.as_str(), d.root.children[0].key.as_str(), entries(&d.root.children[0].children[0])), ("t.All", "items", vec!["id=7".to_string(), "name=x".into()]));
        std::fs::write(&file, b"\x0a\x06sample").unwrap();
        assert_eq!(entries(&read(&file).unwrap().root), ["field 1=sample"]);
        assert_eq!(read(&dir.path().join("a.desc")).unwrap().root.children[0].children.len(), 2);
        // Several, with their length before each.
        std::fs::write(&file, b"\x02\x08\x07\x02\x08\x08").unwrap();
        assert_eq!(read(&file).unwrap().root.children.len(), 2);
    }

    #[test]
    fn pickles_are_read_without_running_them() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("ran");
        let evil = format!("cos\nsystem\n(S'touch {}'\ntR.", trace.display());
        let d = open("a.pkl", evil.as_bytes()).unwrap();
        assert_eq!((d.note.as_str(), d.root.kind.as_str(), d.root.children.len()), ("Python would use: os.system", "os.system", 1));
        assert!(!d.warning.is_empty() && !trace.exists());
        // A dict that holds itself, a date and a large number.
        let d = open("a.pkl", b"\x80\x04}\x94(\x8c\x02me\x94h\x00\x8c\x01n\x8a\x09\0\0\0\0\0\0\0\0\x01\x8c\x01d\x8c\x08datetime\x8c\x04date\x93C\x04\x07\xe8\x02\x1d\x85Ru.").unwrap();
        assert_eq!(entries(&d.root), ["me=(contains itself)", "n=18446744073709551616", "d=2024-02-29"]);
        // Small, but endless when written out.
        let mut laugh = b"\x80\x04]\x94".to_vec();
        for i in 0..40u8 {
            laugh.extend([b']', 0x94, b'(', b'h', i, b'h', i, b'e']);
        }
        laugh.push(b'.');
        assert!(open("a.pkl", &laugh).is_ok());
        assert!(open("a.pkl", b"\x80\x04h\x05.").is_err());
    }

    #[test]
    fn java_objects_are_read() {
        // new int[] {1, -2}, then "x" twice.
        let d = open("a.ser", b"\xac\xed\0\x05ur\0\x02[I\x4d\xba\x60\x26\x76\xea\xb2\xa5\x02\0\0xp\0\0\0\x02\0\0\0\x01\xff\xff\xff\xfet\0\x01xq\0\x7e\0\x02").unwrap();
        assert_eq!((entries(&d.root.children[0]), entries(&d.root)), (vec!["=1".to_string(), "=-2".into()], vec!["=".to_string(), "=x".into(), "=x".into()]));
        assert!(open("a.ser", b"\xac\xed\0\x05sr").is_err());
    }
}
