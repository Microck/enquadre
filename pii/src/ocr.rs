//! Optional per-character OCR quads via `qppocr`, reusing PaddleOCR `small/` models when installed.
//! Validates every box before emitting `OcrOut` so `flatten_ocr_text` and the host's
//! `build_indexed_text` always produce identical byte offsets.

use image::RgbaImage;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, PartialEq, Serialize)]
pub struct OcrOut {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<OcrLineOut>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct OcrLineOut {
    pub text: String,
    pub bbox: [f32; 4],
    pub confidence: Option<f32>,
    pub words: Vec<OcrWordOut>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct OcrWordOut {
    pub text: String,
    pub bbox: [f32; 4],
    pub confidence: Option<f32>,
    pub chars: Vec<OcrCharOut>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct OcrCharOut {
    pub ch: String,
    pub bbox: [f32; 4],
}

pub fn is_valid_box(b: [f32; 4]) -> bool {
    b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1]
}

fn quad_bbox(pts: &[[f32; 2]; 4], max_w: f32, max_h: f32) -> Option<[f32; 4]> {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for &[x, y] in pts {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let clamped = [
        x0.clamp(0., max_w),
        y0.clamp(0., max_h),
        x1.clamp(0., max_w),
        y1.clamp(0., max_h),
    ];
    is_valid_box(clamped).then_some(clamped)
}

fn union_box(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub fn run_qppocr(models_dir: &Path, rgba: &RgbaImage) -> Result<OcrOut, String> {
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
        let raw_line_bbox = quad_bbox(&line.pts, wf, hf);
        let conf = Some(line.confidence);
        let char_items: Vec<(char, Option<[f32; 4]>)> = line
            .chars
            .iter()
            .filter_map(|c| c.text.chars().next().map(|ch| (ch, quad_bbox(&c.pts, wf, hf))))
            .collect();
        if let Some(built) = build_validated_line(&line.text, raw_line_bbox, conf, &char_items) {
            lines.push(built);
        }
    }
    Ok(OcrOut {
        width: w,
        height: h,
        lines,
    })
}

/// Validates and assembles one OCR line so every emitted line, word, and char carries a finite
/// positive-area box, matching the host parser's invariants before `flatten_ocr_text` runs.
fn build_validated_line(
    raw_text: &str,
    raw_line_bbox: Option<[f32; 4]>,
    confidence: Option<f32>,
    chars: &[(char, Option<[f32; 4]>)],
) -> Option<OcrLineOut> {
    let mut words = Vec::new();
    let mut cur_text = String::new();
    let mut cur_chars: Vec<OcrCharOut> = Vec::new();
    let mut cur_chars_complete = true;
    let mut cur_box: Option<[f32; 4]> = None;

    for &(ch, cb) in chars {
        if ch.is_whitespace() {
            if let Some(bbox) = cur_box.take().filter(|&b| is_valid_box(b)) {
                words.push(OcrWordOut {
                    text: std::mem::take(&mut cur_text),
                    bbox,
                    confidence,
                    chars: if cur_chars_complete {
                        std::mem::take(&mut cur_chars)
                    } else {
                        cur_chars.clear();
                        Vec::new()
                    },
                });
            } else {
                cur_text.clear();
                cur_chars.clear();
            }
            cur_chars_complete = true;
            continue;
        }
        // Only keep characters with valid finite geometry; if a char quad is degenerate, fall back
        // to the valid line box and drop partial per-char boxes so word.chars never drifts from
        // word.text during sub-word redaction projection.
        let Some(valid_cb) = cb.filter(|&b| is_valid_box(b)).or(raw_line_bbox) else {
            continue;
        };
        cur_text.push(ch);
        cur_box = Some(match cur_box {
            Some(acc) => union_box(acc, valid_cb),
            None => valid_cb,
        });
        if cb.is_some_and(is_valid_box) {
            if cur_chars_complete {
                cur_chars.push(OcrCharOut {
                    ch: ch.to_string(),
                    bbox: valid_cb,
                });
            }
        } else {
            cur_chars_complete = false;
            cur_chars.clear();
        }
    }
    if let Some(bbox) = cur_box.filter(|&b| is_valid_box(b)) {
        words.push(OcrWordOut {
            text: cur_text,
            bbox,
            confidence,
            chars: if cur_chars_complete { cur_chars } else { Vec::new() },
        });
    }

    if words.is_empty() {
        let fallback_bbox = raw_line_bbox?;
        for piece in raw_text.split_whitespace() {
            words.push(OcrWordOut {
                text: piece.to_owned(),
                bbox: fallback_bbox,
                confidence,
                chars: Vec::new(),
            });
        }
    }
    if words.is_empty() {
        return None;
    }

    let line_bbox = raw_line_bbox.or_else(|| {
        words
            .iter()
            .map(|w| w.bbox)
            .reduce(union_box)
            .filter(|&b| is_valid_box(b))
    })?;

    let text = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Some(OcrLineOut {
        text,
        bbox: line_bbox,
        confidence,
        words,
    })
}

pub fn flatten_ocr_text(ocr: &OcrOut) -> String {
    let mut out = String::new();
    for (li, line) in ocr.lines.iter().enumerate() {
        if li > 0 {
            out.push('\n');
        }
        if line.words.is_empty() {
            out.push_str(line.text.trim());
            continue;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_degenerate_and_nan_boxes_before_flatten_ocr_text() {
        // Line 1 has a degenerate line quad and degenerate char quads -> dropped entirely so it
        // cannot shift downstream NER offsets on the host side.
        let bad_line = build_validated_line(
            "ghost",
            None,
            Some(0.9),
            &[('g', Some([5., 5., 5., 10.])), ('h', Some([f32::NAN, 0., 10., 10.]))],
        );
        assert!(bad_line.is_none());

        // Line 2 has a degenerate line quad but valid char quads -> line_bbox is reconstructed
        // from valid words and every emitted box is valid.
        let good_line = build_validated_line(
            "Marcos Garcia",
            None,
            Some(0.95),
            &[
                ('M', Some([10., 20., 20., 35.])),
                ('a', Some([20., 20., 30., 35.])),
                (' ', None),
                ('G', Some([40., 20., 50., 35.])),
                ('a', Some([50., 20., 60., 35.])),
            ],
        )
        .expect("valid char quads reconstruct valid line");
        assert!(is_valid_box(good_line.bbox));
        assert!(good_line.words.iter().all(|w| is_valid_box(w.bbox)));

        let ocr = OcrOut {
            width: 200,
            height: 100,
            lines: vec![good_line],
        };
        assert_eq!(flatten_ocr_text(&ocr), "Ma Ga");

        // Line 3 has a valid line bbox and one missing char quad -> the word clears chars so
        // downstream sub-word projection fails safe to the full word box instead of shifting offsets.
        let partial_line = build_validated_line(
            "KEY=12",
            Some([10., 20., 80., 35.]),
            Some(0.95),
            &[
                ('K', Some([10., 20., 20., 35.])),
                ('E', Some([f32::NAN, 20., 30., 35.])),
                ('Y', Some([30., 20., 40., 35.])),
                ('=', Some([40., 20., 50., 35.])),
                ('1', Some([50., 20., 60., 35.])),
                ('2', Some([60., 20., 70., 35.])),
            ],
        )
        .expect("partial char line remains valid");
        assert_eq!(partial_line.words.len(), 1);
        assert_eq!(partial_line.words[0].text, "KEY=12");
        assert!(partial_line.words[0].chars.is_empty());
    }
}
