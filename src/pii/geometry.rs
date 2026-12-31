//! OCR text indexing, word/character/line box projection, 2D card/CVV stitching,
//! and bounding-box merging.

use super::detect::{PiiBox, PiiCategory, PiiSpan};
use super::validators::{iin_valid, luhn_valid};
use crate::ocr::{OcrBox, OcrResult, OcrWord};

/// Byte range of one OCR word (or whole wordless line) inside the canonical flattened OCR text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexedUnit {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub word: Option<usize>,
}

/// Flattens an `OcrResult» into canonical text (lines joined by newline, words by single space)
/// alongside each indexed unit's exact byte range. Wordless lines emit `word: None» so spans on
/// line-only OCR results still project onto `ocr.lines[line].bbox».
pub fn build_indexed_text(ocr: &OcrResult) -> (String, Vec<IndexedUnit>) {
    let mut text = String::new();
    let mut index = Vec::new();
    for (li, line) in ocr.lines.iter().enumerate() {
        if li > 0 {
            text.push('\n');
        }
        if line.words.is_empty() {
            if !line.text.is_empty() {
                let start = text.len();
                text.push_str(&line.text);
                let end = text.len();
                index.push(IndexedUnit {
                    start,
                    end,
                    line: li,
                    word: None,
                });
            }
            continue;
        }
        for (wi, word) in line.words.iter().enumerate() {
            if wi > 0 {
                text.push(' ');
            }
            let start = text.len();
            text.push_str(&word.text);
            let end = text.len();
            index.push(IndexedUnit {
                start,
                end,
                line: li,
                word: Some(wi),
            });
        }
    }
    (text, index)
}

/// Projects character spans back onto OCR word, character, or wordless-line boxes, using exact
/// `OcrChar» quads when available and failing safe to the enclosing word or line box otherwise.
pub fn project_spans_to_boxes(
    ocr: &OcrResult,
    units: &[IndexedUnit],
    spans: &[PiiSpan],
) -> Vec<PiiBox> {
    let mut boxes = Vec::new();
    for span in spans {
        let mut line_acc: Option<(usize, OcrBox)> = None;
        for &unit in units {
            if unit.end <= span.start {
                continue;
            }
            if unit.start >= span.end {
                break;
            }
            let ubox = match unit.word {
                Some(wi) => {
                    let word = &ocr.lines[unit.line].words[wi];
                    let local_start = span.start.saturating_sub(unit.start);
                    let local_end = span.end.min(unit.end) - unit.start;
                    sub_word_box(word, local_start, local_end)
                }
                None => {
                    let b = ocr.lines[unit.line].bbox;
                    b.is_valid().then_some(b)
                }
            };
            let Some(ubox) = ubox else {
                continue;
            };
            match &mut line_acc {
                Some((acc_line, acc_box)) if *acc_line == unit.line => {
                    *acc_box = acc_box.union(ubox);
                }
                Some((_, acc_box)) => {
                    boxes.push(PiiBox {
                        bbox: *acc_box,
                        category: span.category,
                    });
                    line_acc = Some((unit.line, ubox));
                }
                None => {
                    line_acc = Some((unit.line, ubox));
                }
            }
        }
        if let Some((_, acc_box)) = line_acc {
            boxes.push(PiiBox {
                bbox: acc_box,
                category: span.category,
            });
        }
    }
    boxes
}

fn sub_word_box(word: &OcrWord, local_start: usize, local_end: usize) -> Option<OcrBox> {
    if local_start >= local_end || local_end > word.text.len() {
        return None;
    }
    if local_start == 0 && local_end == word.text.len() {
        return word.bbox.is_valid().then_some(word.bbox);
    }
    if !word.chars.is_empty() {
        let mut acc: Option<OcrBox> = None;
        let mut byte_pos = 0usize;
        let mut aligned = true;
        for ch in &word.chars {
            if !ch.bbox.is_valid() || !word.text[byte_pos..].starts_with(ch.ch) {
                aligned = false;
                break;
            }
            let next = byte_pos + ch.ch.len_utf8();
            if next > local_start && byte_pos < local_end {
                acc = Some(match acc {
                    Some(b) => b.union(ch.bbox),
                    None => ch.bbox,
                });
            }
            byte_pos = next;
        }
        if aligned && byte_pos == word.text.len() && let Some(b) = acc {
            return Some(b);
        }
    }
    // Without per-character boxes, character-count interpolation can under-cover secrets in
    // proportional fonts (for example a narrow prefix before wide glyphs); fail safe to the
    // full word box so no leading or trailing secret characters remain visible.
    word.bbox.is_valid().then_some(word.bbox)
}

/// 2D horizontal OCR row stitching for credit card numbers split across separate OCR lines/columns
/// and nearby CVV codes placed beside or directly below a CVV/CVC/CSC/CCV/CID label.
pub fn scan_ocr_2d(ocr: &OcrResult) -> Vec<PiiBox> {
    let mut words: Vec<&OcrWord> = ocr.lines.iter().flat_map(|l| l.words.iter()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    words.sort_by(|a, b| {
        a.bbox
            .y0
            .total_cmp(&b.bbox.y0)
            .then_with(|| a.bbox.x0.total_cmp(&b.bbox.x0))
    });

    let mut rows: Vec<Vec<&OcrWord>> = Vec::new();
    for w in &words {
        let h = (w.bbox.y1 - w.bbox.y0).max(1.);
        let mut placed = false;
        for row in &mut rows {
            let r = row[0].bbox;
            let rh = (r.y1 - r.y0).max(1.);
            let overlap = w.bbox.y1.min(r.y1) - w.bbox.y0.max(r.y0);
            if overlap > 0.5 * h.min(rh) {
                row.push(w);
                placed = true;
                break;
            }
        }
        if !placed {
            rows.push(vec![w]);
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.bbox.x0.total_cmp(&b.bbox.x0));
    }

    let mut out = Vec::new();

    for row in &rows {
        let mut start = 0;
        while start < row.len() {
            if !is_card_chunk(&row[start].text) {
                start += 1;
                continue;
            }
            let mut digits = String::new();
            let mut acc_box = row[start].bbox;
            let mut end = start;
            let mut best: Option<(usize, OcrBox)> = None;
            while end < row.len() && is_card_chunk(&row[end].text) {
                if end > start {
                    let prev = row[end - 1].bbox;
                    let cur = row[end].bbox;
                    let row_h = (prev.y1 - prev.y0).max(cur.y1 - cur.y0).max(8.);
                    if cur.x0 - prev.x1 > row_h * 3.5 {
                        break;
                    }
                }
                for ch in row[end].text.chars() {
                    if ch.is_ascii_digit() {
                        digits.push(ch);
                    }
                }
                if digits.len() > 19 {
                    break;
                }
                acc_box = acc_box.union(row[end].bbox);
                if (13..=19).contains(&digits.len()) && iin_valid(&digits) && luhn_valid(&digits) {
                    best = Some((end, acc_box));
                }
                if digits.len() == 19 {
                    break;
                }
                end += 1;
            }
            if let Some((best_end, bbox)) = best {
                out.push(PiiBox {
                    bbox,
                    category: PiiCategory::Card,
                });
                start = best_end + 1;
            } else {
                start += 1;
            }
        }
    }

    for w in &words {
        let label = w.text.trim_matches(|c: char| matches!(c, ':' | '：' | '=' | '-' | '(' | ')'));
        if !matches!(
            label.to_ascii_lowercase().as_str(),
            "cvv" | "cvc" | "csc" | "ccv" | "cid"
        ) {
            continue;
        }
        let lb = w.bbox;
        let lh = (lb.y1 - lb.y0).max(8.);
        let mut best: Option<(f32, OcrBox)> = None;
        for cand in &words {
            if std::ptr::eq(*w, *cand) {
                continue;
            }
            let ctext = cand.text.trim();
            if !(3..=4).contains(&ctext.len()) || !ctext.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let cb = cand.bbox;
            let right_dx = cb.x0 - lb.x1;
            let y_overlap = cb.y1.min(lb.y1) - cb.y0.max(lb.y0);
            let same_row = right_dx >= -2. && right_dx <= lh * 6. && y_overlap > 0.3 * lh;

            let below_dy = cb.y0 - lb.y1;
            let x_close = (cb.x0 - lb.x0).abs() <= lh * 4.;
            let directly_below = below_dy >= -2. && below_dy <= lh * 2.5 && x_close;

            if same_row || directly_below {
                let dist = if same_row { right_dx.max(0.) } else { below_dy.max(0.) + lh };
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, cb));
                }
            }
        }
        if let Some((_, bbox)) = best {
            out.push(PiiBox {
                bbox,
                category: PiiCategory::Cvv,
            });
        }
    }

    out
}

fn is_card_chunk(text: &str) -> bool {
    let mut digits = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if ch != '-' {
            return false;
        }
    }
    (3..=19).contains(&digits)
}

/// Merges overlapping or nearly touching same-height text boxes to a fixed point so bridging boxes
/// never leave overlapping redaction shapes behind, without horizontally merging QR/barcode boxes
/// with adjacent text lines.
pub fn merge_boxes(mut boxes: Vec<PiiBox>) -> Vec<PiiBox> {
    boxes.retain(|b| b.bbox.is_valid());
    boxes.sort_by(|a, b| {
        a.bbox
            .y0
            .total_cmp(&b.bbox.y0)
            .then_with(|| a.bbox.x0.total_cmp(&b.bbox.x0))
    });
    let mut merged: Vec<PiiBox> = Vec::with_capacity(boxes.len());
    for mut cur in boxes {
        while let Some(idx) = merged
            .iter()
            .position(|existing| boxes_overlap_meaningfully(*existing, cur))
        {
            let other = merged.swap_remove(idx);
            cur.bbox = cur.bbox.union(other.bbox);
            if other.category.priority() < cur.category.priority() {
                cur.category = other.category;
            }
        }
        merged.push(cur);
    }
    merged.sort_by(|a, b| {
        a.bbox
            .y0
            .total_cmp(&b.bbox.y0)
            .then_with(|| a.bbox.x0.total_cmp(&b.bbox.x0))
    });
    merged
}

fn boxes_overlap_meaningfully(a: PiiBox, b: PiiBox) -> bool {
    let ix0 = a.bbox.x0.max(b.bbox.x0);
    let iy0 = a.bbox.y0.max(b.bbox.y0);
    let ix1 = a.bbox.x1.min(b.bbox.x1);
    let iy1 = a.bbox.y1.min(b.bbox.y1);
    if iy1 <= iy0 {
        return false;
    }
    // Never horizontally bridge QR/barcode boxes with adjacent non-QR text (or separate QR codes),
    // and compare vertical overlap against the taller box so a tall block never absorbs a short line.
    if a.category != PiiCategory::Qr && b.category != PiiCategory::Qr {
        let max_h = (a.bbox.y1 - a.bbox.y0).max(b.bbox.y1 - b.bbox.y0).max(1.);
        let horiz_gap = (a.bbox.x0.max(b.bbox.x0) - a.bbox.x1.min(b.bbox.x1)).max(0.);
        if horiz_gap <= 8. && (iy1 - iy0) / max_h >= 0.6 {
            return true;
        }
    }
    if ix1 <= ix0 {
        return false;
    }
    let inter = (ix1 - ix0) * (iy1 - iy0);
    let area_a = (a.bbox.x1 - a.bbox.x0) * (a.bbox.y1 - a.bbox.y0);
    let area_b = (b.bbox.x1 - b.bbox.x0) * (b.bbox.y1 - b.bbox.y0);
    let smaller = area_a.min(area_b).max(1.);
    inter / smaller >= 0.35
}
