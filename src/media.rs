//! Video, audio and playlists. The webview plays them; here is what it does
//! not tell: whether a file has anything to play, and what a playlist lists.

use serde::Serialize;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// What the webview may play, if the system has the codecs.
pub const EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "3gp", "webm", "mkv", "avi", "mpeg", "mpg", "ogv", "mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav",
];

/// The size of a file to play. An error if there is no sound or picture in it.
pub fn check(path: &Path) -> Result<u64, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let ext = crate::file_types::extension_of(path);
    match has_stream(&mut BufReader::new(file), size, &ext) {
        Ok(true) => Ok(size),
        // Also when the file ends too early.
        _ => Err(format!("This {} file is damaged or incomplete: it has no sound or video to play.", ext.to_uppercase())),
    }
}

fn has_stream(file: &mut (impl Read + Seek), size: u64, ext: &str) -> std::io::Result<bool> {
    let mut start = 0;
    let mut head = [0; 12];
    file.read_exact(&mut head)?;
    // Tags before the sound, in MP3 and sometimes in FLAC and AAC.
    if head.starts_with(b"ID3") {
        start = 10 + head[6..10].iter().fold(0, |n, b| n << 7 | u64::from(b & 127));
        file.seek(SeekFrom::Start(start))?;
        head = [0; 12];
        file.read_exact(&mut head)?;
    }
    let mut at = start;
    let mut read = |at: u64, buf: &mut [u8]| -> std::io::Result<()> {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(buf)
    };
    match &head {
        [b'R', b'I', b'F', b'F' | b'X', ..] | [b'R', b'F', b'6', b'4', ..] => {
            at = 12;
            loop {
                let mut chunk = [0; 12];
                read(at, &mut chunk[..8])?;
                let length = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
                if &chunk[..4] == b"data" {
                    return Ok(length > 0 && at + 8 < size);
                }
                if &chunk[..4] == b"LIST" {
                    read(at, &mut chunk)?;
                    if &chunk[8..] == b"movi" {
                        return Ok(at + 12 < size);
                    }
                }
                at += 8 + length + length % 2;
            }
        }
        [b'f', b'L', b'a', b'C', ..] => {
            at += 4;
            loop {
                let mut block = [0; 4];
                read(at, &mut block)?;
                at += 4 + u64::from(u32::from_be_bytes([0, block[1], block[2], block[3]]));
                if block[0] & 128 != 0 {
                    return Ok(at < size);
                }
            }
        }
        // Pages say how much was played by their end: none for the headers.
        [b'O', b'g', b'g', b'S', ..] => loop {
            let mut page = [0; 27];
            read(at, &mut page)?;
            if &page[..4] != b"OggS" {
                return Ok(false);
            }
            let played = i64::from_le_bytes(page[6..14].try_into().unwrap());
            if played > 0 {
                return Ok(true);
            }
            let mut lengths = vec![0; page[26] as usize];
            read(at + 27, &mut lengths)?;
            at += 27 + lengths.len() as u64 + lengths.iter().map(|n| u64::from(*n)).sum::<u64>();
        },
        // Matroska and WebM: a header, then a segment with everything else.
        [0x1A, 0x45, 0xDF, 0xA3, ..] => {
            let long = head[4].leading_zeros() as usize; // bytes of the length after its first
            if long > 7 {
                return Ok(false);
            }
            let mut length = u64::from(head[4]) & ((1 << (7 - long)) - 1);
            for b in &head[5..5 + long.min(7)] {
                length = length << 8 | u64::from(*b);
            }
            let mut segment = [0; 5];
            let segment_at = 5 + long as u64 + length;
            read(segment_at, &mut segment)?;
            Ok(segment[..4] == [0x18, 0x53, 0x80, 0x67] && segment_at + 12 < size)
        }
        // MPEG: packets with sound (C0 to DF, BD) or video (E0 to EF).
        [0, 0, 1, 0xB3, ..] => Ok(size > 12),
        [0, 0, 1, 0xBA, ..] => {
            let mut data = vec![0; size.min(1 << 20) as usize];
            read(0, &mut data)?;
            Ok(data.windows(4).any(|w| matches!(w, [0, 0, 1, 0xBD | 0xC0..=0xEF])))
        }
        // MP4 and QuickTime: boxes, one of which describes the tracks.
        _ if matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"styp") => loop {
            let mut head = [0; 16];
            read(at, &mut head[..8])?;
            let mut length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
            if matches!(&head[4..8], b"moov" | b"moof") {
                return Ok(at + length <= size);
            }
            if length == 1 {
                read(at, &mut head)?;
                length = u64::from_be_bytes(head[8..].try_into().unwrap());
            }
            if length < 8 {
                return Ok(false); // it goes on to the end of the file
            }
            at = at.saturating_add(length);
        },
        // Sound without a container: frames, each of which starts with 11 or
        // 12 ones and is followed by another.
        _ if matches!(ext, "mp3" | "aac") => {
            if head.starts_with(b"ADIF") {
                return Ok(true);
            }
            let mut data = vec![0; (size - start).min(1 << 18) as usize];
            read(start, &mut data)?;
            let whole = start + data.len() as u64 == size;
            Ok((0..data.len()).any(|i| {
                let Some(length) = frame_length(&data[i..]) else { return false };
                let next = data.get(i + length..).unwrap_or(&[]);
                if next.len() < 7 { whole && i + length <= data.len() } else { frame_length(next).is_some() }
            }))
        }
        _ => Ok(false),
    }
}

/// The length of the MPEG audio (MP3) or AAC frame that starts here.
fn frame_length(data: &[u8]) -> Option<usize> {
    let head = data.get(..7)?;
    if head[0] != 0xFF || head[1] & 0xE0 != 0xE0 {
        return None;
    }
    let layer = head[1] >> 1 & 3;
    if layer == 0 {
        let length = (head[3] as usize & 3) << 11 | (head[4] as usize) << 3 | head[5] as usize >> 5;
        return (head[1] & 0xF0 == 0xF0 && head[2] >> 2 & 15 < 13 && length > 7).then_some(length);
    }
    // Only layer 3; the others are rare.
    let (version, rate, frequency) = (head[1] >> 3 & 3, head[2] as usize >> 4, head[2] as usize >> 2 & 3);
    if layer != 1 || version == 1 || rate == 0 || rate == 15 || frequency == 3 {
        return None;
    }
    let first = version == 3;
    let kbits = if first { [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320] } else { [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160] }[rate - 1];
    let hertz = [44100, 48000, 32000][frequency] / match version { 3 => 1, 2 => 2, _ => 4 };
    Some(if first { 144_000 } else { 72_000 } * kbits / hertz + (head[2] as usize >> 1 & 1))
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Track {
    title: String,
    /// As written in the playlist.
    target: String,
    seconds: Option<f64>,
    /// The file on this computer, if it exists.
    path: Option<String>,
    /// Whether the app may play it.
    playable: bool,
    /// A web address.
    url: bool,
}

/// The tracks of an M3U, M3U8 or PLS playlist, in its order.
pub fn playlist(path: &Path, text: &str) -> Vec<Track> {
    let text = text.trim_start_matches('\u{feff}');
    let folder = path.parent().unwrap_or(Path::new(""));
    let duration = |s: &str| s.trim().parse::<f64>().ok().filter(|n| *n > 0.0 && n.is_finite());
    if crate::file_types::extension_of(path) == "pls" {
        let mut entries = std::collections::BTreeMap::<u32, [&str; 3]>::new();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let key = key.trim().to_ascii_lowercase();
            for (i, name) in ["file", "title", "length"].iter().enumerate() {
                if let Some(Ok(n)) = key.strip_prefix(name).map(str::parse) {
                    entries.entry(n).or_default()[i] = value.trim();
                }
            }
        }
        return entries.into_values().filter(|e| !e[0].is_empty()).map(|[file, title, length]| track(folder, file, title, duration(length))).collect();
    }
    let (mut title, mut seconds) = ("", None);
    let mut tracks = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // "#EXTINF:180 key="a, b",Title"
            let mut quoted = false;
            let comma = info.find(|c| { quoted ^= c == '"'; c == ',' && !quoted });
            let (about, name) = comma.map_or((info, ""), |i| (&info[..i], &info[i + 1..]));
            title = name.trim();
            seconds = duration(about.split_whitespace().next().unwrap_or(""));
        } else if !line.starts_with('#') {
            tracks.push(track(folder, line, title, seconds));
            (title, seconds) = ("", None);
        }
    }
    tracks
}

fn track(folder: &Path, target: &str, title: &str, seconds: Option<f64>) -> Track {
    let lower = target.to_ascii_lowercase();
    let url = lower.starts_with("http://") || lower.starts_with("https://");
    let file = if lower.starts_with("file:") {
        url::Url::parse(target).ok().and_then(|u| u.to_file_path().ok())
    } else if target.contains("://") {
        None
    } else {
        let exact = folder.join(target);
        // Playlists made on Windows.
        Some(if exact.is_file() { exact } else { folder.join(target.replace('\\', "/")) })
    };
    let path = file.filter(|f| f.is_file());
    let name = target.rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or(target);
    Track {
        title: if title.is_empty() { name } else { title }.to_string(),
        target: target.to_string(),
        seconds,
        playable: path.as_ref().is_some_and(|p| EXTENSIONS.contains(&crate::file_types::extension_of(p).as_str())),
        path: path.map(|p| p.to_string_lossy().into_owned()),
        url,
    }
}

/// The score in a compressed MusicXML file (.mxl).
pub fn compressed_score(path: &Path) -> Result<String, String> {
    const DAMAGED: &str = "This MXL file is damaged or incomplete.";
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|_| DAMAGED)?;
    let mut read = |name: &str| -> Option<String> {
        let mut data = Vec::new();
        zip.by_name(name).ok()?.take(64 << 20).read_to_end(&mut data).ok()?;
        String::from_utf8(data).ok()
    };
    let container = read("META-INF/container.xml").ok_or(DAMAGED)?;
    let name = container.split_once("full-path=").and_then(|(_, rest)| rest.get(1..)?.split(['"', '\'']).next());
    read(name.ok_or(DAMAGED)?).ok_or_else(|| DAMAGED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_without_sound_or_video() {
        let dir = tempfile::tempdir().unwrap();
        let works = |name: &str, bytes: &[u8]| {
            let file = dir.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            check(&file).is_ok()
        };
        let ftyp = b"\0\0\0\x14ftypisom\0\0\0\0isom";
        assert!(!works("a.mp4", ftyp));
        assert!(works("a.mp4", &[&ftyp[..], b"\0\0\0\x10moov12345678"].concat()));
        assert!(!works("a.mp4", &[&ftyp[..], b"\0\0\xFF\x10moov12345678"].concat()), "cut off");
        assert!(!works("a.wav", b"RIFF\x10\0\0\0WAVEfmt \x04\0\0\0abcd"));
        assert!(works("a.wav", b"RIFF\x10\0\0\0WAVEfmt \x04\0\0\0abcddata\x02\0\0\0ab"));
        assert!(!works("a.avi", b"RIFF\x10\0\0\0AVI LIST\x04\0\0\0hdrl"));
        assert!(!works("a.flac", b"fLaC\x80\0\0\x04abcd"));
        assert!(works("a.flac", b"fLaC\x80\0\0\x04abcd\xFF\xF8"));
        assert!(!works("a.mkv", b"\x1A\x45\xDF\xA3\x84abcdefghijk"));
        assert!(works("a.mkv", b"\x1A\x45\xDF\xA3\x84abcd\x18\x53\x80\x67\x01\0\0\0\0\0\0\0\0\0"));
        assert!(!works("a.mpeg", b"\0\0\x01\xBAsome text here"));
        assert!(!works("a.mp3", b"ID3\x04\0\0\0\0\0\0some text here, no sound"));
        let frame = [&[0xFF, 0xFB, 0x90, 0][..], &[0; 413]].concat(); // 128 kbit/s, 44.1 kHz
        assert!(works("a.mp3", &[b"ID3\x04\0\0\0\0\0\0", &frame[..], &frame].concat()));
        assert!(!works("a.aac", b"\xFF\xF1\x50\x80\x20\0\0text that is not sound"));
        assert!(!works("empty.ogg", b""));
        assert!(!works("text.mp4", b"This is only some text"));
        assert!(!works("vint.mkv", &[0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn playlists() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("audio")).unwrap();
        std::fs::write(dir.path().join("audio/one.mp3"), "").unwrap();
        std::fs::write(dir.path().join("run.sh"), "").unwrap();
        let read = |name: &str, text: &str| {
            playlist(&dir.path().join(name), text).into_iter()
                .map(|t| (t.title, t.seconds, t.path.is_some(), t.playable, t.url)).collect::<Vec<_>>()
        };
        let m3u = "\u{feff}#EXTM3U\r\n#EXTINF:180 logo=\"a,b\",First, one\r\naudio\\one.mp3\r\n\r\n# note\nhttps://x.y/two.mp3\nrun.sh\n#EXTINF:-1,Gone\ngone.mp3";
        assert_eq!(read("a.m3u", m3u), [
            ("First, one".into(), Some(180.0), true, true, false),
            ("two.mp3".into(), None, false, false, true),
            ("run.sh".into(), None, true, false, false),
            ("Gone".into(), None, false, false, false),
        ]);
        assert_eq!(read("a.pls", "[playlist]\nFile10=b.mp3\nFile2=audio/one.mp3\nTitle2=Two\nLength2=5\nNumberOfEntries=2"), [
            ("Two".into(), Some(5.0), true, true, false),
            ("b.mp3".into(), None, false, false, false),
        ]);
    }

    #[test]
    fn compressed_scores() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mxl");
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        for (name, text) in [("META-INF/container.xml", "<rootfile full-path=\"song.xml\"/>"), ("song.xml", "<score/>")] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        assert_eq!(compressed_score(&file).unwrap(), "<score/>");
        std::fs::write(&file, "x").unwrap();
        assert!(compressed_score(&file).is_err());
    }
}
