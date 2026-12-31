//! Pure-Rust optional PII sidecar for Enquadre: runs `newmean-ai/pii-small` Q4 NER via
//! `rten` + Hugging Face `tokenizers`, QR and 1D barcode detection via `rxing`, and optional
//! per-character OCR quads via `qppocr` (reusing PaddleOCR `small/` models when installed).
//!
//! Protocol: reads one newline-terminated JSON header on stdin followed by `png_bytes` raw
//! PNG bytes, then writes one JSON response on stdout and exits so idle RAM returns to zero.

mod ner;
mod ocr;
mod qr;

use ner::NerSpanOut;
use ocr::OcrOut;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;

const PROTOCOL_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct Request {
    version: u32,
    model_dir: Option<String>,
    paddle_models: Option<String>,
    text: Option<String>,
    png_bytes: usize,
    #[serde(default = "default_true")]
    detect_qr: bool,
}

#[derive(Serialize)]
struct Response {
    ocr: Option<OcrOut>,
    ner_spans: Vec<NerSpanOut>,
    qr_boxes: Vec<[f32; 4]>,
}

fn main() {
    if let Err(err) = run() {
        let _ = writeln!(io::stderr(), "{err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut header_line = String::new();
    reader
        .read_line(&mut header_line)
        .map_err(|e| format!("Failed to read request header: {e}"))?;
    let req: Request = serde_json::from_str(header_line.trim())
        .map_err(|e| format!("Invalid request header: {e}"))?;
    if req.version != PROTOCOL_VERSION {
        return Err(format!(
            "Unsupported protocol version {} (expected {PROTOCOL_VERSION})",
            req.version
        ));
    }

    let mut png = vec![0u8; req.png_bytes];
    reader
        .read_exact(&mut png)
        .map_err(|e| format!("Failed to read PNG payload: {e}"))?;

    let rgba = if png.is_empty() {
        None
    } else {
        Some(
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .map_err(|e| format!("Failed to decode PNG: {e}"))?
                .into_rgba8(),
        )
    };

    let mut ocr_out = None;
    let mut ner_text = req.text;

    if let (Some(paddle_dir), Some(img)) = (req.paddle_models.as_deref(), rgba.as_ref()) {
        let ocr = ocr::run_qppocr(Path::new(paddle_dir), img)?;
        if ner_text.is_none() {
            ner_text = Some(ocr::flatten_ocr_text(&ocr));
        }
        ocr_out = Some(ocr);
    }

    let qr_boxes = if req.detect_qr {
        rgba.as_ref().map(qr::detect_barcode_boxes).unwrap_or_default()
    } else {
        Vec::new()
    };

    let ner_spans = match (req.model_dir.as_deref(), ner_text.as_deref()) {
        (Some(model_dir), Some(text)) if !text.trim().is_empty() => {
            ner::run_ner(Path::new(model_dir), text)?
        }
        _ => Vec::new(),
    };

    let response = Response {
        ocr: ocr_out,
        ner_spans,
        qr_boxes,
    };
    let stdout = io::stdout();
    let mut out = stdout.lock();
    serde_json::to_writer(&mut out, &response).map_err(|e| format!("Serialize error: {e}"))?;
    out.write_all(b"\n").map_err(|e| format!("Write error: {e}"))?;
    out.flush().map_err(|e| format!("Flush error: {e}"))?;
    Ok(())
}
