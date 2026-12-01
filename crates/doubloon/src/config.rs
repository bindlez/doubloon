//! On-disk configuration and the paths the app owns.

use std::path::{Path, PathBuf};

use doubloon_core::vision::NormRect;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub roi: NormRect,
    /// Capture (and therefore read) rate. 3 Hz is deliberate: a chest pop-up
    /// lives for seconds, so three reads a second still sees it eight times,
    /// and every extra hertz costs a full OCR pass (~12 ms at 2×).
    pub fps: u32,
    /// Minimum gap between OCR reads. A changed frame is read; this only stops
    /// a 60 fps scene from asking for 60 reads a second. (It used to mean "wait
    /// for stillness", which never happened during play.)
    pub settle_ms: u64,
    /// Floor between counted chests. The debouncer's real rule is "one per
    /// pop-up episode"; this only stops two reads of one burst from counting.
    pub cooldown_ms: u64,
    pub overlay: bool,
    pub corner: Corner,
    pub offset: i32,
    pub port: u16,
    pub open_browser: bool,
    /// Explicit window title/class/exe substring; `None` auto-detects Fortnite.
    pub window: Option<String>,
    pub ocr_language: Option<String>,
    /// Upscale factor fed to the OCR engine. HUD text is small; 2× is enough
    /// for the word CHEST while keeping a read under ~10 ms.
    pub ocr_scale: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            roi: NormRect::default(),
            fps: 3,
            settle_ms: 160,
            cooldown_ms: 800,
            overlay: true,
            corner: Corner::TopRight,
            offset: 18,
            port: 8477,
            open_browser: true,
            window: None,
            ocr_language: None,
            ocr_scale: 2,
        }
    }
}

impl Config {
    pub fn sanitised(mut self) -> Config {
        self.fps = self.fps.clamp(1, 60);
        self.settle_ms = self.settle_ms.clamp(40, 2_000);
        self.cooldown_ms = self.cooldown_ms.clamp(500, 10_000);
        self.ocr_scale = self.ocr_scale.clamp(1, 5);
        self.offset = self.offset.clamp(0, 400);
        // An empty needle matches every top-level window. "No filter" has to be
        // None, not a blank string.
        if let Some(w) = &self.window {
            let trimmed = w.trim();
            self.window = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if self.roi.validate().is_err() {
            self.roi = NormRect::default();
        }
        self
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
}

impl Paths {
    /// `DOUBLOON_HOME` wins, so tests and a portable install never touch
    /// `%LOCALAPPDATA%`.
    pub fn discover() -> Paths {
        if let Ok(home) = std::env::var("DOUBLOON_HOME") {
            let dir = PathBuf::from(home);
            let _ = std::fs::create_dir_all(&dir);
            return Paths { dir };
        }
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        let dir = base.join("Doubloon");
        let _ = std::fs::create_dir_all(&dir);
        Paths { dir }
    }

    pub fn ledger(&self) -> PathBuf {
        self.dir.join("ledger.jsonl")
    }

    pub fn config(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    pub fn schedule(&self) -> PathBuf {
        self.dir.join("schedule.json")
    }
}

/// Load the config, keeping the user's file if it is merely wrong. A tracker
/// that silently overwrites a config after a typo has lost the user's work.
pub fn load(path: &Path) -> (Config, Vec<String>) {
    let mut warnings = Vec::new();
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Config>(&text) {
            Ok(cfg) => (cfg.sanitised(), warnings),
            Err(e) => {
                warnings.push(format!(
                    "{} is not valid JSON ({e}); using defaults and leaving the file alone",
                    path.display()
                ));
                (Config::default(), warnings)
            }
        },
        Err(_) => (Config::default(), warnings),
    }
}

pub fn save(path: &Path, cfg: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(cfg)?)?;
    if path.exists() {
        let _ = std::fs::copy(path, path.with_extension("json.bak"));
        std::fs::remove_file(path)?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let c = Config::default().sanitised();
        assert!(c.fps >= 1 && c.fps <= 60);
        assert!(c.roi.validate().is_ok());
    }

    #[test]
    fn nonsense_is_clamped_not_accepted() {
        let c = Config {
            fps: 5_000,
            settle_ms: 1,
            cooldown_ms: 0,
            ocr_scale: 99,
            roi: NormRect { x: 2.0, y: 0.0, w: 0.5, h: 0.5 },
            ..Config::default()
        }
        .sanitised();
        assert_eq!(c.fps, 60);
        assert_eq!(c.settle_ms, 40);
        assert_eq!(c.cooldown_ms, 500);
        assert_eq!(c.ocr_scale, 5);
        assert_eq!(c.roi, NormRect::default(), "a bad ROI falls back, not to zero");
    }
}
