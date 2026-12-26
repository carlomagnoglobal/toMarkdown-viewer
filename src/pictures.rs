//! Pictures as the webview can show them. PNG, JPEG, GIF, WebP, AVIF, SVG, BMP
//! and icons are shown as they are; the others are converted to PNG.

use crate::books;
use image::{DynamicImage, ImageFormat, RgbaImage};
use once_cell::sync::Lazy;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "bmp", "ico", "tif", "tiff", "jxl", "psd", "psb", "heic", "heif",
];
const DAMAGED: &str = "This image is damaged or incomplete, so it cannot be shown.";
const UNSUPPORTED: &str = "This image uses a variant of its format that cannot be shown here.";
/// Larger pictures are refused instead of filling the memory.
const MAX_PIXELS: u64 = 250_000_000;

pub struct Picture {
    pub mime: String,
    pub bytes: Vec<u8>,
    /// Width and height, where known.
    pub size: Option<(u32, u32)>,
    /// The webview shows such files without saying so, often as a blank.
    pub damaged: bool,
}

/// Whether a PNG, GIF or icon cannot be decoded completely. The webview
/// reports damage in the other formats itself.
fn is_damaged(bytes: &[u8], ext: &str) -> bool {
    let format = match ext {
        "png" => ImageFormat::Png,
        "gif" => ImageFormat::Gif,
        "ico" => ImageFormat::Ico,
        _ => return false,
    };
    let decoded = catch_unwind(|| image::load_from_memory_with_format(bytes, format).map(drop));
    // Not for unusual or very large pictures, which may be fine.
    matches!(decoded, Ok(Err(image::ImageError::Decoding(_) | image::ImageError::IoError(_))))
}

/// The picture in `path` for the image viewer, also checked for damage.
pub fn load_checked(path: &Path, ext: &str) -> Result<Arc<Picture>, String> {
    let picture = load(path, ext)?;
    if !is_damaged(&picture.bytes, ext) { return Ok(picture); }
    Ok(Arc::new(Picture { mime: picture.mime.clone(), bytes: picture.bytes.clone(), size: picture.size, damaged: true }))
}

/// The picture in `path`, whose format is `ext` (lower case).
pub fn load(path: &Path, ext: &str) -> Result<Arc<Picture>, String> {
    // WebKitGTK is often built without AVIF; other systems show it themselves.
    let convert_avif = ext == "avif" && cfg!(target_os = "linux") && heif_dec().is_some();
    if !convert_avif && !matches!(ext, "tif" | "tiff" | "jxl" | "psd" | "psb" | "heic" | "heif" | "blend") {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let size = image::ImageReader::open(path).ok().and_then(|r| r.into_dimensions().ok());
        let mime = match ext {
            "jpg" => "image/jpeg".to_string(),
            "svg" => "image/svg+xml".to_string(),
            "ico" => "image/x-icon".to_string(),
            other => format!("image/{other}"),
        };
        return Ok(Arc::new(Picture { mime, bytes, size, damaged: false }));
    }
    // Converting takes a while, and a note is drawn again with every edit.
    type Key = (PathBuf, Option<SystemTime>, u64);
    static RECENT: Lazy<Mutex<Vec<(Key, Arc<Picture>)>>> = Lazy::new(Default::default);
    let recent = || RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let key = (path.to_path_buf(), meta.modified().ok(), meta.len());
    if let Some((_, picture)) = recent().iter().find(|(k, _)| *k == key) {
        return Ok(picture.clone());
    }
    // Decoders may panic on damaged files.
    let picture = Arc::new(catch_unwind(AssertUnwindSafe(|| convert(path, ext))).unwrap_or_else(|_| Err(DAMAGED.into()))?);
    let mut recent = recent();
    recent.insert(0, (key, picture.clone()));
    recent.truncate(8);
    Ok(picture)
}

fn convert(path: &Path, ext: &str) -> Result<Picture, String> {
    let failed = |e: image::ImageError| match e {
        image::ImageError::Unsupported(_) | image::ImageError::Limits(_) => UNSUPPORTED.to_string(),
        _ => DAMAGED.to_string(),
    };
    if matches!(ext, "heic" | "heif" | "avif") {
        let bytes = heif_to_png(path)?;
        let size = image::ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png).into_dimensions().ok();
        return Ok(Picture { mime: "image/png".into(), bytes, size, damaged: false });
    }
    if ext == "blend" {
        let (w, h, pixels) = crate::blend::preview(std::fs::File::open(path).map_err(|e| e.to_string())?)?;
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_raw(w, h, pixels).ok_or(DAMAGED)?.write_to(&mut png, ImageFormat::Png).map_err(|e| e.to_string())?;
        return Ok(Picture { mime: "image/png".into(), bytes: png.into_inner(), size: Some((w, h)), damaged: false });
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let picture = match ext {
        "psd" | "psb" => psd(&data)?,
        "jxl" => {
            let decoder = jxl_oxide::integration::JxlDecoder::new(Cursor::new(data)).map_err(failed)?;
            let (w, h) = image::ImageDecoder::dimensions(&decoder);
            check_size(w, h)?;
            DynamicImage::from_decoder(decoder).map_err(failed)?
        }
        _ => match image::load_from_memory_with_format(&data, ImageFormat::Tiff) {
            Err(image::ImageError::Unsupported(_)) => other_tiff(data)?,
            other => other.map_err(failed)?,
        },
    };
    // PNG has no floating point colors.
    let picture = match picture {
        DynamicImage::ImageRgb32F(_) => DynamicImage::ImageRgb8(picture.to_rgb8()),
        DynamicImage::ImageRgba32F(_) => DynamicImage::ImageRgba8(picture.to_rgba8()),
        other => other,
    };
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(Picture { mime: "image/png".into(), bytes: png.into_inner(), size: Some((picture.width(), picture.height())), damaged: false })
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    match w as u64 * h as u64 {
        0 => Err(DAMAGED.into()),
        n if n > MAX_PIXELS => Err(format!("This image is too large to show here ({w} × {h} pixels).")),
        _ => Ok(()),
    }
}

fn heif_dec() -> Option<PathBuf> { books::installed(&["heif-dec", "heif-convert", "heif-dec.exe", "heif-convert.exe"]) }

/// HEVC is patented, so its decoder is left to the system. Also for AVIF.
fn heif_to_png(path: &Path) -> Result<Vec<u8>, String> {
    // Too short for a picture: do not ask to install a program for it.
    if std::fs::metadata(path).map_or(0, |m| m.len()) < 100 {
        return Err(DAMAGED.into());
    }
    let output = books::temp_output("png");
    let failed = "This image could not be converted. It is damaged, or the decoder for it is missing (on Ubuntu: sudo apt install libheif-plugin-libde265).";
    if let Some(sips) = books::installed(&["/usr/bin/sips"]) {
        let mut command = std::process::Command::new(sips);
        command.args(["-s", "format", "png"]).arg(path).arg("--out").arg(&output);
        return books::convert(command, &output, Duration::from_secs(60)).map_err(|_| DAMAGED.into());
    }
    let heif = heif_dec()
        .ok_or("Showing HEIC images needs heif-dec (on Ubuntu: sudo apt install libheif-examples libheif-plugin-libde265), which is not installed.")?;
    let mut command = std::process::Command::new(heif);
    command.arg(path).arg(&output);
    let single = books::convert(command, &output, Duration::from_secs(60));
    // Several pictures in one file are written as "name-1.png", "name-2.png"...
    let numbered = |n: usize| output.with_file_name(format!("{}-{n}.png", output.file_stem().unwrap_or_default().to_string_lossy()));
    let first = std::fs::read(numbered(1)).ok();
    for n in 1.. {
        if std::fs::remove_file(numbered(n)).is_err() { break; }
    }
    single.ok().or(first).ok_or_else(|| failed.to_string())
}

const WIDTH: u16 = 256;
const BITS: u16 = 258;
const PHOTOMETRIC: u16 = 262;
const SAMPLES: u16 = 277;
const TILE_WIDTH: u16 = 322;

/// A copy of a TIFF file with other values for some fields (which are in
/// ascending order), and the values that those fields had, if any.
fn with_tiff_fields(data: &[u8], fields: &[(u16, u32)]) -> Option<(Vec<Option<u32>>, Vec<u8>)> {
    let little = match data.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |b: &[u8]| { let b = [b[0], b[1]]; if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } };
    let long = |b: &[u8]| { let b = [b[0], b[1], b[2], b[3]]; if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } };
    let put_short = |n: u16| if little { n.to_le_bytes() } else { n.to_be_bytes() };
    let put_long = |n: u32| if little { n.to_le_bytes() } else { n.to_be_bytes() };

    let start = long(data.get(4..8)?) as usize;
    let count = short(data.get(start..start.checked_add(2)?)?) as usize;
    let mut entries: Vec<[u8; 12]> = data.get(start + 2..start + 2 + count * 12)?
        .chunks_exact(12).map(|e| e.try_into().unwrap()).collect();
    let mut old = Vec::new();
    for &(tag, value) in fields {
        let mut new = [0; 12];
        new[..2].copy_from_slice(&put_short(tag));
        new[4..8].copy_from_slice(&put_long(1));
        match u16::try_from(value) {
            Ok(value) => { new[2..4].copy_from_slice(&put_short(3)); new[8..10].copy_from_slice(&put_short(value)); }
            Err(_) => { new[2..4].copy_from_slice(&put_short(4)); new[8..].copy_from_slice(&put_long(value)); }
        }
        let at = entries.iter().take_while(|e| short(&e[..]) < tag).count();
        if entries.get(at).is_some_and(|e| short(e) == tag) {
            let e = std::mem::replace(&mut entries[at], new);
            old.push(Some(if short(&e[2..]) == 3 { short(&e[8..]).into() } else { long(&e[8..]) }));
        } else {
            entries.insert(at, new);
            old.push(None);
        }
    }

    // The list of fields is written again at the end.
    let mut out = data.to_vec();
    if out.len() % 2 == 1 { out.push(0); }
    let list = u32::try_from(out.len()).ok()?;
    out.extend(put_short(u16::try_from(entries.len()).ok()?));
    out.extend(entries.concat());
    out.extend([0; 4]); // only the first picture is shown
    out[4..8].copy_from_slice(&put_long(list));
    Some((old, out))
}

/// The numbers of a TIFF file with 2, 4, 10, 12 or 14 bits for each: these are
/// packed without gaps, highest bit first, and each row starts at a new byte.
/// The decoder only reads whole bytes, so it is told that these are the pixels.
fn packed_tiff(data: &[u8], (w, h): (u32, u32), channels: usize, bits: u8, tile: Option<u32>) -> Result<Vec<f64>, String> {
    use tiff::{decoder::{Decoder, DecodingResult}, tags::Tag, TiffError};
    let failed = |e: TiffError| match e {
        TiffError::UnsupportedError(_) | TiffError::LimitsExceeded => UNSUPPORTED.to_string(),
        _ => DAMAGED.to_string(),
    };
    let row_bits = |width: u32| u64::from(width) * channels as u64 * u64::from(bits);
    let bytes = |width: u32| u32::try_from(row_bits(width).div_ceil(8)).map_err(|_| UNSUPPORTED.to_string());
    let mut fields = vec![(WIDTH, bytes(w)?), (BITS, 8), (PHOTOMETRIC, 1), (SAMPLES, 1)];
    if let Some(tile) = tile {
        if row_bits(tile) % 8 != 0 { return Err(UNSUPPORTED.into()); }
        fields.push((TILE_WIDTH, bytes(tile)?));
    }
    let (_, data) = with_tiff_fields(data, &fields).ok_or(UNSUPPORTED)?;
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(failed)?;
    // Rows as differences, colors in separate planes, or not plain numbers.
    for (tag, plain) in [(Tag::Predictor, 1), (Tag::PlanarConfiguration, 1), (Tag::SampleFormat, 1), (Tag::FillOrder, 1)] {
        let value = decoder.find_tag(tag).map_err(failed)?.map(|v| v.into_u32_vec()).transpose().map_err(failed)?;
        if value.is_some_and(|v| v.iter().any(|v| *v != plain)) { return Err(UNSUPPORTED.into()); }
    }
    let DecodingResult::U8(data) = decoder.read_image().map_err(failed)? else { return Err(UNSUPPORTED.into()) };
    let row = bytes(w)? as usize;
    if data.len() < row * h as usize { return Err(DAMAGED.into()); }
    let bits = bits as usize;
    Ok(data.chunks_exact(row).take(h as usize).flat_map(|row| (0..w as usize * channels).map(move |n| {
        let at = n * bits;
        let three = (0..3).fold(0u32, |all, i| all << 8 | u32::from(row.get(at / 8 + i).copied().unwrap_or(0)));
        f64::from(three >> (24 - bits - at % 8) & ((1 << bits) - 1))
    })).collect())
}

/// TIFF images that the `image` crate does not take: with a palette,
/// transparent gray, the colors of JPEG, 2 to 14 bits, or with 32 or 64 bits or floating point numbers per color, as scientific programs
/// write them. These have no fixed white: numbers that are not from 0 to 1
/// are spread from black to white.
fn other_tiff(mut data: Vec<u8>) -> Result<DynamicImage, String> {
    use tiff::{decoder::{Decoder, DecodingResult as R}, ColorType, TiffError};
    let failed = |e: TiffError| match e {
        TiffError::UnsupportedError(_) | TiffError::LimitsExceeded => UNSUPPORTED.to_string(),
        _ => DAMAGED.to_string(),
    };
    // What the numbers mean. The decoder insists on that field, and refuses
    // palettes: then it is told that 0 is black and more is lighter.
    const WHITE_IS_ZERO: Option<u32> = Some(0);
    const PALETTE: Option<u32> = Some(3);
    let mut meaning = None;
    if let Some((found, gray)) = with_tiff_fields(&data, &[(PHOTOMETRIC, 1)]) {
        meaning = found[0];
        if matches!(meaning, None | PALETTE) { data = gray; }
    }
    let packed = data.clone();
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(failed)?;
    let (w, h) = decoder.dimensions().map_err(failed)?;
    check_size(w, h)?;
    let color = decoder.colortype().map_err(failed)?;
    if meaning == PALETTE {
        let ColorType::Gray(bits @ (1 | 2 | 4 | 8)) = color else { return Err(UNSUPPORTED.into()) };
        // All reds, then all greens, then all blues.
        let palette = decoder.get_tag_u16_vec(tiff::tags::Tag::ColorMap).map_err(failed)?;
        let (bits, colors) = (bits as usize, palette.len() / 3);
        let R::U8(data) = decoder.read_image().map_err(failed)? else { return Err(UNSUPPORTED.into()) };
        let row = (w as usize * bits).div_ceil(8);
        if data.len() < row * h as usize { return Err(DAMAGED.into()); }
        // Some programs write colors from 0 to 255 instead of 65535.
        let shift = if palette.iter().all(|c| *c < 256) { 0 } else { 8 };
        return Ok(DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| {
            let bit = x as usize * bits;
            let byte = data[y as usize * row + bit / 8] as usize;
            let index = byte >> (8 - bits - bit % 8) & ((1 << bits) - 1);
            let part = |n: usize| if index < colors { (palette[n * colors + index] >> shift) as u8 } else { 0 };
            image::Rgba([part(0), part(1), part(2), 255])
        })));
    }
    let channels = match color {
        ColorType::Gray(_) => 1,
        ColorType::GrayA(_) | ColorType::Multiband { num_samples: 2, .. } => 2,
        ColorType::RGB(_) | ColorType::YCbCr(8) => 3,
        ColorType::RGBA(_) => 4,
        _ => return Err(UNSUPPORTED.into()),
    };
    // The decoder mixes up the two channels of transparent gray JPEG data.
    const JPEG: u32 = 7;
    if channels == 2 && decoder.get_tag_u32(tiff::tags::Tag::Compression).is_ok_and(|c| c == JPEG) {
        return Err(UNSUPPORTED.into());
    }
    let whole = |v: Vec<f64>, max: f64| (v, Some(max));
    let bits = color.bit_depth();
    let (values, max): (Vec<f64>, Option<f64>) = if matches!(bits, 2 | 4 | 10 | 12 | 14) && !matches!(color, ColorType::YCbCr(_)) {
        let tile = decoder.find_tag(tiff::tags::Tag::TileWidth).map_err(failed)?.map(|v| v.into_u32()).transpose().map_err(failed)?;
        let white = f64::from((1u32 << bits) - 1);
        let mut values = packed_tiff(&packed, (w, h), channels, bits, tile)?;
        // Cameras often use little of the range, which would look black.
        let brightest = values.iter().copied().fold(0.0, f64::max);
        let max = if channels == 1 && meaning != WHITE_IS_ZERO && brightest > 0.0 && brightest * 16.0 < white { brightest } else { white };
        if meaning == WHITE_IS_ZERO { values.iter_mut().for_each(|v| *v = white - *v); }
        whole(values, max)
    } else { match decoder.read_image().map_err(failed)? {
        R::U8(v) => whole(v.into_iter().map(f64::from).collect(), u8::MAX as f64),
        R::U16(v) => whole(v.into_iter().map(f64::from).collect(), u16::MAX as f64),
        R::U32(v) => whole(v.into_iter().map(f64::from).collect(), u32::MAX as f64),
        R::U64(v) => whole(v.into_iter().map(|n| n as f64).collect(), u64::MAX as f64),
        R::F16(v) => (v.into_iter().map(f64::from).collect(), None),
        R::F32(v) => (v.into_iter().map(f64::from).collect(), None),
        R::F64(v) => (v, None),
        R::I8(v) => (v.into_iter().map(f64::from).collect(), None),
        R::I16(v) => (v.into_iter().map(f64::from).collect(), None),
        R::I32(v) => (v.into_iter().map(f64::from).collect(), None),
        R::I64(v) => (v.into_iter().map(|n| n as f64).collect(), None),
    } };
    if values.len() < w as usize * h as usize * channels { return Err(DAMAGED.into()); }
    let (low, high) = match max {
        Some(max) => (0.0, max),
        None => {
            let finite = || values.iter().copied().filter(|v| v.is_finite());
            let (low, high) = (finite().fold(f64::INFINITY, f64::min), finite().fold(f64::NEG_INFINITY, f64::max));
            if low >= 0.0 && high <= 1.0 { (0.0, 1.0) } else { (low, high) }
        }
    };
    let byte = |v: f64| if high > low { ((v - low) / (high - low) * 255.0).round() as u8 } else { 0 };
    let ycbcr = |p: &[f64]| {
        let (y, cb, cr) = (p[0], p[1] - 128.0, p[2] - 128.0);
        [y + 1.402 * cr, y - 0.344136 * cb - 0.714136 * cr, y + 1.772 * cb].map(|v| v.round().clamp(0.0, 255.0) as u8)
    };
    let pixels = values.chunks_exact(channels).flat_map(|p| match channels {
        3 if matches!(color, ColorType::YCbCr(_)) => {
            let [r, g, b] = ycbcr(p);
            [r, g, b, 255]
        }
        1 | 2 => [byte(p[0]), byte(p[0]), byte(p[0]), p.get(1).map_or(255, |a| byte(*a))],
        _ => [byte(p[0]), byte(p[1]), byte(p[2]), p.get(3).map_or(255, |a| byte(*a))],
    });
    let pixels = pixels.take(w as usize * h as usize * 4).collect();
    RgbaImage::from_raw(w, h, pixels).map(DynamicImage::ImageRgba8).ok_or_else(|| DAMAGED.into())
}

/// The finished picture that Photoshop stores next to the layers.
fn psd(data: &[u8]) -> Result<DynamicImage, String> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: u64) -> Result<&'a [u8], String> {
            let n = usize::try_from(n).ok().filter(|n| *n <= self.0.len()).ok_or(DAMAGED)?;
            let (taken, rest) = self.0.split_at(n);
            self.0 = rest;
            Ok(taken)
        }
        fn number(&mut self, bytes: u64) -> Result<u64, String> {
            Ok(self.take(bytes)?.iter().fold(0, |n, b| n << 8 | *b as u64))
        }
    }

    let mut r = Reader(data);
    if r.take(4)? != b"8BPS" { return Err(DAMAGED.into()); }
    let large = r.number(2)? == 2; // PSB
    r.take(6)?;
    let (channels, h, w) = (r.number(2)? as usize, r.number(4)? as u32, r.number(4)? as u32);
    let (depth, mode) = (r.number(2)?, r.number(2)?);
    // The limits of the formats.
    if w.max(h) > if large { 300_000 } else { 30_000 } { return Err(DAMAGED.into()); }
    check_size(w, h)?;
    let colors = match mode {
        1 | 2 | 8 => 1, // gray, indexed, duotone
        3 => 3,
        4 => 4,
        _ => return Err("Photoshop images with this color mode cannot be shown.".into()),
    };
    if !matches!(depth, 8 | 16) { return Err(format!("Photoshop images with {depth} bits per channel cannot be shown.")); }
    if channels < colors { return Err(DAMAGED.into()); }

    let n = r.number(4)?;
    let palette = r.take(n)?;
    if mode == 2 && palette.len() < 768 { return Err(DAMAGED.into()); }
    let n = r.number(4)?;
    r.take(n)?;
    let wide = if large { 8 } else { 4 };
    let n = r.number(wide)?;
    // A negative number of layers: the channel after the colors is transparency.
    let layers = r.take(n)?;
    let count = layers.get(wide as usize..wide as usize + 2).map_or(0, |b| i16::from_be_bytes([b[0], b[1]]));
    let used = colors + usize::from(count < 0 && channels > colors);

    let (bytes, width, height) = ((depth / 8) as usize, w as usize, h as usize);
    let row = width * bytes;
    let mut planes: Vec<Vec<u8>> = Vec::new();
    match r.number(2)? {
        0 => for _ in 0..used { planes.push(r.take((row * height) as u64)?.to_vec()); },
        1 => {
            let size = if large { 4 } else { 2 };
            let lengths = r.take((channels * height * size) as u64)?;
            let mut lengths = lengths.chunks(size).map(|c| c.iter().fold(0u64, |n, b| n << 8 | *b as u64));
            for _ in 0..used {
                let mut plane = Vec::new();
                for line in 1..=height {
                    unpack(r.take(lengths.next().unwrap_or(0))?, &mut plane);
                    plane.resize(line * row, 0);
                }
                planes.push(plane);
            }
        }
        _ => return Err("Photoshop images with this compression cannot be shown.".into()),
    }

    let mut out = RgbaImage::new(w, h);
    for (i, pixel) in out.pixels_mut().enumerate() {
        // Of 16 bits the first 8 are enough for the screen.
        let v = |plane: usize| planes[plane][i * bytes];
        let ink = |plane: usize| (v(plane) as u16 * v(3) as u16 / 255) as u8;
        let [red, green, blue] = match mode {
            2 => [0, 256, 512].map(|at| palette[at + v(0) as usize]),
            3 => [v(0), v(1), v(2)],
            4 => [ink(0), ink(1), ink(2)],
            _ => [v(0); 3],
        };
        pixel.0 = [red, green, blue, if used > colors { v(colors) } else { 255 }];
    }
    Ok(DynamicImage::ImageRgba8(out))
}

/// PackBits: a count and that many bytes, or a negative count and one byte to repeat.
fn unpack(mut data: &[u8], out: &mut Vec<u8>) {
    while let [count, rest @ ..] = data {
        let count = *count as i8;
        let (from, times) = if count >= 0 { (count as usize + 1, 1) } else { (1, 1 - count as i32) };
        let from = from.min(rest.len());
        if count != -128 {
            for _ in 0..times { out.extend(&rest[..from]); }
            data = &rest[from..];
        } else {
            data = rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn psd_file(channels: u16, mode: u16, layers: &[u8], pixels: &[u8]) -> Vec<u8> {
        let mut f = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        f.extend(channels.to_be_bytes());
        f.extend([0, 0, 0, 1, 0, 0, 0, 2]); // 2 × 1
        f.extend([0, 8]);
        f.extend(mode.to_be_bytes());
        f.extend([0; 8]);
        f.extend((layers.len() as u32).to_be_bytes());
        f.extend(layers);
        f.extend(pixels);
        f
    }
    fn pixels(file: &[u8]) -> Vec<u8> { psd(file).unwrap().to_rgba8().into_raw() }

    #[test]
    fn photoshop_pictures() {
        assert_eq!(pixels(&psd_file(3, 3, &[], &[0, 0, 1, 2, 3, 4, 5, 6])), [1, 3, 5, 255, 2, 4, 6, 255]);
        // Compressed: a repeated byte, then two plain ones.
        let packed = [0, 1, 0, 2, 0, 3, 0, 2, 0xFF, 9, 1, 3, 4, 0xFF, 7];
        assert_eq!(pixels(&psd_file(3, 3, &[], &packed)), [9, 3, 7, 255, 9, 4, 7, 255]);
        // An extra channel is only transparency when the file says so.
        let with_extra = [0, 0, 1, 2, 3, 4, 5, 6, 0, 128];
        assert_eq!(pixels(&psd_file(4, 3, &[], &with_extra))[3], 255);
        assert_eq!(pixels(&psd_file(4, 3, &[0, 0, 0, 2, 0xFF, 0xFF], &with_extra))[3], 0);
        assert_eq!(pixels(&psd_file(4, 4, &[], &[0, 0, 255, 0, 255, 0, 255, 0, 255, 255])), [255, 255, 255, 255, 0, 0, 0, 255]);
        let good = psd_file(3, 3, &[], &[0, 0, 1, 2, 3, 4, 5, 6]);
        for n in 0..good.len() { assert!(psd(&good[..n]).is_err(), "{n}"); }
    }

    #[test]
    fn converts_what_the_webview_cannot_show() {
        let dir = tempfile::tempdir().unwrap();
        let tiff = dir.path().join("a.tiff");
        image::RgbImage::from_pixel(3, 2, image::Rgb([255, 0, 0])).save(&tiff).unwrap();
        let picture = load(&tiff, "tiff").unwrap();
        assert_eq!((picture.mime.as_str(), picture.size), ("image/png", Some((3, 2))));
        assert_eq!(image::load_from_memory(&picture.bytes).unwrap().to_rgb8().get_pixel(0, 0).0, [255, 0, 0]);
        // Floating point numbers, from -10 to 10.
        let deep = dir.path().join("deep.tif");
        let mut encoder = tiff::encoder::TiffEncoder::new(std::fs::File::create(&deep).unwrap()).unwrap();
        encoder.write_image::<tiff::encoder::colortype::Gray32Float>(3, 1, &[-10.0, 0.0, 10.0]).unwrap();
        let shown = image::load_from_memory(&load(&deep, "tif").unwrap().bytes).unwrap().to_luma8();
        assert_eq!(shown.into_raw(), [0, 128, 255]);
        // Two colors, one bit per pixel: 101.
        let mut file = b"II*\0\x08\0\0\0\x09\0".to_vec();
        for (tag, kind, count, value) in [(256u16, 3u16, 1u32, 3u32), (257, 3, 1, 1), (258, 3, 1, 1), (259, 3, 1, 1), (262, 3, 1, 3), (273, 4, 1, 134), (277, 3, 1, 1), (279, 4, 1, 1), (320, 3, 6, 122)] {
            file.extend([tag.to_le_bytes(), kind.to_le_bytes()].concat());
            file.extend([count.to_le_bytes(), value.to_le_bytes()].concat());
        }
        file.extend([0; 4]);
        for color in [0u16, 0xFFFF, 0, 0x8000, 0xFFFF, 0] { file.extend(color.to_le_bytes()); }
        file.push(0b1010_0000);
        let palette = dir.path().join("palette.tif");
        std::fs::write(&palette, file).unwrap();
        let shown = image::load_from_memory(&load(&palette, "tif").unwrap().bytes).unwrap().to_rgb8();
        assert_eq!(shown.into_raw(), [255, 128, 0, 0, 0, 255, 255, 128, 0]);
        // Three pixels of 12 bits, in both byte orders: black, middle, white.
        for little in [true, false] {
            let short = |n: u16| if little { n.to_le_bytes() } else { n.to_be_bytes() };
            let long = |n: u32| if little { n.to_le_bytes() } else { n.to_be_bytes() };
            let mut file = if little { b"II".to_vec() } else { b"MM".to_vec() };
            file.extend([&short(42)[..], &long(8), &short(8)].concat());
            for (tag, value) in [(256, 3), (257, 1), (258, 12), (259, 1), (262, 1), (273, 110), (277, 1), (279, 5)] {
                file.extend([&short(tag)[..], &short(4), &long(1), &long(value)].concat());
            }
            file.extend([0, 0, 0, 0, 0x00, 0x08, 0x00, 0xFF, 0xF0]);
            let packed = dir.path().join(format!("packed-{little}.tif"));
            std::fs::write(&packed, file).unwrap();
            let shown = image::load_from_memory(&load(&packed, "tif").unwrap().bytes).unwrap().to_luma8();
            assert_eq!(shown.into_raw(), [0, 128, 255]);
        }
        // The gray one without PhotometricInterpretation: it becomes an unknown field.
        let mut file = std::fs::read(&deep).unwrap();
        assert_eq!(with_tiff_fields(&file, &[(PHOTOMETRIC, 1)]).unwrap().0, [Some(1)]);
        let at = file.windows(4).position(|w| w == [6, 1, 3, 0]).unwrap();
        file[at..at + 2].copy_from_slice(&[7, 1]);
        std::fs::write(&deep, file).unwrap();
        let shown = image::load_from_memory(&load(&deep, "tif").unwrap().bytes).unwrap().to_luma8();
        assert_eq!(shown.into_raw(), [0, 128, 255]);
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::new(20, 20).write_to(&mut png, ImageFormat::Png).unwrap();
        let png = png.into_inner();
        assert!(!is_damaged(&png, "png") && is_damaged(&png[..png.len() - 20], "png"));
        for ext in ["tif", "jxl", "psd", "heic"] {
            let bad = dir.path().join(format!("bad.{ext}"));
            std::fs::write(&bad, b"nothing").unwrap();
            assert_eq!(load(&bad, ext).err().as_deref(), Some(DAMAGED), "{ext}");
        }
    }
}
