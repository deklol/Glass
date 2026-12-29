//! Offline comparison of two local PNG sequences. Write only anonymous metrics
//! to stdout. Exit 0 for equality, 1 for a difference and 2 for invalid input.

use glass_platform::files::{FileKind, local_directory, open_file};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, CLSID_WICPngDecoder, GUID_WICPixelFormat32bppRGBA,
        IWICBitmapDecoder, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
};

type Checked<T> = Result<T, &'static str>;
type Report = (u8, Value);

fn names(dir: &Path) -> Checked<Vec<OsString>> {
    local_directory(dir).map_err(|_| "directory")?;
    let mut names = Vec::new();
    for (i, entry) in fs::read_dir(dir).map_err(|_| "directory")?.enumerate() {
        if i >= 4096 {
            return Err("entry_limit");
        }
        let name = entry.map_err(|_| "directory")?.file_name();
        if Path::new(&name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            if names.len() >= 2048 {
                return Err("frame_limit");
            }
            names.push(name);
        }
    }
    if names.is_empty() {
        return Err("no_png");
    }
    names.sort_unstable();
    Ok(names)
}

// Check allocation limits before invoking WIC. APNG and 16-bit samples would
// lose frames or precision when decoded as a single RGBA8 image.
fn png_size(bytes: &[u8]) -> Option<[u32; 2]> {
    let header = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let w = u32::from_be_bytes(header.get(..4)?.try_into().ok()?);
    let h = u32::from_be_bytes(header.get(4..8)?.try_into().ok()?);
    if !matches!(header.get(8)?, 1 | 2 | 4 | 8)
        || w.min(h) == 0
        || w.max(h) > 8192
        || w * h > 4096 * 2160
    {
        return None;
    }
    let mut chunks = header.get(17..)?;
    loop {
        let len = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
        let kind = chunks.get(4..8)?;
        chunks = chunks.get(len.checked_add(12)?..)?;
        match kind {
            b"acTL" => return None,
            b"IEND" => return (len == 0 && chunks.is_empty()).then_some([w, h]),
            _ => {}
        }
    }
}

struct Frame {
    size: [u32; 2],
    rgba: Vec<u8>,
}

fn buffer(len: usize) -> Checked<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| "memory")?;
    bytes.resize(len, 0);
    Ok(bytes)
}

fn read_frame(factory: &IWICImagingFactory, path: &Path) -> Checked<Frame> {
    let (mut file, len) = open_file(path, FileKind::Picture).map_err(|_| "file")?;
    if len > 40 * 1024 * 1024 {
        return Err("byte_limit");
    }
    let mut bytes = buffer(len as usize)?;
    file.read_exact(&mut bytes).map_err(|_| "read")?;
    let size = png_size(&bytes).ok_or("png_header")?;
    // SAFETY: The apartment and bytes outlive the decoder and converter. WIC
    // sees a bounded in-memory stream, and dimensions are checked again before
    // allocating a single straight RGBA8 frame. No scaling or colour transform.
    unsafe {
        let stream = factory.CreateStream().map_err(|_| "stream")?;
        stream.InitializeFromMemory(&bytes).map_err(|_| "stream")?;
        let decoder: IWICBitmapDecoder =
            CoCreateInstance(&CLSID_WICPngDecoder, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| "codec")?;
        decoder
            .Initialize(&stream, WICDecodeMetadataCacheOnDemand)
            .map_err(|_| "png")?;
        if decoder.GetFrameCount().map_err(|_| "png")? != 1 {
            return Err("not_single_frame");
        }
        let frame = decoder.GetFrame(0).map_err(|_| "png")?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).map_err(|_| "png")?;
        if [w, h] != size {
            return Err("png_size");
        }
        let converter = factory.CreateFormatConverter().map_err(|_| "converter")?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|_| "format")?;
        let mut rgba = buffer((4 * w * h) as usize)?;
        converter
            .CopyPixels(std::ptr::null(), 4 * w, &mut rgba)
            .map_err(|_| "decode")?;
        Ok(Frame { size, rgba })
    }
}

#[derive(Default)]
struct Difference {
    pixels: u64,
    changed: u64,
    error: u64,
    bounds: Option<[u32; 4]>,
}

impl Difference {
    fn include(&mut self, rect: [u32; 4]) {
        let [x, y, right, bottom] = rect;
        let b = self.bounds.get_or_insert(rect);
        *b = [x.min(b[0]), y.min(b[1]), right.max(b[2]), bottom.max(b[3])];
    }

    fn add(&mut self, frame: &Self) {
        self.pixels += frame.pixels;
        self.changed += frame.changed;
        self.error += frame.error;
        if let Some(bounds) = frame.bounds {
            self.include(bounds);
        }
    }

    fn metrics(&self) -> Value {
        json!({
            "pixels": self.pixels, "changed_pixels": self.changed,
            "mean_absolute_error": self.error as f64 / (self.pixels * 4) as f64,
            "bounds": self.bounds,
        })
    }
}

fn difference(reference: &Frame, actual: &Frame) -> Option<Difference> {
    if reference.size != actual.size {
        return None;
    }
    let [w, h] = reference.size;
    let mut diff = Difference {
        pixels: u64::from(w * h),
        ..Default::default()
    };
    let stride = 4 * w as usize;
    let rows = reference
        .rgba
        .chunks_exact(stride)
        .zip(actual.rgba.chunks_exact(stride));
    for (y, (left, right)) in rows.enumerate() {
        if left == right {
            continue;
        }
        let pixels = left.as_chunks::<4>().0.iter().zip(right.as_chunks::<4>().0);
        for (x, (a, b)) in pixels.enumerate() {
            if a != b {
                let (x, y) = (x as u32, y as u32);
                diff.include([x, y, x + 1, y + 1]);
                diff.changed += 1;
                diff.error += a
                    .iter()
                    .zip(b)
                    .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                    .sum::<u64>();
            }
        }
    }
    Some(diff)
}

fn invalid(reason: &'static str, index: Option<usize>) -> Report {
    (2, json!({"status":"invalid","reason":reason,"index":index}))
}

fn compare(
    reference: &[OsString],
    actual: &[OsString],
    mut pair: impl FnMut(&OsString) -> Checked<(Frame, Frame)>,
) -> Report {
    if reference != actual {
        let index = reference
            .iter()
            .zip(actual)
            .take_while(|(a, b)| a == b)
            .count();
        return (
            1,
            json!({
                "status":"mismatch", "reason":"frame_names", "index":index,
                "reference_frames":reference.len(), "actual_frames":actual.len(),
            }),
        );
    }
    let mut total = Difference::default();
    let mut changes = Vec::new();
    for (index, name) in reference.iter().enumerate() {
        let (a, b) = match pair(name) {
            Ok(frames) => frames,
            Err(reason) => return invalid(reason, Some(index)),
        };
        let Some(diff) = difference(&a, &b) else {
            return (
                1,
                json!({
                    "status":"mismatch", "reason":"frame_size", "index":index,
                    "reference_size":a.size, "actual_size":b.size,
                }),
            );
        };
        if diff.changed != 0 {
            let mut metrics = diff.metrics();
            metrics["index"] = json!(index);
            metrics["size"] = json!(a.size);
            changes.push(metrics);
        }
        total.add(&diff);
    }
    let mut report = total.metrics();
    report["status"] = json!(if changes.is_empty() {
        "match"
    } else {
        "mismatch"
    });
    report["frames"] = json!(reference.len());
    report["differences"] = Value::Array(changes);
    (u8::from(total.changed > 0), report)
}

fn run() -> Checked<Report> {
    let mut args = env::args_os().skip(1);
    let (Some(a), Some(b), None) = (args.next(), args.next(), args.next()) else {
        return Err("arguments");
    };
    let (a, b) = (Path::new(&a), Path::new(&b));
    let (reference, actual) = (names(a)?, names(b)?);
    // SAFETY: The command owns its apartment. Drop the factory and all frame
    // objects on this thread before balancing successful initialisation.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| "com")?;
        let factory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER);
        let report = factory.map(|factory| {
            compare(&reference, &actual, |name| {
                Ok((
                    read_frame(&factory, &a.join(name))?,
                    read_frame(&factory, &b.join(name))?,
                ))
            })
        });
        CoUninitialize();
        report.map_err(|_| "wic")
    }
}

fn main() -> ExitCode {
    let (code, report) = run().unwrap_or_else(|reason| invalid(reason, None));
    match writeln!(io::stdout().lock(), "{report}") {
        Ok(()) => code.into(),
        Err(_) => 2.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            size: [2, 2],
            rgba: vec![0; 16],
        }
    }

    #[test]
    fn identical_frames_have_no_damage_region() {
        let names = ["private.png".into()];
        let (code, report) = compare(&names, &names, |_| Ok((frame(), frame())));
        assert_eq!(code, 0);
        assert_eq!(report["status"], "match");
        assert_eq!(report["changed_pixels"], 0);
        assert_eq!(report["mean_absolute_error"], 0.);
        assert!(report["bounds"].is_null());
        assert_eq!(report["differences"], json!([]));
    }

    #[test]
    fn count_changed_pixels_once_and_include_alpha_and_unchanged_frames_in_the_mean() {
        let names = ["a.png".into(), "b.png".into(), "private.png".into()];
        let (code, report) = compare(&names, &names, |name| {
            let mut b = frame();
            if name == "b.png" {
                b.rgba[4..7].copy_from_slice(&[3, 4, 5]);
            } else if name == "private.png" {
                b.rgba[11] = 12;
            }
            Ok((frame(), b))
        });
        assert_eq!(code, 1);
        assert_eq!(report["frames"], 3);
        assert_eq!(report["changed_pixels"], 2);
        assert_eq!(report["mean_absolute_error"], 0.5);
        assert_eq!(report["bounds"], json!([0, 0, 2, 2]));
        assert_eq!(report["differences"][0]["index"], 1);
        assert_eq!(report["differences"][0]["bounds"], json!([1, 0, 2, 1]));
        assert_eq!(report["differences"][1]["bounds"], json!([0, 1, 1, 2]));
        assert!(!report.to_string().contains("private"));
    }

    #[test]
    fn names_and_sizes_must_match_and_invalid_files_never_count_as_differences() {
        let names = ["private.png".into()];
        for other in [
            vec!["PRIVATE.png".into()],
            vec!["private.png".into(), "z.png".into()],
        ] {
            let (code, report) = compare(&names, &other, |_| unreachable!());
            assert_eq!(code, 1);
            assert_eq!(report["reason"], "frame_names");
            assert!(!report.to_string().contains(".png"));
        }
        let (code, report) = compare(&names, &names, |_| {
            Ok((
                frame(),
                Frame {
                    size: [1, 4],
                    ..frame()
                },
            ))
        });
        assert_eq!(code, 1);
        assert_eq!(report["reason"], "frame_size");
        let (code, report) = compare(&names, &names, |_| Err("decode"));
        assert_eq!(code, 2);
        assert_eq!(report["index"], 0);
        assert_eq!(report["reason"], "decode");
    }

    #[test]
    fn validate_container_limits_before_wic_decodes_pixels() {
        // Header-only fixtures. WIC separately validates pixel data and encoding.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x10\0\0\0\x08\x70\x08\x06\0\0\0....\0\0\0\0IEND....".to_vec();
        assert_eq!(png_size(&png), Some([4096, 2160]));
        assert_eq!(png_size(&png[..32]), None);
        png[23] += 1;
        assert_eq!(png_size(&png), None);
        png[23] -= 1;
        png[24] = 16;
        assert_eq!(png_size(&png), None);
        png[24] = 8;
        png.splice(33..33, *b"\0\0\0\x08acTL............");
        assert_eq!(png_size(&png), None);
        png[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(png_size(&png), None);
    }
}
