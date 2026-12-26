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
    if !matches!(ext, "tif" | "tiff" | "jxl" | "psd" | "psb" | "heic" | "heif") {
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
    let damaged = |_| DAMAGED.to_string();
    if matches!(ext, "heic" | "heif") {
        let bytes = heif_to_png(path)?;
        let size = image::ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png).into_dimensions().ok();
        return Ok(Picture { mime: "image/png".into(), bytes, size, damaged: false });
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let picture = match ext {
        "psd" | "psb" => psd(&data)?,
        "jxl" => {
            let decoder = jxl_oxide::integration::JxlDecoder::new(Cursor::new(data)).map_err(damaged)?;
            let (w, h) = image::ImageDecoder::dimensions(&decoder);
            check_size(w, h)?;
            DynamicImage::from_decoder(decoder).map_err(damaged)?
        }
        _ => image::load_from_memory_with_format(&data, ImageFormat::Tiff).map_err(damaged)?,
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

/// HEVC is patented, so its decoder is left to the system.
fn heif_to_png(path: &Path) -> Result<Vec<u8>, String> {
    // Too short for a picture: do not ask to install a program for it.
    if std::fs::metadata(path).map_or(0, |m| m.len()) < 100 {
        return Err(DAMAGED.into());
    }
    let output = books::temp_output("png");
    let mut command;
    if let Some(sips) = books::installed(&["/usr/bin/sips"]) {
        command = std::process::Command::new(sips);
        command.args(["-s", "format", "png"]).arg(path).arg("--out").arg(&output);
    } else {
        let heif = books::installed(&["heif-dec", "heif-convert", "heif-dec.exe", "heif-convert.exe"])
            .ok_or("Showing HEIC images needs heif-dec (on Ubuntu: sudo apt install libheif-examples), which is not installed.")?;
        command = std::process::Command::new(heif);
        command.arg(path).arg(&output);
    }
    books::convert(command, &output, Duration::from_secs(60)).map_err(|_| DAMAGED.into())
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
