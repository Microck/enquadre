//! Local `newmean-ai/pii-small` Q4 NER via `rten` + Hugging Face `tokenizers`.

use rten::ModelOptions;
use rten_tensor::{NdTensor, prelude::*};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use tokenizers::EncodeOptions;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NerSpanOut {
    pub start: usize,
    pub end: usize,
    pub label: String,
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

type TokenizedOffsets = (Vec<u32>, Vec<(usize, usize)>);

/// Tokenizes `text` into content token IDs paired with exact UTF-8 byte offsets in `text`.
/// Uses word-level alignment (exact for WhitespaceSplit + Metaspace Unigram tokenizers such as
/// `newmean-ai/pii-small`) and falls back to sequential decoded-piece cursor matching if needed.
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
    let fallback_offsets = align_pieces_within_slice(tok, text, 0, full_ids);
    Ok((full_ids.to_vec(), fallback_offsets))
}

fn is_special_piece(raw: &str) -> bool {
    matches!(raw, "<unk>" | "[UNK]" | "<s>" | "</s>" | "<pad>" | "<mask>")
        || (raw.starts_with("<0x") && raw.ends_with('>'))
}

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

pub fn run_ner(model_dir: &Path, text: &str) -> Result<Vec<NerSpanOut>, String> {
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

    /// Runs real Q4 ONNX NER when `ENQUADRE_PII_TEST_MODEL_DIR` points to downloaded model files.
    #[test]
    fn runs_real_newmean_q4_ner_when_model_present() {
        let Ok(dir) = std::env::var("ENQUADRE_PII_TEST_MODEL_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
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

        let tok = tokenizers::from_file(dir.join("tokenizer.json")).expect("load tokenizer");
        let fused = "user€€€";
        let (_ids, offsets) = tokenize_with_offsets(&tok, fused).expect("tokenize fused unk");
        let last_end = offsets.iter().map(|&(_, e)| e).max().unwrap_or(0);
        assert_eq!(last_end, fused.len(), "trailing fused <unk> truncated: {offsets:?}");
    }
}
