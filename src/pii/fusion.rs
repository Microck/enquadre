//! Span overlap resolution, NER false-positive post-filtering, and deterministic + NER fusion.

use super::detect::{PiiCategory, PiiSpan};

/// Subtracts every `(b_start, b_end)» blocker range from `(start, end)», returning the remaining
/// non-empty uncovered sub-ranges in order.
pub(super) fn subtract_intervals(
    range: (usize, usize),
    blockers: impl IntoIterator<Item = (usize, usize)>,
) -> Vec<(usize, usize)> {
    let mut uncovered = vec![range];
    for (b_start, b_end) in blockers {
        let mut next = Vec::with_capacity(uncovered.len());
        for (s, e) in uncovered {
            if b_end <= s || b_start >= e {
                next.push((s, e));
            } else {
                if s < b_start {
                    next.push((s, b_start));
                }
                if e > b_end {
                    next.push((b_end, e));
                }
            }
        }
        uncovered = next;
        if uncovered.is_empty() {
            break;
        }
    }
    uncovered
}

pub(super) fn resolve_deterministic_overlaps(mut spans: Vec<PiiSpan>) -> Vec<PiiSpan> {
    spans.sort_by(|a, b| {
        a.category
            .priority()
            .cmp(&b.category.priority())
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| a.start.cmp(&b.start))
    });
    let mut kept: Vec<PiiSpan> = Vec::with_capacity(spans.len());
    for span in spans {
        // Subtract already-covered higher-priority sub-ranges instead of discarding the entire
        // lower-priority span so surrounding characters (for example an email wrapping an embedded
        // token) stay redacted.
        let uncovered = subtract_intervals(
            (span.start, span.end),
            kept.iter().map(|k| (k.start, k.end)),
        );
        for (s, e) in uncovered {
            kept.push(PiiSpan { start: s, end: e, ..span });
        }
    }
    kept.sort_by_key(|s| s.start);
    kept
}

/// Filters predictable false positives from newmean-ai/pii-small on developer and UI screenshots
/// (bare git commit SHAs, short UI chrome labels, code identifiers, and plain log timestamps).
pub fn filter_ner_spans(text: &str, spans: Vec<PiiSpan>) -> Vec<PiiSpan> {
    const UI_CHROME: &[&str] = &[
        "file", "edit", "view", "help", "save", "cancel", "close", "copy", "copied", "undo", "redo",
        "redact", "pixels", "blur", "black", "outside", "crop", "frame", "settings", "search",
        "filter", "seguir", "aceptar", "cerrar", "guardar", "cancelar", "done", "ok", "back",
        "next", "open", "new", "delete", "duplicate", "select", "zoom", "fit", "tools", "window",
        "run", "build", "test", "debug", "terminal", "output", "problems", "console", "source",
        "branch", "main", "master", "origin", "commit", "push", "pull", "merge", "diff", "status",
        "enquadre", "auto pii", "pii",
    ];
    const CODE_KEYWORDS: &[&str] = &[
        "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "mod", "use", "const",
        "static", "return", "match", "async", "await", "crate", "self", "super", "where", "type",
        "class", "def", "import", "from", "export", "function", "var", "interface", "package",
    ];

    spans
        .into_iter()
        .filter(|span| {
            if span.start >= span.end
                || span.end > text.len()
                || !text.is_char_boundary(span.start)
                || !text.is_char_boundary(span.end)
            {
                return false;
            }
            let slice = text[span.start..span.end].trim();
            if slice.is_empty() {
                return false;
            }
            let lower = slice.to_ascii_lowercase();

            if matches!(span.category, PiiCategory::Secret | PiiCategory::GovId | PiiCategory::Financial)
                && is_likely_git_sha(text, span.start, slice)
            {
                return false;
            }

            if matches!(span.category, PiiCategory::Person | PiiCategory::Username) {
                if slice.starts_with('@')
                    && slice[1..]
                        .chars()
                        .filter(|c| c.is_alphanumeric() || *c == '_')
                        .count()
                        < 2
                {
                    return false;
                }
                if !slice.starts_with('@') && UI_CHROME.contains(&lower.as_str()) {
                    return false;
                }
                if !slice.starts_with('@') && CODE_KEYWORDS.contains(&lower.as_str()) {
                    return false;
                }
                let prev_ctx = &text[text.floor_char_boundary(span.start.saturating_sub(4))..span.start];
                let after_path_sep = prev_ctx.ends_with("::") || prev_ctx.ends_with(": :");
                if !slice.contains(' ')
                    && (after_path_sep
                        || (span.category == PiiCategory::Person && slice.contains('_'))
                        || slice.contains("::")
                        || slice.ends_with("()"))
                {
                    return false;
                }
            }

            if span.category == PiiCategory::Dob
                && looks_like_log_timestamp(text, span.start, span.end, slice)
            {
                let line_start = text[..span.start].rfind('\n').map_or(0, |n| n + 1);
                let line_end = text[span.end..].find('\n').map_or(text.len(), |n| span.end + n);
                let ctx_start = text.floor_char_boundary(span.start.saturating_sub(32).max(line_start));
                let ctx_end = text.ceil_char_boundary((span.end + 32).min(line_end));
                let ctx = text[ctx_start..ctx_end].to_ascii_lowercase();
                let has_dob_cue = ["dob", "birth", "born", "nacim", "fech"]
                    .iter()
                    .any(|cue| ctx.contains(cue));
                if !has_dob_cue {
                    return false;
                }
            }

            true
        })
        .collect()
}

fn is_likely_git_sha(text: &str, start: usize, slice: &str) -> bool {
    let chars: Vec<char> = slice.chars().collect();
    let len = chars.len();
    if !(7..=40).contains(&len) {
        return false;
    }
    let hex_count = chars
        .iter()
        .filter(|&&c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        .count();
    let has_digit = chars.iter().any(|c| c.is_ascii_digit());
    let has_alpha = chars.iter().any(|c| ('a'..='f').contains(c));
    if !(has_digit && has_alpha) {
        return false;
    }
    let ctx_start = text.floor_char_boundary(start.saturating_sub(32));
    let ctx = text[ctx_start..start].to_ascii_lowercase();
    let secret_cue = ["secret", "token", "key", "password", "passwd", "auth"]
        .iter()
        .any(|cue| ctx.contains(cue));
    if secret_cue {
        return false;
    }
    if len == 40 && hex_count == len {
        return true;
    }
    let git_cue = ["commit", "git", "sha", "head", "merge", "rev", "ref", "tag"]
        .iter()
        .any(|cue| ctx.contains(cue));
    // With an explicit git cue, allow up to 1-2 OCR misreads (e.g., 5->S) in longer hashes.
    git_cue && (hex_count == len || (len >= 12 && hex_count * 10 >= len * 8))
}

fn looks_like_log_timestamp(text: &str, start: usize, end: usize, s: &str) -> bool {
    let b = s.as_bytes();
    let is_time = b.len() >= 8
        && b[2] == b':'
        && b[5] == b':'
        && b[..2].iter().all(|c| c.is_ascii_digit());
    if is_time {
        return true;
    }
    let is_iso_date = b.len() >= 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(|c| c.is_ascii_digit());
    if !is_iso_date {
        return false;
    }
    if b.len() > 10 {
        return true;
    }
    let after = &text.as_bytes()[end..];
    let followed_by_time = after.len() >= 6
        && matches!(after[0], b'T' | b't' | b' ')
        && after[1].is_ascii_digit()
        && after[2].is_ascii_digit()
        && after[3] == b':'
        && after[4].is_ascii_digit()
        && after[5].is_ascii_digit();
    if followed_by_time {
        return true;
    }
    let ctx_start = text.floor_char_boundary(start.saturating_sub(24));
    let ctx_end = text.ceil_char_boundary((end + 24).min(text.len()));
    let around = text[ctx_start..ctx_end].to_ascii_lowercase();
    text[..start].ends_with('[')
        || [
            "info", "warn", "error", "debug", "trace", "timestamp", "created", "updated",
            "modified", "commit",
        ]
        .iter()
        .any(|kw| around.contains(kw))
}

/// Fuses deterministic spans (priority) with filtered NER spans, subtracting overlaps and merging
/// adjacent same-category pieces separated by short whitespace.
pub fn merge_hybrid(text: &str, det: Vec<PiiSpan>, ner: Vec<PiiSpan>) -> Vec<PiiSpan> {
    let mut det_sorted = det;
    det_sorted.sort_by_key(|s| s.start);

    let filtered_ner = filter_ner_spans(text, ner);
    let mut out = det_sorted.clone();

    for sp in filtered_ner {
        let pieces = subtract_intervals(
            (sp.start, sp.end),
            det_sorted.iter().map(|b| (b.start, b.end)),
        );
        for (mut s, mut e) in pieces {
            while s < e && text[s..e].chars().next().is_some_and(char::is_whitespace) {
                s += text[s..e].chars().next().unwrap().len_utf8();
            }
            while e > s && text[s..e].chars().next_back().is_some_and(char::is_whitespace) {
                e -= text[s..e].chars().next_back().unwrap().len_utf8();
            }
            if e > s {
                out.push(PiiSpan {
                    start: s,
                    end: e,
                    category: sp.category,
                    deterministic: false,
                });
            }
        }
    }

    out.sort_by_key(|s| s.start);
    let mut merged: Vec<PiiSpan> = Vec::with_capacity(out.len());
    for sp in out {
        if let Some(prev) = merged.last_mut() {
            if prev.end > sp.start {
                if sp.end > prev.end {
                    prev.end = sp.end;
                }
                continue;
            }
            let gap = &text[prev.end..sp.start];
            if prev.category == sp.category && gap.trim().is_empty() && gap.len() <= 3 {
                prev.end = sp.end;
                continue;
            }
        }
        merged.push(sp);
    }
    merged
}
