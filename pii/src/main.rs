//! Pure-Rust optional PII sidecar for Enquadre: runs `newmean-ai/pii-small` Q4 NER via
//! `rten` + Hugging Face `tokenizers`, QR detection via `rxing`, and optional per-character
//! OCR quads via `qppocr` (reusing PaddleOCR `small/` models when installed).
//!
//! Protocol: reads one newline-terminated JSON header on stdin followed by `png_bytes` raw
//! PNG bytes, then writes one JSON response on stdout and exits so idle RAM returns to zero.

use image::RgbaImage;
use rten::ModelOptions;
use rten_tensor::{NdTensor, prelude::*};
use rxing::multi::MultipleBarcodeReader;
use rxing::{BinaryBitmap, DecodeHints, Luma8LuminanceSource, common::HybridBinarizer};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use tokenizers::EncodeOptions;

#[derive(Deserialize)]
struct Request {
    #[allow(dead_code)]
    version: u32,
    model_dir: Option<String>,
    paddle_models: Option<String>,
    text: Option<String>,
    png_bytes: usize,
}

#[derive(Serialize)]
struct Response {
    ocr: Option<OcrOut>,
    ner_spans: Vec<NerSpanOut>,
    qr_boxes: Vec<[f32; 4]>,
}

#[derive(Serialize)]
struct OcrOut {
    width: u32,
    height: u32,
    lines: Vec<OcrLineOut>,
}

#[derive(Serialize)]
struct OcrLineOut {
    text: String,
    bbox: [f32; 4],
    confidence: Option<f32>,
    words: Vec<OcrWordOut>,
}

#[derive(Serialize)]
struct OcrWordOut {
    text: String,
    bbox: [f32; 4],
    confidence: Option<f32>,
    chars: Vec<OcrCharOut>,
}

#[derive(Serialize)]
struct OcrCharOut {
    ch: String,
    bbox: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct NerSpanOut {
    start: usize,
    end: usize,
    label: String,
}

#[derive(Deserialize)]
struct ModelConfig {
    id2label: HashMap<String, String>,
    #[serde(default = "default_window")]
    window: usize,
    #[serde(default = "default_stride")]
    stride: usize,
}

fn default_window() -> usize {
    256
}

fn default_stride() -> usize {
    64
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
        let ocr = run_qppocr(Path::new(paddle_dir), img)?;
        if ner_text.is_none() {
            ner_text = Some(flatten_ocr_text(&ocr));
        }
        ocr_out = Some(ocr);
    }

    let qr_boxes = rgba.as_ref().map(detect_qr_boxes).unwrap_or_default();

    let ner_spans = match (req.model_dir.as_deref(), ner_text.as_deref()) {
        (Some(model_dir), Some(text)) if !text.trim().is_empty() => {
            run_ner(Path::new(model_dir), text)?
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

fn quad_bbox(pts: &[[f32; 2]; 4], max_w: f32, max_h: f32) -> [f32; 4] {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for &[x, y] in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    [
        x0.clamp(0., max_w),
        y0.clamp(0., max_h),
        x1.clamp(0., max_w),
        y1.clamp(0., max_h),
    ]
}

fn union_box(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn run_qppocr(models_dir: &Path, rgba: &RgbaImage) -> Result<OcrOut, String> {
    let (w, h) = rgba.dimensions();
    let (wf, hf) = (w as f32, h as f32);
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in rgba.pixels() {
        rgb.extend_from_slice(&px.0[..3]);
    }
    let img = qppocr::rgb_from_bytes(w, h, rgb).map_err(|e| e.to_string())?;
    let engine = qppocr::Engine::new(qppocr::Tier::Small, models_dir)
        .map_err(|e| format!("PaddleOCR model load failed: {e}"))?;
    let res = engine.run(&img).map_err(|e| format!("PaddleOCR failed: {e}"))?;

    let mut lines = Vec::with_capacity(res.lines.len());
    for line in res.lines {
        if line.text.trim().is_empty() {
            continue;
        }
        let line_bbox = quad_bbox(&line.pts, wf, hf);
        let conf = Some(line.confidence);
        let mut words = Vec::new();
        let mut cur_text = String::new();
        let mut cur_chars: Vec<OcrCharOut> = Vec::new();
        let mut cur_box: Option<[f32; 4]> = None;

        for ch_span in &line.chars {
            let Some(ch) = ch_span.text.chars().next() else {
                continue;
            };
            if ch.is_whitespace() {
                if let Some(bbox) = cur_box.take() {
                    words.push(OcrWordOut {
                        text: std::mem::take(&mut cur_text),
                        bbox,
                        confidence: conf,
                        chars: std::mem::take(&mut cur_chars),
                    });
                }
                continue;
            }
            let cb = quad_bbox(&ch_span.pts, wf, hf);
            cur_text.push(ch);
            cur_box = Some(match cur_box {
                Some(acc) => union_box(acc, cb),
                None => cb,
            });
            cur_chars.push(OcrCharOut {
                ch: ch.to_string(),
                bbox: cb,
            });
        }
        if let Some(bbox) = cur_box {
            words.push(OcrWordOut {
                text: cur_text,
                bbox,
                confidence: conf,
                chars: cur_chars,
            });
        }

        if words.is_empty() {
            for piece in line.text.split_whitespace() {
                words.push(OcrWordOut {
                    text: piece.to_owned(),
                    bbox: line_bbox,
                    confidence: conf,
                    chars: Vec::new(),
                });
            }
        }

        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(OcrLineOut {
            text,
            bbox: line_bbox,
            confidence: conf,
            words,
        });
    }
    Ok(OcrOut {
        width: w,
        height: h,
        lines,
    })
}

fn flatten_ocr_text(ocr: &OcrOut) -> String {
    let mut out = String::new();
    for (li, line) in ocr.lines.iter().enumerate() {
        if li > 0 {
            out.push('\n');
        }
        for (wi, w) in line.words.iter().enumerate() {
            if wi > 0 {
                out.push(' ');
            }
            out.push_str(&w.text);
        }
    }
    out
}

/// Detects QR codes using `QRCodeMultiReader::decode_multiple_with_hints` (~7 ms at 1080p)
/// and expands finder-center points outward to cover the full outer finder rings and quiet zone.
fn detect_qr_boxes(rgba: &RgbaImage) -> Vec<[f32; 4]> {
    let (w, h) = rgba.dimensions();
    if w < 16 || h < 16 {
        return Vec::new();
    }
    let mut luma = Vec::with_capacity((w as usize) * (h as usize));
    for px in rgba.pixels() {
        // BT.601 luma over white background if transparent.
        let a = f32::from(px.0[3]) / 255.;
        let r = f32::from(px.0[0]) * a + 255. * (1. - a);
        let g = f32::from(px.0[1]) * a + 255. * (1. - a);
        let b = f32::from(px.0[2]) * a + 255. * (1. - a);
        luma.push((0.299 * r + 0.587 * g + 0.114 * b).round().clamp(0., 255.) as u8);
    }
    let Ok(source) = Luma8LuminanceSource::new(luma, w, h) else {
        return Vec::new();
    };
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    let mut reader = rxing::multi::qrcode::QRCodeMultiReader::default();
    let hints = DecodeHints {
        TryHarder: Some(true),
        ..DecodeHints::default()
    };
    let Ok(results) = reader.decode_multiple_with_hints(&mut bitmap, &hints) else {
        return Vec::new();
    };
    let (wf, hf) = (w as f32, h as f32);
    let mut boxes = Vec::with_capacity(results.len());
    for res in results {
        if let Some(bbox) = qr_bounds_from_points(res.getPoints(), wf, hf) {
            boxes.push(bbox);
        }
    }
    boxes
}

/// Computes an image-space bounding box covering a QR code at any rotation, including the
/// reconstructed 4th corner for Version-1 codes (which report only 3 finder-pattern centers).
fn qr_bounds_from_points(pts: &[rxing::Point], wf: f32, hf: f32) -> Option<[f32; 4]> {
    if pts.len() < 3 {
        return None;
    }
    let corners = [(pts[0].x, pts[0].y), (pts[1].x, pts[1].y), (pts[2].x, pts[2].y)];
    let mut best_origin = 1usize;
    let mut best_abs_cos = f32::INFINITY;
    for i in 0..3 {
        let o = corners[i];
        let a = corners[(i + 1) % 3];
        let b = corners[(i + 2) % 3];
        let ux = a.0 - o.0;
        let uy = a.1 - o.1;
        let vx = b.0 - o.0;
        let vy = b.1 - o.1;
        let denom = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        if denom > 1e-3 {
            let abs_cos = ((ux * vx + uy * vy) / denom).abs();
            if abs_cos < best_abs_cos {
                best_abs_cos = abs_cos;
                best_origin = i;
            }
        }
    }
    let o = corners[best_origin];
    let a = corners[(best_origin + 1) % 3];
    let b = corners[(best_origin + 2) % 3];
    let u = (a.0 - o.0, a.1 - o.1);
    let v = (b.0 - o.0, b.1 - o.1);
    // Finder centers sit 3.5 modules inside the outer border; for Version 1 (21 modules),
    // the center-to-center side length is 14 modules (3.5/14 = 0.25). Expanding 0.28 along
    // both reconstructed axes covers all four outer corners at arbitrary rotations.
    const AXIS_EXT: f32 = 0.28;
    let ue = (u.0 * AXIS_EXT, u.1 * AXIS_EXT);
    let ve = (v.0 * AXIS_EXT, v.1 * AXIS_EXT);
    let poly = [
        (o.0 - ue.0 - ve.0, o.1 - ue.1 - ve.1),
        (o.0 + u.0 + ue.0 - ve.0, o.1 + u.1 + ue.1 - ve.1),
        (o.0 + v.0 - ue.0 + ve.0, o.1 + v.1 - ue.1 + ve.1),
        (o.0 + u.0 + v.0 + ue.0 + ve.0, o.1 + u.1 + v.1 + ue.1 + ve.1),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    for p in pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let pad = 3.0;
    let x0 = (min_x - pad).clamp(0., wf);
    let y0 = (min_y - pad).clamp(0., hf);
    let x1 = (max_x + pad).clamp(0., wf);
    let y1 = (max_y + pad).clamp(0., hf);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

/// Tokenizes `text` into content token IDs paired with exact UTF-8 byte offsets in `text`.
/// Uses word-level alignment (exact for WhitespaceSplit + Metaspace Unigram tokenizers such as
/// `newmean-ai/pii-small`) and falls back to sequential decoded-piece cursor matching if needed.
type TokenizedOffsets = (Vec<u32>, Vec<(usize, usize)>);

fn tokenize_with_offsets(
    tok: &tokenizers::Tokenizer,
    text: &str,
) -> Result<TokenizedOffsets, String> {
    let raw_opts = EncodeOptions::no_specials()
        .without_truncation()
        .without_padding();
    let full_enc = tok
        .encode(text, &raw_opts)
        .wait()
        .map_err(|e| format!("Tokenization failed: {e}"))?;
    let full_ids = full_enc[0].ids();

    let mut word_ids = Vec::with_capacity(full_ids.len());
    let mut word_offsets = Vec::with_capacity(full_ids.len());
    let mut word_start: Option<usize> = None;
    let mut words: Vec<(usize, usize)> = Vec::new();
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = word_start.take() {
                words.push((start, idx));
            }
        } else if word_start.is_none() {
            word_start = Some(idx);
        }
    }
    if let Some(start) = word_start {
        words.push((start, text.len()));
    }

    for &(ws, we) in &words {
        let slice = &text[ws..we];
        let enc = tok
            .encode(slice, &raw_opts)
            .wait()
            .map_err(|e| format!("Word tokenization failed: {e}"))?;
        let ids = enc[0].ids();
        let sub_offsets = align_pieces_within_slice(tok, slice, ws, ids);
        word_ids.extend_from_slice(ids);
        word_offsets.extend(sub_offsets);
    }

    if word_ids.as_slice() == full_ids {
        return Ok((word_ids, word_offsets));
    }
    // Fallback: sequential alignment of full_ids over the entire text.
    let fallback_offsets = align_pieces_within_slice(tok, text, 0, full_ids);
    Ok((full_ids.to_vec(), fallback_offsets))
}

fn is_special_piece(raw: &str) -> bool {
    matches!(raw, "<unk>" | "[UNK]" | "<s>" | "</s>" | "<pad>" | "<mask>")
        || (raw.starts_with("<0x") && raw.ends_with('>'))
}

/// Finds `needle` inside `haystack` within a bounded byte window (clamped to a char boundary).
fn find_local(haystack: &str, needle: &str, max_bytes: usize) -> Option<usize> {
    if needle.is_empty() || haystack.is_empty() {
        return None;
    }
    let limit = haystack.floor_char_boundary(max_bytes.min(haystack.len()));
    haystack[..limit].find(needle)
}

fn align_pieces_within_slice(
    tok: &tokenizers::Tokenizer,
    slice: &str,
    base: usize,
    ids: &[u32],
) -> Vec<(usize, usize)> {
    let pieces: Vec<(bool, String)> = ids
        .iter()
        .map(|&id| {
            let raw = tok.id_to_token(id).unwrap_or_default();
            let special = is_special_piece(&raw);
            let trimmed = if special {
                String::new()
            } else {
                raw.trim_start_matches('▁').to_owned()
            };
            (special, trimmed)
        })
        .collect();

    let mut out = Vec::with_capacity(ids.len());
    let mut cursor = 0usize;
    for (idx, (special, piece)) in pieces.iter().enumerate() {
        if !*special && piece.is_empty() {
            out.push((base + cursor, base + cursor));
            continue;
        }
        while cursor < slice.len()
            && slice[cursor..].chars().next().is_some_and(char::is_whitespace)
        {
            cursor += slice[cursor..].chars().next().unwrap().len_utf8();
        }
        if !*special
            && let Some(rel) = find_local(&slice[cursor..], piece, piece.len() + 16)
        {
            let s = cursor + rel;
            let e = s + piece.len();
            out.push((base + s, base + e));
            cursor = e;
            continue;
        }

        // Unknown (`<unk>`) or NFKC-normalized piece: resync to the next real token within
        // a tight local window so multi-byte symbols never shift downstream offsets.
        let mut synced_end = None;
        for (n_special, n_piece) in pieces.iter().skip(idx + 1).take(3) {
            if *n_special || n_piece.is_empty() {
                continue;
            }
            if let Some(rel) = find_local(&slice[cursor..], n_piece, n_piece.len() + 24)
                && rel > 0
            {
                let mut e = cursor + rel;
                while e > cursor
                    && slice[cursor..e]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace)
                {
                    e -= slice[cursor..e].chars().next_back().unwrap().len_utf8();
                }
                if e > cursor {
                    synced_end = Some(e);
                    break;
                }
            }
        }
        let has_later_real_piece = pieces
            .iter()
            .skip(idx + 1)
            .any(|(n_special, n_piece)| !*n_special && !n_piece.is_empty());
        let e = synced_end.unwrap_or_else(|| {
            if !has_later_real_piece {
                let tail_end = slice.trim_end().len();
                if tail_end > cursor {
                    return tail_end;
                }
            }
            slice[cursor..]
                .chars()
                .next()
                .map_or(cursor, |ch| cursor + ch.len_utf8())
        });
        out.push((base + cursor, base + e));
        cursor = e;
    }
    out
}

fn run_ner(model_dir: &Path, text: &str) -> Result<Vec<NerSpanOut>, String> {
    let cfg_bytes = std::fs::read(model_dir.join("config.json"))
        .map_err(|e| format!("Failed to read model config.json: {e}"))?;
    let cfg: ModelConfig = serde_json::from_slice(&cfg_bytes)
        .map_err(|e| format!("Invalid model config.json: {e}"))?;

    let num_labels = cfg
        .id2label
        .keys()
        .filter_map(|k| k.parse::<usize>().ok())
        .max()
        .map_or(0, |m| m + 1);
    let mut id2label = vec![String::from("O"); num_labels];
    for (k, v) in cfg.id2label {
        if let Ok(idx) = k.parse::<usize>()
            && idx < id2label.len()
        {
            id2label[idx] = v;
        }
    }

    let tok = tokenizers::from_file(model_dir.join("tokenizer.json"))
        .map_err(|e| format!("Failed to load tokenizer.json: {e}"))?;
    let bos_id = tok.token_to_id("<s>").or_else(|| tok.token_to_id("<bos>")).unwrap_or(0);
    let eos_id = tok.token_to_id("</s>").or_else(|| tok.token_to_id("<eos>")).unwrap_or(2);

    let (content_ids, offsets) = tokenize_with_offsets(&tok, text)?;
    if content_ids.is_empty() {
        return Ok(Vec::new());
    }

    let model = ModelOptions::with_all_ops()
        .load_file(model_dir.join("model_q4.onnx"))
        .map_err(|e| format!("Failed to load model_q4.onnx: {e}"))?;
    let input_ids_node = model
        .node_id("input_ids")
        .map_err(|e| format!("Missing input_ids node: {e}"))?;
    let mask_node = model
        .node_id("attention_mask")
        .map_err(|e| format!("Missing attention_mask node: {e}"))?;
    let logits_node = model
        .output_ids()
        .first()
        .copied()
        .ok_or("Model has no output node.")?;

    let max_content = cfg.window.saturating_sub(2).max(16);
    let overlap = cfg.stride.min(max_content / 2);
    let step = (max_content - overlap).max(1);

    let mut windows = Vec::new();
    if content_ids.len() <= max_content {
        windows.push((0usize, content_ids.len()));
    } else {
        let mut start = 0usize;
        while start < content_ids.len() {
            let end = (start + max_content).min(content_ids.len());
            windows.push((start, end));
            if end == content_ids.len() {
                break;
            }
            start += step;
        }
    }

    let mut best_label = vec![0usize; content_ids.len()];
    let mut best_margin = vec![-1isize; content_ids.len()];

    for (ws, we) in windows {
        let slice = &content_ids[ws..we];
        let seq_len = slice.len() + 2;
        let mut ids = Vec::with_capacity(seq_len);
        ids.push(bos_id as i32);
        ids.extend(slice.iter().map(|&id| id as i32));
        ids.push(eos_id as i32);

        let input_tensor = NdTensor::<i32, 2>::from_data([1, seq_len], ids);
        let mask_tensor = NdTensor::<i32, 2>::from_data([1, seq_len], vec![1i32; seq_len]);
        let outputs = model
            .run(
                vec![
                    (input_ids_node, input_tensor.view().into()),
                    (mask_node, mask_tensor.view().into()),
                ],
                &[logits_node],
                None,
            )
            .map_err(|e| format!("NER inference failed: {e}"))?;
        let logits = outputs
            .into_iter()
            .next()
            .and_then(|v| v.into_tensor::<f32>())
            .ok_or("NER output was not float32 logits.")?;
        let shape = logits.shape();
        if shape.len() != 3 || shape[1] != seq_len {
            return Err(format!("Unexpected NER logits shape: {shape:?}"));
        }
        let classes = shape[2];
        let data = logits.data().ok_or("Non-contiguous NER logits tensor.")?;

        for local_i in 0..slice.len() {
            let tok_pos = local_i + 1;
            let row = &data[tok_pos * classes..(tok_pos + 1) * classes];
            let mut argmax = 0usize;
            let mut max_val = f32::NEG_INFINITY;
            for (c, &v) in row.iter().enumerate() {
                if v > max_val {
                    max_val = v;
                    argmax = c;
                }
            }
            let dist_left = local_i as isize;
            let dist_right = (slice.len() - 1 - local_i) as isize;
            let margin = dist_left.min(dist_right);
            let global_i = ws + local_i;
            if margin > best_margin[global_i] {
                best_margin[global_i] = margin;
                best_label[global_i] = argmax;
            }
        }
    }

    Ok(decode_bio_spans(text, &offsets, &best_label, &id2label))
}

fn decode_bio_spans(
    text: &str,
    offsets: &[(usize, usize)],
    labels: &[usize],
    id2label: &[String],
) -> Vec<NerSpanOut> {
    let mut raw: Vec<NerSpanOut> = Vec::new();
    let mut cur: Option<NerSpanOut> = None;

    for (&(start, end), &lid) in offsets.iter().zip(labels.iter()) {
        if start >= end || end > text.len() {
            continue;
        }
        let label = id2label.get(lid).map(String::as_str).unwrap_or("O");
        if label == "O" {
            if let Some(sp) = cur.take() {
                raw.push(sp);
            }
            continue;
        }
        let (prefix, ent) = label.split_once('-').unwrap_or(("B", label));
        // Exclude keep/non-redactable classes (ORG, URL, URL_L2).
        if matches!(ent, "ORG" | "URL" | "URL_L2") {
            if let Some(sp) = cur.take() {
                raw.push(sp);
            }
            continue;
        }
        if prefix == "B" {
            if let Some(sp) = cur.take() {
                raw.push(sp);
            }
            cur = Some(NerSpanOut {
                start,
                end,
                label: ent.to_owned(),
            });
        } else if let Some(active) = cur.as_mut()
            && active.label == ent
        {
            active.end = active.end.max(end);
        } else {
            if let Some(sp) = cur.take() {
                raw.push(sp);
            }
            cur = Some(NerSpanOut {
                start,
                end,
                label: ent.to_owned(),
            });
        }
    }
    if let Some(sp) = cur {
        raw.push(sp);
    }

    let mut trimmed = Vec::with_capacity(raw.len());
    for sp in raw {
        let mut s = sp.start;
        let mut e = sp.end;
        while s < e {
            let ch = text[s..e].chars().next().unwrap();
            if ch.is_whitespace() || matches!(ch, '"' | '\'') {
                s += ch.len_utf8();
            } else {
                break;
            }
        }
        while e > s {
            let ch = text[s..e].chars().next_back().unwrap();
            if ch.is_whitespace() || matches!(ch, '.' | ',' | ';' | ':' | '"' | '\'') {
                e -= ch.len_utf8();
            } else {
                break;
            }
        }
        if e > s {
            trimmed.push(NerSpanOut {
                start: s,
                end: e,
                label: sp.label,
            });
        }
    }

    trimmed.sort_by_key(|s| s.start);
    let mut merged: Vec<NerSpanOut> = Vec::with_capacity(trimmed.len());
    for sp in trimmed {
        if let Some(prev) = merged.last_mut() {
            if prev.end > sp.start {
                if sp.end > prev.end {
                    prev.end = sp.end;
                }
                continue;
            }
            let gap = &text[prev.end..sp.start];
            if prev.label == sp.label && gap.trim().is_empty() && gap.len() <= 3 {
                prev.end = sp.end;
                continue;
            }
        }
        merged.push(sp);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn detects_real_qr_code_and_black_box_eliminates_decode() {
        // Real ISO 18004 Version 1-M QR code encoding "otpauth://totp" rendered on a 400x300 image.
        const QR_ROWS: &[&str] = &[
            "#######...###.#######",
            "#.....#.####..#.....#",
            "#.###.#..#....#.###.#",
            "#.###.#..##...#.###.#",
            "#.###.#.#.#.#.#.###.#",
            "#.....#...##..#.....#",
            "#######.#.#.#.#######",
            ".........#.#.........",
            "#.#.#.#..##.#...#..#.",
            ".#####.#.#..###.#...#",
            "...#.########...#.###",
            "#.####.##..#.#.#....#",
            "##.######..##....#.#.",
            "........##..#.####.##",
            "#######....###.##.###",
            "#.....#.....##.#...##",
            "#.###.#.#.##...##..#.",
            "#.###.#....##.#.##.#.",
            "#.###.#.######.####.#",
            "#.....#..###.......#.",
            "#######.######.###.##",
        ];
        let mw = QR_ROWS[0].len() as u32;
        let mh = QR_ROWS.len() as u32;
        let scale = 6u32;
        let mut img = RgbaImage::from_pixel(400, 300, Rgba([245, 245, 245, 255]));
        let ox = 110u32;
        let oy = 60u32;
        for (y, row) in QR_ROWS.iter().enumerate() {
            for (x, ch) in row.bytes().enumerate() {
                if ch == b'#' {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(
                                ox + (x as u32) * scale + dx,
                                oy + (y as u32) * scale + dy,
                                Rgba([0, 0, 0, 255]),
                            );
                        }
                    }
                }
            }
        }

        let boxes = detect_qr_boxes(&img);
        assert_eq!(boxes.len(), 1, "expected 1 QR code, got {boxes:?}");
        let b = boxes[0];
        // Box must cover the rendered QR code region.
        assert!(b[0] <= ox as f32 + 2. && b[1] <= oy as f32 + 2., "top-left too tight: {b:?}");
        assert!(
            b[2] >= (ox + mw * scale) as f32 - 2. && b[3] >= (oy + mh * scale) as f32 - 2.,
            "bottom-right too tight: {b:?}"
        );

        // Paint opaque black over the detected box and confirm QR is completely unreadable.
        for y in (b[1].floor() as u32)..(b[3].ceil() as u32).min(img.height()) {
            for x in (b[0].floor() as u32)..(b[2].ceil() as u32).min(img.width()) {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        assert!(detect_qr_boxes(&img).is_empty(), "QR code remained readable after redaction");
    }

    #[test]
    fn runs_real_newmean_q4_ner_when_model_present() {
        let dir = std::env::var_os("ENQUADRE_PII_TEST_MODEL_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                let home = std::env::var_os("HOME").unwrap_or_default();
                std::path::PathBuf::from(home).join(".capy/work/pii-verify")
            });
        if !dir.join("model_q4.onnx").is_file() {
            return;
        }
        // Include <unk>-triggering symbols (©, €, —, •) ahead of PII to prove zero offset drift.
        let text = "@©@@ — € •\nCustomer: Marcos García\nAddress: Calle de Alcalá 42, 28014 Madrid\nEmail: marcos.garcia@example.es\nlet status = Status::Ready;\nHandle: @marcos_dev";
        let spans = run_ner(&dir, text).expect("NER inference succeeds");
        let hits: Vec<(&str, &str)> = spans
            .iter()
            .map(|s| (s.label.as_str(), &text[s.start..s.end]))
            .collect();
        assert!(
            hits.iter().any(|(l, v)| l.starts_with("PERSON") && *v == "Marcos García"),
            "exact Spanish person name drifted or missing: {hits:?}"
        );
        assert!(
            hits.iter().any(|(l, v)| *l == "ADDRESS" && *v == "Calle de Alcalá 42, 28014 Madrid"),
            "exact Spanish address drifted or missing: {hits:?}"
        );
        assert!(
            hits.iter().any(|(l, v)| *l == "EMAIL" && *v == "marcos.garcia@example.es"),
            "exact email drifted or missing: {hits:?}"
        );
        assert!(
            hits.iter().any(|(l, v)| *l == "USERNAME" && *v == "@marcos_dev"),
            "exact handle drifted or missing: {hits:?}"
        );

        // Trailing fused <unk> characters at the end of a word must map to the full byte range.
        let tok = tokenizers::from_file(dir.join("tokenizer.json")).expect("load tokenizer");
        let fused = "user€€€";
        let (_ids, offsets) = tokenize_with_offsets(&tok, fused).expect("tokenize fused unk");
        let last_end = offsets.iter().map(|&(_, e)| e).max().unwrap_or(0);
        assert_eq!(last_end, fused.len(), "trailing fused <unk> truncated: {offsets:?}");
    }

    #[test]
    fn rotated_version1_qr_bounds_cover_reconstructed_fourth_corner() {
        // 45-degree rotated Version-1 QR code: 3 finder centers with inferred 4th at (100, 240).
        let pts = [
            rxing::Point::new(30., 170.),
            rxing::Point::new(100., 100.),
            rxing::Point::new(170., 170.),
        ];
        let b = qr_bounds_from_points(&pts, 400., 400.).expect("valid bounds");
        assert!(b[0] <= 10., "left edge too tight: {b:?}");
        assert!(b[1] <= 60., "top edge too tight: {b:?}");
        assert!(b[2] >= 190., "right edge too tight: {b:?}");
        assert!(b[3] >= 275., "reconstructed bottom corner uncovered: {b:?}");
    }
}
