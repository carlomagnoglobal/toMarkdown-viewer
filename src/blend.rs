//! The preview picture that Blender saves in its files.

use std::io::Read;

/// The preview is near the start of a file.
const MAX: u64 = 16 << 20;

/// Width, height and RGBA pixels, or why there is no picture.
pub fn preview(file: impl Read) -> Result<(u32, u32, Vec<u8>), String> {
    let mut file = std::io::BufReader::new(file);
    let start = std::io::BufRead::fill_buf(&mut file).map_err(|e| e.to_string())?.to_vec();
    let mut data = Vec::new();
    let read = if start.starts_with(&[0x1f, 0x8b]) {
        flate2::read::MultiGzDecoder::new(file).take(MAX).read_to_end(&mut data)
    } else if start.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        zstd::Decoder::new(file).and_then(|d| d.take(MAX).read_to_end(&mut data))
    } else {
        file.take(MAX).read_to_end(&mut data)
    };
    // A damaged end does not matter here.
    let _ = read;
    find(&data)
}

fn find(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    const NOT_BLENDER: &str = "This is not a real Blender file, or it is damaged.";
    const NO_PREVIEW: &str = "This Blender file has no preview picture. Open it in Blender to see its model.";
    // "BLENDER-v405", or "BLENDER17-01v0500" since Blender 5.
    let head = data.strip_prefix(b"BLENDER").ok_or(NOT_BLENDER)?;
    let (mut at, large, pointer, big) = match head {
        [size @ (b'_' | b'-'), order @ (b'v' | b'V'), ..] => (12, false, if *size == b'_' { 4 } else { 8 }, *order == b'V'),
        [b'1', b'7', b'-', ..] => (17, true, 8, false),
        _ => return Err(NOT_BLENDER.into()),
    };
    let number = |at: usize| {
        let b: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
        Some(if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
    };
    // Blocks: a name, their length and where they were in memory.
    while let Some(name) = data.get(at..at + 4) {
        let length = number(if large { at + 16 } else { at + 4 }).ok_or(NO_PREVIEW)? as usize;
        let body = at + if large { 32 } else { 16 + pointer };
        if name == b"TEST" {
            let (w, h) = number(body).zip(number(body + 4)).ok_or(NO_PREVIEW)?;
            if w == 0 || h == 0 || w > 4096 || h > 4096 {
                return Err(NO_PREVIEW.into());
            }
            let row = w as usize * 4;
            let pixels = data.get(body + 8..body + 8 + row * h as usize).ok_or(NOT_BLENDER)?;
            // The last row is first.
            return Ok((w, h, pixels.chunks_exact(row).rev().flatten().copied().collect()));
        }
        if name == b"ENDB" {
            break;
        }
        at = body.checked_add(length).ok_or(NOT_BLENDER)?;
    }
    Err(NO_PREVIEW.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn previews_of_old_and_new_files() {
        let pixels = [1u8, 1, 1, 255, 2, 2, 2, 255]; // 1 × 2, the lower one first
        let test = [&1u32.to_le_bytes()[..], &2u32.to_le_bytes(), &pixels].concat();
        let block = |name: &[u8], body: &[u8]| [name, &(body.len() as u32).to_le_bytes(), &[0; 16], body].concat();
        let old = [&b"BLENDER-v405"[..], &block(b"REND", &[0; 12]), &block(b"TEST", &test), &block(b"ENDB", b"")].concat();
        let shown = Ok((1, 2, vec![2, 2, 2, 255, 1, 1, 1, 255]));
        assert_eq!(preview(&old[..]), shown);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&old).unwrap();
        assert_eq!(preview(&gz.finish().unwrap()[..]), shown);
        assert_eq!(preview(&zstd::encode_all(&old[..], 1).unwrap()[..]), shown);
        let large = [&b"BLENDER17-01v0500TEST"[..], &[0; 12], &(test.len() as u64).to_le_bytes(), &[0; 8], &test].concat();
        assert_eq!(preview(&large[..]), shown);
        assert!(preview(&b"BLENDER\nonly text"[..]).unwrap_err().starts_with("This is not a real"));
        let empty = [&b"BLENDER-v405"[..], &block(b"ENDB", b"")].concat();
        assert!(preview(&empty[..]).unwrap_err().contains("no preview"));
        for n in 0..old.len() { let _ = preview(&old[..n]); }
    }
}
