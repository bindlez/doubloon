//! The Windows half of Doubloon, shared by the dashboard binary and `doubloon-eye`.
//!
//! Only the pieces that are safe to share live here: window discovery and
//! capture, config, the WinRT OCR wrapper, the reader that consumes the eye's
//! `latest.json`, and the hand-written bindings. The dashboard's loop, server and
//! ledger stay in the `doubloon` binary, so the eye links nothing it does not
//! call.

pub mod capture;
pub mod captures;
pub mod config;
pub mod feed;
pub mod ocr;
pub mod sys;
