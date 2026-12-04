//! Text recognition, using the OCR engine Windows already ships.
//!
//! Why this and not a bundled model: `Windows.Media.Ocr` is a few-millisecond
//! native call with no download, no runtime, and no 80 MB of ONNX next to the
//! binary. It is good at HUD-scale text — and the design's own feasibility work
//! established that reading the *word* beats correlating pixels, because a
//! correlation matcher cannot tell one bright text block from another in a busy
//! frame.
//!
//! The other half of making this fast is not calling it: the pipeline's change
//! gate means OCR runs on a handful of settled frames per pop-up, not 12 times a
//! second.

use doubloon_core::vision::{Frame, PxRect};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Security::Cryptography::CryptographicBuffer;

/// One recognized line with its box in frame pixels. The Scan tab draws these
/// over the captured image, so a bad read is visible instead of mysterious.
#[derive(Clone, Debug)]
pub struct TextLine {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub struct Ocr {
    engine: OcrEngine,
    pub language: String,
}

impl Ocr {
    /// Create an engine for `language` if the machine has that recognizer, else
    /// for the user's profile languages, else for anything installed.
    pub fn new(language: Option<&str>) -> Result<Ocr, String> {
        crate::ocr::init_apartment();
        let mut chosen: Option<(OcrEngine, String)> = None;

        if let Some(want) = language {
            if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
                for lang in langs {
                    let tag = lang
                        .LanguageTag()
                        .map(|t| t.to_string())
                        .unwrap_or_default();
                    if tag.eq_ignore_ascii_case(want) || tag.starts_with(want) {
                        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                            chosen = Some((engine, tag));
                            break;
                        }
                    }
                }
            }
        }

        if chosen.is_none() {
            if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
                chosen = Some((engine, "user profile".to_string()));
            }
        }

        if chosen.is_none() {
            if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
                for lang in langs {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                        let tag = lang
                            .LanguageTag()
                            .map(|t| t.to_string())
                            .unwrap_or_default();
                        chosen = Some((engine, tag));
                        break;
                    }
                }
            }
        }

        match chosen {
            Some((engine, language)) => Ok(Ocr { engine, language }),
            None => Err(
                "no OCR recognizer is installed. Settings → Time & Language → Language → \
                 add English (United States) with its optional OCR pack."
                    .into(),
            ),
        }
    }

    pub fn max_dimension() -> i32 {
        OcrEngine::MaxImageDimension().unwrap_or(2600) as i32
    }

    /// Recognize the text in a BGRA frame.
    pub fn read(&self, frame: &Frame) -> Result<String, String> {
        let result = self.recognize(frame)?;
        let text = result.Text().map_err(|e| format!("Text: {e}"))?;
        Ok(text.to_string())
    }

    /// Recognize a frame and keep each line's box, for the screen reader.
    pub fn read_lines(&self, frame: &Frame) -> Result<Vec<TextLine>, String> {
        let result = self.recognize(frame)?;
        let lines = result.Lines().map_err(|e| format!("Lines: {e}"))?;
        let mut out = Vec::new();
        for line in lines {
            let text = line.Text().map(|t| t.to_string()).unwrap_or_default();
            let text = text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            if let Ok(words) = line.Words() {
                for word in words {
                    if let Ok(r) = word.BoundingRect() {
                        x0 = x0.min(r.X);
                        y0 = y0.min(r.Y);
                        x1 = x1.max(r.X + r.Width);
                        y1 = y1.max(r.Y + r.Height);
                    }
                }
            }
            if x0 == f32::MAX {
                continue;
            }
            out.push(TextLine {
                text,
                x: x0.max(0.0) as i32,
                y: y0.max(0.0) as i32,
                w: (x1 - x0).max(1.0) as u32,
                h: (y1 - y0).max(1.0) as u32,
            });
        }
        Ok(out)
    }

    fn recognize(&self, frame: &Frame) -> Result<OcrResult, String> {
        let w = frame.w as i32;
        let h = frame.h as i32;
        if w <= 0 || h <= 0 {
            return Err("empty frame".into());
        }
        if w > Self::max_dimension() || h > Self::max_dimension() {
            return Err(format!(
                "frame {w}×{h} exceeds the OCR engine's {}px limit",
                Self::max_dimension()
            ));
        }

        let buffer = CryptographicBuffer::CreateFromByteArray(&frame.bgra)
            .map_err(|e| format!("CreateFromByteArray: {e}"))?;
        // Alpha is forced to 255 by the capturer, and `Ignore` stops the engine
        // treating the region as transparent.
        // windows-rs 0.58's four-argument form takes the alpha mode from the
        // pixel format's defaults; the capturer already forced alpha to 255.
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)
            .map_err(|e| format!("CreateCopyFromBuffer: {e}"))?;

        self.engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("RecognizeAsync: {e}"))?
            .get()
            .map_err(|e| format!("Recognize: {e}"))
    }
}

/// One OCR pass over a small region, upscaled so HUD-sized text is legible,
/// keeping each line's box relative to that region.
///
/// This is the live reader: it reads the notification column every time the band
/// changes, so it must stay a single pass. The factor is lowered when the
/// upscaled region would exceed the engine's image limit — a 1440p client area
/// would otherwise fail every read rather than read at a smaller factor.
pub fn read_region(ocr: &Ocr, frame: &Frame, scale: u32) -> Result<Vec<TextLine>, String> {
    let max = Ocr::max_dimension().max(640) as i64;
    let mut factor = scale.max(1);
    while factor > 1
        && (frame.w as i64 * factor as i64 > max || frame.h as i64 * factor as i64 > max)
    {
        factor -= 1;
    }
    let upscaled = (factor > 1).then(|| frame.scaled(factor));
    let input = upscaled.as_ref().unwrap_or(frame);
    let lines = ocr.read_lines(input)?;
    Ok(lines
        .into_iter()
        .map(|l| TextLine {
            text: l.text,
            x: l.x / factor as i32,
            y: l.y / factor as i32,
            w: (l.w / factor).max(1),
            h: (l.h / factor).max(1),
        })
        .collect())
}

/// Whole-screen OCR: one pass over the frame, then 2× tiles for the small text.
///
/// The recognizer is good at text it can see at a sensible glyph height, and a
/// 1080p HUD does not offer that at native size. So the screen is read twice:
/// once whole (which keeps large centred text such as a chest pop-up intact) and
/// once in tiles (which picks up the small quest, locker and menu text). Lines
/// the whole pass already found are not repeated. This is the reader behind both
/// the Scan tab and `doubloon-eye`; only a settled screen pays for it.
pub fn read_screen(ocr: &Ocr, frame: &Frame) -> Result<Vec<TextLine>, String> {
    let max = Ocr::max_dimension().max(640) as usize;
    let mut factor = 1usize;
    while frame.w / factor > max || frame.h / factor > max {
        factor += 1;
    }
    let whole = frame.downscaled(factor);
    let mut lines: Vec<TextLine> = ocr
        .read_lines(&whole)?
        .into_iter()
        .map(|l| TextLine {
            text: l.text,
            x: l.x * factor as i32,
            y: l.y * factor as i32,
            w: l.w * factor as u32,
            h: l.h * factor as u32,
        })
        .collect();

    const SCALE: u32 = 2;
    let tile = (max / SCALE as usize).max(320);
    let cols = frame.w.div_ceil(tile);
    let rows = frame.h.div_ceil(tile);
    // A monster surface (8K) would be dozens of passes; the whole-frame read is
    // the honest fallback rather than a scan that takes seconds.
    if (frame.w > tile || frame.h > tile) && cols * rows <= 12 {
        for row in 0..rows {
            for col in 0..cols {
                let x = col * tile;
                let y = row * tile;
                let w = tile.min(frame.w.saturating_sub(x));
                let h = tile.min(frame.h.saturating_sub(y));
                if w < 40 || h < 20 {
                    continue;
                }
                let crop = frame.crop(PxRect {
                    x: x as i32,
                    y: y as i32,
                    w: w as i32,
                    h: h as i32,
                });
                for l in ocr.read_lines(&crop.scaled(SCALE))? {
                    let found = TextLine {
                        text: l.text,
                        x: x as i32 + l.x / SCALE as i32,
                        y: y as i32 + l.y / SCALE as i32,
                        w: (l.w / SCALE).max(1),
                        h: (l.h / SCALE).max(1),
                    };
                    // The whole pass already has this one, usually with the
                    // complete line rather than a tile's half of it.
                    let seen = lines
                        .iter()
                        .any(|o| (o.x - found.x).abs() <= 18 && (o.y - found.y).abs() <= 14);
                    if !seen {
                        lines.push(found);
                    }
                }
            }
        }
    }
    lines.sort_by(|a, b| a.y.cmp(&b.y).then(a.x.cmp(&b.x)));
    Ok(lines)
}

/// WinRT needs an apartment on *every* calling thread, not once per process.
/// The live worker and each HTTP request thread both call this; a process-wide
/// `Once` left the second thread uninitialised and its OCR failed.
pub fn init_apartment() {
    use std::cell::Cell;
    thread_local! {
        static READY: Cell<bool> = const { Cell::new(false) };
    }
    READY.with(|ready| {
        if !ready.get() {
            // RPC_E_CHANGED_MODE (0x80010106) is fine: someone already picked STA.
            unsafe {
                let _ = crate::sys::CoInitializeEx(std::ptr::null(), 0x2);
            }
            ready.set(true);
        }
    });
}

/// The recognizer languages installed on this machine, for `selftest`.
pub fn available_languages() -> Vec<String> {
    init_apartment();
    match OcrEngine::AvailableRecognizerLanguages() {
        Ok(langs) => langs
            .into_iter()
            .filter_map(|l| l.LanguageTag().ok().map(|t| t.to_string()))
            .collect(),
        Err(_) => Vec::new(),
    }
}
