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

use doubloon_core::vision::Frame;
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
                    let tag = lang.LanguageTag().map(|t| t.to_string()).unwrap_or_default();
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
                        let tag = lang.LanguageTag().map(|t| t.to_string()).unwrap_or_default();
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
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            w,
            h,
        )
        .map_err(|e| format!("CreateCopyFromBuffer: {e}"))?;

        self.engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("RecognizeAsync: {e}"))?
            .get()
            .map_err(|e| format!("Recognize: {e}"))
    }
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
