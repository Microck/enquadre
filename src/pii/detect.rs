//! Pure-std deterministic PII/secret scanner, NER post-filter, hybrid span fusion,
//! 2D OCR card/CVV stitching, and OCR word/character box projection.
//!
//! Secret prefix patterns are adapted from Betterleaks/Gitleaks (MIT License,
//! Copyright (c) 2019-2026 Zachary Rice).

use crate::ocr::{OcrBox, OcrResult, OcrWord};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PiiCategory {
    Secret,
    Email,
    Iban,
    Card,
    Cvv,
    GovId,
    Ip,
    Phone,
    Person,
    Address,
    Username,
    Dob,
    Financial,
    Qr,
}

impl PiiCategory {
    fn priority(self) -> u8 {
        match self {
            Self::Secret => 1,
            Self::Email => 2,
            Self::Iban => 3,
            Self::Card => 4,
            Self::Cvv => 5,
            Self::GovId => 6,
            Self::Ip => 7,
            Self::Phone => 8,
            Self::Financial => 9,
            Self::Person => 10,
            Self::Address => 11,
            Self::Username => 12,
            Self::Dob => 13,
            Self::Qr => 14,
        }
    }

    pub fn from_ner_label(label: &str) -> Option<Self> {
        let ent = label.split_once('-').map_or(label, |(_, e)| e);
        match ent {
            "PERSON" | "PERSON_L2" => Some(Self::Person),
            "EMAIL" => Some(Self::Email),
            "PHONE" => Some(Self::Phone),
            "ADDRESS" | "STREET_ADDRESS" => Some(Self::Address),
            "ID_NUMBER" | "ID_IN_CONTEXT" => Some(Self::GovId),
            "FINANCIAL" => Some(Self::Financial),
            "USERNAME" => Some(Self::Username),
            "DATE_OF_BIRTH" | "DOB" => Some(Self::Dob),
            "SECRET" | "SECRET_IN_CONTEXT" => Some(Self::Secret),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PiiSpan {
    pub start: usize,
    pub end: usize,
    pub category: PiiCategory,
    pub deterministic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiiBox {
    pub bbox: OcrBox,
    pub category: PiiCategory,
}

const DNI_LETTERS: &[u8; 23] = b"TRWAGMYFPDXBNJZSQVHLCKE";

fn is_alnum_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn left_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || !is_alnum_byte(bytes[i - 1])
}

fn right_boundary(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || !is_alnum_byte(bytes[i])
}

fn left_word_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || !is_word_byte(bytes[i - 1])
}

fn right_word_boundary(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || !is_word_byte(bytes[i])
}

/// Scans `text` with curated secret prefixes, assignment/URI parsers, and checksum-validated
/// international PII rules. All returned offsets are valid UTF-8 byte indices into `text`.
pub fn scan_deterministic(text: &str) -> Vec<PiiSpan> {
    let mut out = Vec::new();
    let mut push = |start: usize, end: usize, category: PiiCategory| {
        if start < end && end <= text.len() && text.is_char_boundary(start) && text.is_char_boundary(end) {
            out.push(PiiSpan {
                start,
                end,
                category,
                deterministic: true,
            });
        }
    };

    scan_private_keys(text, &mut push);
    scan_secret_prefixes(text, &mut push);
    scan_bearer_tokens(text, &mut push);
    scan_uri_credentials(text, &mut push);
    scan_assignments(text, &mut push);
    scan_emails(text, &mut push);
    scan_credit_cards(text, &mut push);
    scan_cvv_inline(text, &mut push);
    scan_ibans(text, &mut push);
    scan_spanish_ids(text, &mut push);
    scan_us_ssn(text, &mut push);
    scan_ips(text, &mut push);
    scan_phones(text, &mut push);

    resolve_deterministic_overlaps(out)
}

fn resolve_deterministic_overlaps(mut spans: Vec<PiiSpan>) -> Vec<PiiSpan> {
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
        let mut uncovered = vec![(span.start, span.end)];
        for k in &kept {
            let mut next = Vec::with_capacity(uncovered.len());
            for (s, e) in uncovered {
                if e <= k.start || s >= k.end {
                    next.push((s, e));
                } else {
                    if s < k.start {
                        next.push((s, k.start));
                    }
                    if e > k.end {
                        next.push((k.end, e));
                    }
                }
            }
            uncovered = next;
            if uncovered.is_empty() {
                break;
            }
        }
        for (s, e) in uncovered {
            kept.push(PiiSpan { start: s, end: e, ..span });
        }
    }
    kept.sort_by_key(|s| s.start);
    kept
}

fn scan_private_keys(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find("-----BEGIN ") {
        let start = cursor + rel;
        let after_begin = start + "-----BEGIN ".len();
        let Some(end_header_rel) = text[after_begin..].find("PRIVATE KEY-----") else {
            cursor = after_begin;
            continue;
        };
        let header_mid = &text[after_begin..after_begin + end_header_rel];
        if header_mid.bytes().all(|b| b.is_ascii_uppercase() || b == b' ') {
            let body_start = after_begin + end_header_rel + "PRIVATE KEY-----".len();
            let end = if let Some(end_rel) = text[body_start..].find("-----END ")
                && let Some(tail_rel) = text[body_start + end_rel..].find("PRIVATE KEY-----")
            {
                body_start + end_rel + tail_rel + "PRIVATE KEY-----".len()
            } else {
                let mut e = body_start;
                for line in text[body_start..].split_inclusive('\n') {
                    let trimmed = line.trim();
                    if trimmed.is_empty()
                        || trimmed
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-'))
                    {
                        e += line.len();
                    } else {
                        break;
                    }
                }
                e
            };
            push(start, end, PiiCategory::Secret);
            cursor = end;
        } else {
            cursor = after_begin;
        }
    }
}

fn scan_secret_prefixes(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if !left_boundary(b, i) {
            i += 1;
            continue;
        }
        let rest = &b[i..];

        if rest.len() >= 20
            && matches!(&rest[..4], b"AKIA" | b"ASIA" | b"ABIA" | b"ACCA")
            && rest[4..20].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && right_boundary(b, i + 20)
        {
            push(i, i + 20, PiiCategory::Secret);
            i += 20;
            continue;
        }

        if rest.len() >= 40
            && matches!(&rest[..4], b"ghp_" | b"gho_" | b"ghu_" | b"ghs_" | b"ghr_")
            && rest[4..40].iter().all(|c| c.is_ascii_alphanumeric())
            && right_boundary(b, i + 40)
        {
            push(i, i + 40, PiiCategory::Secret);
            i += 40;
            continue;
        }

        if rest.starts_with(b"github_pat_") {
            let len = take_while(&rest[11..], |c| c.is_ascii_alphanumeric() || c == b'_');
            if len >= 22 {
                push(i, i + 11 + len, PiiCategory::Secret);
                i += 11 + len;
                continue;
            }
        }

        if rest.len() >= 24
            && (rest.starts_with(b"sk_live_")
                || rest.starts_with(b"sk_test_")
                || rest.starts_with(b"rk_live_")
                || rest.starts_with(b"rk_test_"))
        {
            let len = take_while(&rest[8..], |c| c.is_ascii_alphanumeric());
            if len >= 16 {
                push(i, i + 8 + len, PiiCategory::Secret);
                i += 8 + len;
                continue;
            }
        }

        if rest.len() >= 15
            && rest.starts_with(b"xox")
            && matches!(rest[3], b'b' | b'a' | b'p' | b'r' | b's')
            && rest[4] == b'-'
        {
            let len = take_while(&rest[5..], |c| c.is_ascii_alphanumeric() || c == b'-');
            if len >= 10 {
                push(i, i + 5 + len, PiiCategory::Secret);
                i += 5 + len;
                continue;
            }
        }

        if rest.starts_with(b"sk-ant-") || rest.starts_with(b"sk-proj-") || rest.starts_with(b"sk-") {
            let prefix = if rest.starts_with(b"sk-proj-") {
                8
            } else if rest.starts_with(b"sk-ant-") {
                7
            } else {
                3
            };
            let len = take_while(&rest[prefix..], |c| {
                c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
            });
            if len >= 20 {
                push(i, i + prefix + len, PiiCategory::Secret);
                i += prefix + len;
                continue;
            }
        }

        if rest.len() >= 39
            && rest.starts_with(b"AIza")
            && rest[4..39]
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
            && right_boundary(b, i + 39)
        {
            push(i, i + 39, PiiCategory::Secret);
            i += 39;
            continue;
        }

        if rest.starts_with(b"npm_") {
            let len = take_while(&rest[4..], |c| c.is_ascii_alphanumeric());
            if len >= 30 {
                push(i, i + 4 + len, PiiCategory::Secret);
                i += 4 + len;
                continue;
            }
        }
        if rest.starts_with(b"pypi-") {
            let len = take_while(&rest[5..], |c| {
                c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
            });
            if len >= 20 {
                push(i, i + 5 + len, PiiCategory::Secret);
                i += 5 + len;
                continue;
            }
        }

        if rest.starts_with(b"eyJ") && (i == 0 || !matches!(b[i - 1], b'_' | b'-')) {
            let is_jwt_ch = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
            let p1 = take_while(rest, is_jwt_ch);
            if p1 >= 11 && p1 < rest.len() && rest[p1] == b'.' {
                let p2 = take_while(&rest[p1 + 1..], is_jwt_ch);
                let dot2 = p1 + 1 + p2;
                if p2 >= 8 && dot2 < rest.len() && rest[dot2] == b'.' {
                    let p3 = take_while(&rest[dot2 + 1..], is_jwt_ch);
                    if p3 >= 8 {
                        let total = dot2 + 1 + p3;
                        push(i, i + total, PiiCategory::Secret);
                        i += total;
                        continue;
                    }
                }
            }
        }

        if rest[0].is_ascii_digit() {
            let digits = take_while(&rest[..rest.len().min(11)], |c| c.is_ascii_digit());
            if (8..=10).contains(&digits) && digits < rest.len() && rest[digits] == b':' {
                let s2 = &rest[digits + 1..];
                let tail = take_while(&s2[..s2.len().min(36)], |c| {
                    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
                });
                if tail == 35 && right_boundary(b, i + digits + 1 + tail) {
                    let total = digits + 1 + tail;
                    push(i, i + total, PiiCategory::Secret);
                    i += total;
                    continue;
                }
            }
        }

        if matches!(rest[0], b'M' | b'N') {
            let is_tok = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
            // Cap fixed-length prefix scans so repeated "M_" inputs stay linear-time.
            let p1 = take_while(&rest[..rest.len().min(27)], is_tok);
            if (24..=26).contains(&p1) && p1 < rest.len() && rest[p1] == b'.' {
                let s2 = &rest[p1 + 1..];
                let p2 = take_while(&s2[..s2.len().min(7)], is_tok);
                let dot2 = p1 + 1 + p2;
                if p2 == 6 && dot2 < rest.len() && rest[dot2] == b'.' {
                    let p3 = take_while(&rest[dot2 + 1..], is_tok);
                    if p3 >= 27 {
                        let total = dot2 + 1 + p3;
                        push(i, i + total, PiiCategory::Secret);
                        i += total;
                        continue;
                    }
                }
            }
        }

        i += 1;
    }
}

fn scan_bearer_tokens(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i + 7 < n {
        if left_word_boundary(b, i) && b[i..i + 6].eq_ignore_ascii_case(b"bearer") && b[i + 6].is_ascii_whitespace() {
            let mut j = i + 6;
            while j < n && matches!(b[j], b' ' | b'\t') {
                j += 1;
            }
            let start = j;
            let len = take_while(&b[start..], |c| {
                c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'~' | b'+' | b'/' | b'=')
            });
            if len >= 16 {
                let val = &text[start..start + len];
                if !val.starts_with('$') && !val.starts_with('<') {
                    push(start, start + len, PiiCategory::Secret);
                    i = start + len;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn scan_uri_credentials(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    const SCHEMES: &[&str] = &[
        "postgresql://",
        "postgres://",
        "mysql://",
        "mariadb://",
        "mongodb+srv://",
        "mongodb://",
        "rediss://",
        "redis://",
        "amqps://",
        "amqp://",
        "https://",
        "http://",
    ];
    let lower = text.to_ascii_lowercase();
    let b = lower.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let Some(scheme) = SCHEMES.iter().find(|s| b[i..].starts_with(s.as_bytes())) else {
            i += 1;
            continue;
        };
        if !left_word_boundary(b, i) {
            i += 1;
            continue;
        }
        let cred_start = i + scheme.len();
        let rest = &text.as_bytes()[cred_start..];
        let mut colon = None;
        let mut at = None;
        for (idx, &ch) in rest.iter().enumerate() {
            if ch.is_ascii_whitespace() || ch == b'/' {
                break;
            }
            if ch == b':' && colon.is_none() {
                colon = Some(idx);
            } else if ch == b'@' {
                at = Some(idx);
                break;
            }
        }
        if let (Some(c), Some(a)) = (colon, at)
            && c > 0
            && a > c + 1
        {
            push(cred_start, cred_start + a, PiiCategory::Secret);
            i = cred_start + a + 1;
            continue;
        }
        i = cred_start;
    }
}

fn scan_assignments(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    const KEYS: &[&str] = &[
        "aws_secret_access_key",
        "stripe_secret_key",
        "admin_password",
        "client_secret",
        "github_token",
        "db_password",
        "private_key",
        "secret_key",
        "secret-key",
        "access_key",
        "access-key",
        "auth_token",
        "auth-token",
        "jwt_token",
        "password",
        "api_key",
        "api-key",
        "apikey",
        "passwd",
        "secret",
        "token",
        "pwd",
    ];
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if !left_word_boundary(b, i) {
            i += 1;
            continue;
        }
        let Some(&key) = KEYS.iter().find(|k| {
            let kl = k.len();
            i + kl <= n
                && b[i..i + kl].eq_ignore_ascii_case(k.as_bytes())
                && right_word_boundary(b, i + kl)
        }) else {
            i += 1;
            continue;
        };
        let mut j = i + key.len();
        if j < n && matches!(b[j], b'"' | b'\'') {
            j += 1;
        }
        while j < n && matches!(b[j], b' ' | b'\t') {
            j += 1;
        }
        let sep_len = if j < n && matches!(b[j], b':' | b'=') {
            if j + 1 < n && b[j + 1] == b[j] {
                i += key.len();
                continue;
            }
            1
        } else if text[j..].starts_with('：') {
            '：'.len_utf8()
        } else if text[j..].starts_with('＝') {
            '＝'.len_utf8()
        } else {
            i += key.len();
            continue;
        };
        j += sep_len;
        while j < n && matches!(b[j], b' ' | b'\t') {
            j += 1;
        }
        if j >= n || b[j] == b'\n' || b[j] == b'\r' {
            i = j;
            continue;
        }
        let (val_start, val_end, next_i) = if matches!(b[j], b'"' | b'\'') {
            let quote = b[j];
            let start = j + 1;
            let mut k = start;
            while k < n && b[k] != quote && b[k] != b'\n' && b[k] != b'\r' {
                if b[k] == b'\\' && k + 1 < n {
                    k += 2;
                } else {
                    k += 1;
                }
            }
            if k < n && b[k] == quote {
                (start, k, k + 1)
            } else {
                (start, k, k)
            }
        } else {
            let start = j;
            let mut k = start;
            while k < n
                && !b[k].is_ascii_whitespace()
                && !matches!(b[k], b',' | b';' | b'"' | b'\'' | b'}' | b']' | b')')
            {
                k += 1;
            }
            (start, k, k)
        };
        let val = text[val_start..val_end].trim();
        if is_plausible_secret_value(key, val) {
            push(val_start, val_end, PiiCategory::Secret);
        }
        i = next_i.max(i + key.len());
    }
}

fn is_plausible_secret_value(key: &str, val: &str) -> bool {
    if val.len() < 4 {
        return false;
    }
    let lower = val.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "none" | "null" | "true" | "false" | "string" | "option" | "str" | "bool" | "usize" | "changeme" | "example" | "placeholder" | "redacted"
    ) {
        return false;
    }
    if val.starts_with('$') || val.starts_with('<') || val.starts_with('{') || val.starts_with("env(") {
        return false;
    }
    if val.bytes().all(|b| matches!(b, b'*' | b'.' | b'x' | b'X' | b'-' | b'_')) {
        return false;
    }
    if key.eq_ignore_ascii_case("token") && val.len() < 8 && val.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    true
}

fn scan_emails(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let is_local = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'%' | b'+' | b'-');
    let is_dom = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    let mut i = 0;
    while i < n {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let mut s = i;
        while s > 0 && is_local(b[s - 1]) {
            s -= 1;
        }
        while s < i && matches!(b[s], b'.' | b'-') {
            s += 1;
        }
        if s == i || (s > 0 && is_local(b[s - 1])) {
            i += 1;
            continue;
        }
        let mut e = i + 1;
        let mut labels = 0usize;
        let mut last_label_start = e;
        let mut valid_domain = true;
        while e < n {
            let label_start = e;
            let len = take_while(&b[e..], is_dom);
            if len == 0 || b[label_start] == b'-' || b[label_start + len - 1] == b'-' {
                valid_domain = false;
                break;
            }
            labels += 1;
            last_label_start = label_start;
            e += len;
            if e < n && b[e] == b'.' && e + 1 < n && is_dom(b[e + 1]) {
                e += 1;
            } else {
                break;
            }
        }
        let tld = &b[last_label_start..e];
        if valid_domain
            && labels >= 2
            && tld.len() >= 2
            && tld.iter().all(|c| c.is_ascii_alphabetic())
            && (e == n || !is_dom(b[e]))
        {
            let email = &text[s..e];
            if !is_non_pii_dev_email(text, s, email) {
                push(s, e, PiiCategory::Email);
            }
            i = e;
            continue;
        }
        i += 1;
    }
}

fn is_non_pii_dev_email(text: &str, start: usize, email: &str) -> bool {
    let lower = email.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "git@github.com" | "git@gitlab.com" | "git@bitbucket.org" | "git@ssh.dev.azure.com"
    ) {
        return true;
    }
    let prefix = text[..start].trim_end();
    if let Some(last_word) = prefix.split_whitespace().last()
        && last_word.eq_ignore_ascii_case("ssh")
    {
        return true;
    }
    false
}

pub fn luhn_valid(digits: &str) -> bool {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (idx, b) in digits.bytes().rev().enumerate() {
        let mut d = u32::from(b - b'0');
        if idx % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum.is_multiple_of(10)
}

pub fn iin_valid(digits: &str) -> bool {
    let b = digits.as_bytes();
    if b.len() < 13 || b.len() > 19 {
        return false;
    }
    let p2: u32 = digits[..2].parse().unwrap_or(0);
    let p4: u32 = digits[..4].parse().unwrap_or(0);
    b[0] == b'4'
        || (51..=55).contains(&p2)
        || (2221..=2720).contains(&p4)
        || p2 == 34
        || p2 == 37
        || p4 == 6011
        || p2 == 65
        || (644..=649).contains(&(p4 / 10))
        || (3528..=3589).contains(&p4)
        || (300..=305).contains(&(p4 / 10))
        || p2 == 36
        || p2 == 38
}

fn scan_credit_cards(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if !b[i].is_ascii_digit() || !left_boundary(b, i) {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut digits = String::with_capacity(20);
        let mut sep_run = 0usize;
        let mut last_digit_end = i;
        while j < n {
            if b[j].is_ascii_digit() {
                digits.push(b[j] as char);
                last_digit_end = j + 1;
                sep_run = 0;
                if digits.len() > 19 {
                    break;
                }
            } else if matches!(b[j], b' ' | b'-') && sep_run < 3 {
                sep_run += 1;
            } else {
                break;
            }
            j += 1;
        }
        if (13..=19).contains(&digits.len())
            && right_boundary(b, last_digit_end)
            && iin_valid(&digits)
            && luhn_valid(&digits)
        {
            push(i, last_digit_end, PiiCategory::Card);
            i = last_digit_end;
            continue;
        }
        i += take_while(&b[i..], |c| c.is_ascii_digit()).max(1);
    }
}

fn scan_cvv_inline(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    const LABELS: &[&str] = &["cvv", "cvc", "csc", "ccv", "cid"];
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i + 3 <= n {
        if left_word_boundary(b, i)
            && right_word_boundary(b, i + 3)
            && LABELS.iter().any(|l| b[i..i + 3].eq_ignore_ascii_case(l.as_bytes()))
        {
            let mut j = i + 3;
            while j < n && matches!(b[j], b' ' | b'\t') {
                j += 1;
            }
            if j < n && matches!(b[j], b':' | b'=') {
                j += 1;
            } else if text[j..].starts_with('：') {
                j += '：'.len_utf8();
            }
            while j < n && matches!(b[j], b' ' | b'\t') {
                j += 1;
            }
            let digits = take_while(&b[j..], |c| c.is_ascii_digit());
            if (3..=4).contains(&digits) && right_boundary(b, j + digits) {
                push(j, j + digits, PiiCategory::Cvv);
                i = j + digits;
                continue;
            }
        }
        i += 1;
    }
}

fn iban_country_len(cc: &[u8]) -> Option<usize> {
    Some(match cc {
        b"NO" => 15,
        b"BE" => 16,
        b"DK" | b"FI" | b"FO" | b"GL" | b"NL" => 18,
        b"MK" | b"SI" => 19,
        b"AT" | b"BA" | b"EE" | b"KZ" | b"LT" | b"LU" => 20,
        b"CH" | b"CR" | b"HR" | b"LI" | b"LV" => 21,
        b"BH" | b"BG" | b"DE" | b"GB" | b"GE" | b"IE" | b"ME" | b"RS" => 22,
        b"AE" | b"GI" | b"IL" | b"TL" => 23,
        b"AD" | b"CZ" | b"ES" | b"MD" | b"PK" | b"RO" | b"SA" | b"SE" | b"SK" | b"VG" => 24,
        b"PT" => 25,
        b"IS" | b"TR" => 26,
        b"FR" | b"GR" | b"IT" | b"MC" | b"SM" => 27,
        b"AL" | b"AZ" | b"BY" | b"CY" | b"DO" | b"GT" | b"HU" | b"LB" | b"PL" => 28,
        b"BR" | b"PS" | b"QA" | b"UA" => 29,
        b"JO" | b"KW" | b"MU" => 30,
        b"MT" => 31,
        b"LC" => 32,
        _ => return None,
    })
}

pub fn iban_valid(raw: &str) -> bool {
    let cleaned: Vec<u8> = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| b.to_ascii_uppercase())
        .collect();
    if !(15..=34).contains(&cleaned.len()) {
        return false;
    }
    if !cleaned[0].is_ascii_uppercase()
        || !cleaned[1].is_ascii_uppercase()
        || !cleaned[2].is_ascii_digit()
        || !cleaned[3].is_ascii_digit()
        || !cleaned[4..].iter().all(|c| c.is_ascii_alphanumeric())
    {
        return false;
    }
    if let Some(expected) = iban_country_len(&cleaned[..2])
        && cleaned.len() != expected
    {
        return false;
    }
    let mut rem = 0u32;
    for &ch in cleaned[4..].iter().chain(&cleaned[..4]) {
        if ch.is_ascii_digit() {
            rem = (rem * 10 + u32::from(ch - b'0')) % 97;
        } else {
            let val = u32::from(ch - b'A') + 10;
            rem = (rem * 100 + val) % 97;
        }
    }
    rem == 1
}

fn scan_ibans(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i + 15 <= n {
        if left_boundary(b, i)
            && b[i].is_ascii_uppercase()
            && b[i + 1].is_ascii_uppercase()
            && b[i + 2].is_ascii_digit()
            && b[i + 3].is_ascii_digit()
        {
            let target_len = iban_country_len(&b[i..i + 2]);
            let mut j = i + 4;
            let mut count = 4usize;
            let mut spaces = 0usize;
            let mut last_alnum = j;
            while j < n && count < 34 {
                if b[j].is_ascii_uppercase() || b[j].is_ascii_digit() {
                    count += 1;
                    last_alnum = j + 1;
                    spaces = 0;
                    if target_len == Some(count) {
                        break;
                    }
                } else if b[j] == b' ' && spaces < 3 {
                    spaces += 1;
                } else {
                    break;
                }
                j += 1;
            }
            if count >= 15 && right_boundary(b, last_alnum) && iban_valid(&text[i..last_alnum]) {
                push(i, last_alnum, PiiCategory::Iban);
                i = last_alnum;
                continue;
            }
        }
        i += 1;
    }
}

pub fn valid_dni(digits: &str, letter: u8) -> bool {
    digits.len() == 8
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits
            .parse::<usize>()
            .is_ok_and(|n| DNI_LETTERS[n % 23] == letter.to_ascii_uppercase())
}

pub fn valid_nie(prefix: u8, digits: &str, letter: u8) -> bool {
    let lead = match prefix.to_ascii_uppercase() {
        b'X' => 0usize,
        b'Y' => 1,
        b'Z' => 2,
        _ => return false,
    };
    digits.len() == 7
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits
            .parse::<usize>()
            .is_ok_and(|n| DNI_LETTERS[(lead * 10_000_000 + n) % 23] == letter.to_ascii_uppercase())
}

pub fn valid_cif(prefix: u8, digits: &str, ctrl: u8) -> bool {
    let prefix = prefix.to_ascii_uppercase();
    if !b"ABCDEFGHJNPQRSUVW".contains(&prefix) || digits.len() != 7 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (idx, ch) in digits.bytes().enumerate() {
        let d = u32::from(ch - b'0');
        if idx % 2 == 0 {
            let doubled = d * 2;
            sum += doubled / 10 + doubled % 10;
        } else {
            sum += d;
        }
    }
    let code = ((10 - (sum % 10)) % 10) as usize;
    let ctrl = ctrl.to_ascii_uppercase();
    let letter_ctrl = b"JABCDEFGHI"[code];
    let digit_ctrl = b'0' + code as u8;
    if b"KPQRSNW".contains(&prefix) {
        ctrl == letter_ctrl
    } else if b"ABEH".contains(&prefix) {
        ctrl == digit_ctrl
    } else {
        ctrl == digit_ctrl || ctrl == letter_ctrl
    }
}

fn scan_spanish_ids(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if !left_boundary(b, i) {
            i += 1;
            continue;
        }
        if i + 9 <= n && b[i..i + 8].iter().all(|c| c.is_ascii_digit()) {
            let (lpos, end) = if i + 10 <= n && matches!(b[i + 8], b'-' | b' ') {
                (i + 9, i + 10)
            } else {
                (i + 8, i + 9)
            };
            if end <= n
                && b[lpos].is_ascii_uppercase()
                && right_boundary(b, end)
                && valid_dni(&text[i..i + 8], b[lpos])
            {
                push(i, end, PiiCategory::GovId);
                i = end;
                continue;
            }
        }
        if i + 9 <= n && matches!(b[i], b'X' | b'Y' | b'Z') {
            let dstart = if matches!(b[i + 1], b'-' | b' ') { i + 2 } else { i + 1 };
            if dstart + 8 <= n && b[dstart..dstart + 7].iter().all(|c| c.is_ascii_digit()) {
                let lpos = if dstart + 9 <= n && matches!(b[dstart + 7], b'-' | b' ') {
                    dstart + 8
                } else {
                    dstart + 7
                };
                let end = lpos + 1;
                if end <= n
                    && b[lpos].is_ascii_uppercase()
                    && right_boundary(b, end)
                    && valid_nie(b[i], &text[dstart..dstart + 7], b[lpos])
                {
                    push(i, end, PiiCategory::GovId);
                    i = end;
                    continue;
                }
            }
        }
        if i + 9 <= n && b"ABCDEFGHJNPQRSUVW".contains(&b[i]) {
            let dstart = if b[i + 1] == b'-' { i + 2 } else { i + 1 };
            if dstart + 8 <= n && b[dstart..dstart + 7].iter().all(|c| c.is_ascii_digit()) {
                let cpos = if dstart + 9 <= n && b[dstart + 7] == b'-' {
                    dstart + 8
                } else {
                    dstart + 7
                };
                let end = cpos + 1;
                if end <= n
                    && (b[cpos].is_ascii_digit() || (b'A'..=b'J').contains(&b[cpos]))
                    && right_boundary(b, end)
                    && valid_cif(b[i], &text[dstart..dstart + 7], b[cpos])
                {
                    push(i, end, PiiCategory::GovId);
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn scan_us_ssn(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i + 11 <= n {
        if left_boundary(b, i)
            && right_boundary(b, i + 11)
            && b[i + 3] == b'-'
            && b[i + 6] == b'-'
            && b[i..i + 3].iter().all(|c| c.is_ascii_digit())
            && b[i + 4..i + 6].iter().all(|c| c.is_ascii_digit())
            && b[i + 7..i + 11].iter().all(|c| c.is_ascii_digit())
        {
            let area = &b[i..i + 3];
            let group = &b[i + 4..i + 6];
            let serial = &b[i + 7..i + 11];
            if area != b"000" && area != b"666" && area[0] != b'9' && group != b"00" && serial != b"0000" {
                push(i, i + 11, PiiCategory::GovId);
                i += 11;
                continue;
            }
        }
        i += 1;
    }
}

fn scan_ips(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if b[i].is_ascii_digit() && (i == 0 || (!is_alnum_byte(b[i - 1]) && b[i - 1] != b'.')) {
            let len = take_while(&b[i..], |c| c.is_ascii_digit() || c == b'.');
            let cand = &text[i..i + len];
            if cand.bytes().filter(|c| *c == b'.').count() == 3
                && (i + len == n || (!is_alnum_byte(b[i + len]) && b[i + len] != b'.'))
                && cand.split('.').all(|part| !part.is_empty() && !(part.len() > 1 && part.starts_with('0')))
                && cand.parse::<Ipv4Addr>().is_ok()
            {
                let preceded_by_version = text[..i]
                    .split_whitespace()
                    .last()
                    .is_some_and(|w| w.eq_ignore_ascii_case("version") || w.eq_ignore_ascii_case("ver"));
                if !preceded_by_version {
                    push(i, i + len, PiiCategory::Ip);
                    i += len;
                    continue;
                }
            }
        }
        if (b[i].is_ascii_hexdigit() || b[i] == b':')
            && (i == 0 || (!is_alnum_byte(b[i - 1]) && b[i - 1] != b':'))
        {
            let len = take_while(&b[i..], |c| c.is_ascii_hexdigit() || c == b':');
            if len >= 4 {
                let slice = &text[i..i + len];
                let trimmed_start = slice.len() - slice.trim_start_matches(':').len();
                let s = i + if slice.starts_with("::") { 0 } else { trimmed_start };
                let mut e = i + len;
                while e > s && b[e - 1] == b':' && !(e >= s + 2 && b[e - 2] == b':') {
                    e -= 1;
                }
                if e > s {
                    let cand = &text[s..e];
                    if cand.bytes().filter(|c| *c == b':').count() >= 2
                        && cand.bytes().any(|c| c.is_ascii_hexdigit())
                        && cand.parse::<Ipv6Addr>().is_ok()
                        && (cand.contains("::") || cand.bytes().filter(|c| *c == b':').count() >= 3)
                    {
                        push(s, e, PiiCategory::Ip);
                        i = e;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
}

fn scan_phones(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        let starts_phone = b[i] == b'+' || b[i] == b'(' || b[i].is_ascii_digit();
        if !starts_phone || (i > 0 && (is_alnum_byte(b[i - 1]) || b[i - 1] == b'.')) {
            i += 1;
            continue;
        }
        if i + 10 <= n
            && b[i..i + 4].iter().all(|c| c.is_ascii_digit())
            && b[i + 4] == b'-'
            && b[i + 5..i + 7].iter().all(|c| c.is_ascii_digit())
            && b[i + 7] == b'-'
            && b[i + 8..i + 10].iter().all(|c| c.is_ascii_digit())
        {
            i += 10;
            continue;
        }

        let mut j = i;
        let mut digits = String::with_capacity(16);
        let mut last_digit_end = i;
        let mut has_plus = false;
        let mut has_sep = false;
        let mut sep_run = 0usize;
        let mut best_valid_end: Option<usize> = None;
        while j < n {
            let c = b[j];
            if c == b'+' && j == i {
                has_plus = true;
            } else if c.is_ascii_digit() {
                digits.push(c as char);
                last_digit_end = j + 1;
                sep_run = 0;
                if digits.len() > 15 {
                    break;
                }
                // Retain the longest valid boundary so an adjacent second phone number does not
                // invalidate the first one when the combined digit run exceeds 15.
                if is_valid_phone(text, i, last_digit_end, &digits, has_plus, has_sep) {
                    best_valid_end = Some(last_digit_end);
                }
            } else if matches!(c, b' ' | b'-' | b'.' | b'(' | b')') && sep_run < 2 {
                if !digits.is_empty() || c == b'(' {
                    has_sep = true;
                }
                sep_run += 1;
            } else {
                break;
            }
            j += 1;
        }
        if let Some(end) = best_valid_end {
            push(i, end, PiiCategory::Phone);
            i = end;
            continue;
        }
        if last_digit_end > i
            && (last_digit_end == n || !(is_alnum_byte(b[last_digit_end]) || b[last_digit_end] == b'.'))
        {
            let raw = &text[i..last_digit_end];
            let is_ssn_shape = raw.len() == 11
                && raw.as_bytes()[3] == b'-'
                && raw.as_bytes()[6] == b'-'
                && digits.len() == 9;
            if raw.parse::<Ipv4Addr>().is_ok() || is_ssn_shape {
                i = last_digit_end;
                continue;
            }
        }
        i += 1;
    }
}

fn is_valid_phone(
    text: &str,
    start: usize,
    end: usize,
    digits: &str,
    has_plus: bool,
    has_sep: bool,
) -> bool {
    let b = text.as_bytes();
    let n = b.len();
    if end <= start || (end < n && (is_alnum_byte(b[end]) || b[end] == b'.')) {
        return false;
    }
    let raw = &text[start..end];
    let is_ssn_shape = raw.len() == 11
        && raw.as_bytes()[3] == b'-'
        && raw.as_bytes()[6] == b'-'
        && digits.len() == 9;
    if raw.parse::<Ipv4Addr>().is_ok() || is_ssn_shape {
        return false;
    }

    let is_es = {
        let nat = if let Some(d) = digits.strip_prefix("0034") {
            Some(d)
        } else if digits.len() == 11 && digits.starts_with("34") && (has_plus || has_sep) {
            Some(&digits[2..])
        } else if !has_plus && digits.len() == 9 {
            Some(digits)
        } else {
            None
        };
        nat.is_some_and(|d| {
            d.len() == 9 && matches!(d.as_bytes()[0], b'6' | b'7' | b'8' | b'9')
        })
    };

    let is_us = {
        let nat = if digits.len() == 11 && digits.starts_with('1') && (has_plus || has_sep) {
            Some(&digits[1..])
        } else if !has_plus && digits.len() == 10 && has_sep {
            Some(digits)
        } else {
            None
        };
        nat.is_some_and(|d| {
            d.len() == 10
                && (b'2'..=b'9').contains(&d.as_bytes()[0])
                && (b'2'..=b'9').contains(&d.as_bytes()[3])
        })
    };

    let is_e164 = has_plus
        && (8..=15).contains(&digits.len())
        && (has_sep || digits.len() >= 10)
        && (!(digits.starts_with('1') || digits.starts_with("34")) || digits.len() == 11);

    is_es || is_us || is_e164
}

fn take_while(bytes: &[u8], pred: impl Fn(u8) -> bool) -> usize {
    bytes.iter().take_while(|&&c| pred(c)).count()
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
            if span.start >= span.end || span.end > text.len()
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
                    && slice[1..].bytes().filter(|b| b.is_ascii_alphanumeric() || *b == b'_').count() < 2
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

            if span.category == PiiCategory::Dob && looks_like_log_timestamp(slice) {
                let ctx_start = text.floor_char_boundary(span.start.saturating_sub(32));
                let ctx = text[ctx_start..span.start].to_ascii_lowercase();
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

fn looks_like_log_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(|c| c.is_ascii_digit()))
        || (b.len() >= 8 && b[2] == b':' && b[5] == b':' && b[..2].iter().all(|c| c.is_ascii_digit()))
}

/// Fuses deterministic spans (priority) with filtered NER spans, subtracting overlaps and merging
/// adjacent same-category pieces separated by short whitespace.
pub fn merge_hybrid(text: &str, det: Vec<PiiSpan>, ner: Vec<PiiSpan>) -> Vec<PiiSpan> {
    let mut det_sorted = det;
    det_sorted.sort_by_key(|s| s.start);

    let filtered_ner = filter_ner_spans(text, ner);
    let mut out = det_sorted.clone();

    for sp in filtered_ner {
        let mut pieces = vec![(sp.start, sp.end)];
        for blocker in &det_sorted {
            let mut next = Vec::with_capacity(pieces.len());
            for (s, e) in pieces {
                if blocker.end <= s || blocker.start >= e {
                    next.push((s, e));
                } else {
                    if s < blocker.start {
                        next.push((s, blocker.start));
                    }
                    if blocker.end < e {
                        next.push((blocker.end, e));
                    }
                }
            }
            pieces = next;
        }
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

/// Flattens an OcrResult into canonical text (lines joined by newline, words by single space)
/// alongside each word's exact byte range in that text.
pub fn build_indexed_text(ocr: &OcrResult) -> (String, Vec<(usize, usize, usize, usize)>) {
    let mut text = String::new();
    let mut index = Vec::new();
    for (li, line) in ocr.lines.iter().enumerate() {
        if li > 0 {
            text.push('\n');
        }
        if line.words.is_empty() {
            text.push_str(&line.text);
            continue;
        }
        for (wi, word) in line.words.iter().enumerate() {
            if wi > 0 {
                text.push(' ');
            }
            let start = text.len();
            text.push_str(&word.text);
            let end = text.len();
            index.push((start, end, li, wi));
        }
    }
    (text, index)
}

/// Projects character spans back onto OCR word/character boxes, using exact OcrChar quads
/// when available and failing safe to the full word box otherwise.
pub fn project_spans_to_boxes(
    ocr: &OcrResult,
    word_index: &[(usize, usize, usize, usize)],
    spans: &[PiiSpan],
) -> Vec<PiiBox> {
    let mut boxes = Vec::new();
    for span in spans {
        let mut line_acc: Option<(usize, OcrBox)> = None;
        for &(w_start, w_end, li, wi) in word_index {
            if w_end <= span.start {
                continue;
            }
            if w_start >= span.end {
                break;
            }
            let word = &ocr.lines[li].words[wi];
            let local_start = span.start.saturating_sub(w_start);
            let local_end = span.end.min(w_end) - w_start;
            let Some(wbox) = sub_word_box(word, local_start, local_end) else {
                continue;
            };
            match &mut line_acc {
                Some((acc_line, acc_box)) if *acc_line == li => {
                    *acc_box = acc_box.union(wbox);
                }
                Some((_, acc_box)) => {
                    boxes.push(PiiBox {
                        bbox: *acc_box,
                        category: span.category,
                    });
                    line_acc = Some((li, wbox));
                }
                None => {
                    line_acc = Some((li, wbox));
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
        for ch in &word.chars {
            let next = byte_pos + ch.ch.len_utf8();
            if next > local_start && byte_pos < local_end && ch.bbox.is_valid() {
                acc = Some(match acc {
                    Some(b) => b.union(ch.bbox),
                    None => ch.bbox,
                });
            }
            byte_pos = next;
        }
        if let Some(b) = acc {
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

/// Merges overlapping or nearly touching boxes to a fixed point so bridging boxes never leave
/// overlapping redaction shapes behind.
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
            .position(|existing| boxes_overlap_meaningfully(existing.bbox, cur.bbox))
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

fn boxes_overlap_meaningfully(a: OcrBox, b: OcrBox) -> bool {
    let ix0 = a.x0.max(b.x0);
    let iy0 = a.y0.max(b.y0);
    let ix1 = a.x1.min(b.x1);
    let iy1 = a.y1.min(b.y1);
    if iy1 <= iy0 {
        return false;
    }
    let min_h = (a.y1 - a.y0).min(b.y1 - b.y0).max(1.);
    let horiz_gap = (a.x0.max(b.x0) - a.x1.min(b.x1)).max(0.);
    if horiz_gap <= 8. && (iy1 - iy0) / min_h >= 0.6 {
        return true;
    }
    if ix1 <= ix0 {
        return false;
    }
    let inter = (ix1 - ix0) * (iy1 - iy0);
    let area_a = (a.x1 - a.x0) * (a.y1 - a.y0);
    let area_b = (b.x1 - b.x0) * (b.y1 - b.y0);
    let smaller = area_a.min(area_b).max(1.);
    inter / smaller >= 0.35
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::{OcrChar, OcrLine};

    fn found<'a>(text: &'a str, spans: &[PiiSpan]) -> Vec<(PiiCategory, &'a str)> {
        spans.iter().map(|s| (s.category, &text[s.start..s.end])).collect()
    }

    #[test]
    fn detects_secrets_quoted_passwords_and_connection_uris() {
        let text = concat!(
            "AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE\n",
            "GITHUB=ghp_1234567890abcdefghijklmnopqrstuvwxyz\n",
            "STRIPE=sk_live_51H1234567890abcdef\n",
            "Authorization: Bearer tok_super_secret_bearer_value_9981\n",
            "password = \"correct horse battery staple\"\n",
            "\"api_key\": 'my secret multi word key'\n",
            "DATABASE_URL=postgres://admin:S3cr3tPass!@db.internal:5432/prod\n",
            "JWT=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3OCJ9.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c\n"
        );
        let hits = found(text, &scan_deterministic(text));
        assert!(hits.contains(&(PiiCategory::Secret, "AKIAIOSFODNN7EXAMPLE")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "ghp_1234567890abcdefghijklmnopqrstuvwxyz")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "sk_live_51H1234567890abcdef")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "tok_super_secret_bearer_value_9981")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "correct horse battery staple")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "my secret multi word key")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "admin:S3cr3tPass!")), "{hits:?}");
        assert!(hits.iter().any(|(c, v)| *c == PiiCategory::Secret && v.starts_with("eyJhbGci")), "{hits:?}");
    }

    #[test]
    fn validates_spanish_ids_iban_luhn_cvv_ssn_ips_emails_and_phones() {
        let text = concat!(
            "DNI 12345678Z NIE X1234567L CIF B12345674\n",
            "Bad DNI 12345678A Bad IBAN ES00 2100 0418 4502 0005 1332\n",
            "IBAN ES91 2100 0418 4502 0005 1332\n",
            "Card 4532   0151   1283   0366 CVV: 842\n",
            "Bad card 4532 0151 1283 0367\n",
            "SSN 123-45-6789 Bad SSN 000-12-3456 666-12-3456 912-12-3456\n",
            "IP 192.168.1.42 Bad IP 999.999.999.999 IPv6 2001:db8::8a2e:370:7334\n",
            "Email marcos.garcia@example.es git@github.com ssh deploy@prod.example.com\n",
            "ES +34 612 345 678 US (415) 555-2671 Date 2026-12-29\n"
        );
        let hits = found(text, &scan_deterministic(text));
        assert!(hits.contains(&(PiiCategory::GovId, "12345678Z")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "X1234567L")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "B12345674")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "12345678A"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Iban, "ES91 2100 0418 4502 0005 1332")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| v.starts_with("ES00")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Card, "4532   0151   1283   0366")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "4532 0151 1283 0367"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Cvv, "842")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "123-45-6789")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| matches!(*v, "000-12-3456" | "666-12-3456" | "912-12-3456")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Ip, "192.168.1.42")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Ip, "2001:db8::8a2e:370:7334")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "999.999.999.999"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Email, "marcos.garcia@example.es")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "git@github.com"), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "deploy@prod.example.com"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Phone, "+34 612 345 678")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Phone, "(415) 555-2671")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "2026-12-29"), "{hits:?}");
    }

    #[test]
    fn ner_post_filter_suppresses_git_shas_ui_chrome_and_code_identifiers() {
        let text = "commit 49ce8dae94d8a1a15aaa24c59e91b670e0698c7e\n// commit 4f9a2b1c8d7e6fSa4b3c2d1e\n@©@@ Cancel Save Marcos García let s = Status::Ready; let user_profile = 1;";
        let sha_start = text.find("49ce8dae").unwrap();
        let sha24_start = text.find("4f9a2b1c").unwrap();
        let sym_start = text.find("@©@@").unwrap();
        let cancel_start = text.find("Cancel").unwrap();
        let name_start = text.find("Marcos").unwrap();
        let ready_start = text.find("Ready").unwrap();
        let ident_start = text.find("user_profile").unwrap();
        let ner = vec![
            PiiSpan { start: sha_start, end: sha_start + 40, category: PiiCategory::Secret, deterministic: false },
            PiiSpan { start: sha24_start, end: sha24_start + 24, category: PiiCategory::Secret, deterministic: false },
            PiiSpan { start: sym_start, end: sym_start + "@©@@".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: cancel_start, end: cancel_start + 6, category: PiiCategory::Person, deterministic: false },
            PiiSpan { start: name_start, end: name_start + "Marcos García".len(), category: PiiCategory::Person, deterministic: false },
            PiiSpan { start: ready_start, end: ready_start + "Ready".len(), category: PiiCategory::Person, deterministic: false },
            PiiSpan { start: ident_start, end: ident_start + "user_profile".len(), category: PiiCategory::Person, deterministic: false },
        ];
        let kept = filter_ner_spans(text, ner);
        assert_eq!(found(text, &kept), vec![(PiiCategory::Person, "Marcos García")]);
    }

    #[test]
    fn stitches_ocr_split_credit_cards_and_nearby_cvv_in_2d() {
        let word = |text: &str, x0: f32, y0: f32, x1: f32, y1: f32| OcrWord {
            text: text.into(),
            bbox: OcrBox { x0, y0, x1, y1 },
            confidence: Some(0.95),
            chars: Vec::new(),
        };
        let ocr = OcrResult {
            width: 600,
            height: 200,
            lines: vec![
                OcrLine {
                    text: "4532 0151".into(),
                    bbox: OcrBox { x0: 20., y0: 40., x1: 140., y1: 60. },
                    confidence: None,
                    words: vec![word("4532", 20., 40., 70., 60.), word("0151", 85., 40., 140., 60.)],
                },
                OcrLine {
                    text: "1283 0366".into(),
                    bbox: OcrBox { x0: 155., y0: 41., x1: 275., y1: 61. },
                    confidence: None,
                    words: vec![word("1283", 155., 41., 210., 61.), word("0366", 225., 41., 275., 61.)],
                },
                OcrLine {
                    text: "CVV".into(),
                    bbox: OcrBox { x0: 20., y0: 90., x1: 60., y1: 110. },
                    confidence: None,
                    words: vec![word("CVV", 20., 90., 60., 110.)],
                },
                OcrLine {
                    text: "842".into(),
                    bbox: OcrBox { x0: 22., y0: 118., x1: 62., y1: 138. },
                    confidence: None,
                    words: vec![word("842", 22., 118., 62., 138.)],
                },
            ],
        };
        let boxes = scan_ocr_2d(&ocr);
        assert!(boxes.iter().any(|b| b.category == PiiCategory::Card && b.bbox.x0 == 20. && b.bbox.x1 == 275.), "{boxes:?}");
        assert!(boxes.iter().any(|b| b.category == PiiCategory::Cvv && b.bbox.x0 == 22. && b.bbox.y0 == 118.), "{boxes:?}");
    }

    #[test]
    fn projects_char_level_quads_for_sub_word_secret() {
        let raw = "KEY=AKIAIOSFODNN7EXAMPLE";
        let chars: Vec<OcrChar> = raw
            .chars()
            .enumerate()
            .map(|(i, ch)| OcrChar {
                ch,
                bbox: OcrBox { x0: (i * 10) as f32, y0: 10., x1: ((i + 1) * 10) as f32, y1: 30. },
                confidence: Some(0.99),
            })
            .collect();
        let ocr = OcrResult {
            width: 300,
            height: 50,
            lines: vec![OcrLine {
                text: raw.into(),
                bbox: OcrBox { x0: 0., y0: 10., x1: 240., y1: 30. },
                confidence: Some(0.99),
                words: vec![OcrWord {
                    text: raw.into(),
                    bbox: OcrBox { x0: 0., y0: 10., x1: 240., y1: 30. },
                    confidence: Some(0.99),
                    chars,
                }],
            }],
        };
        let (text, idx) = build_indexed_text(&ocr);
        let spans = scan_deterministic(&text);
        let boxes = project_spans_to_boxes(&ocr, &idx, &spans);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].bbox, OcrBox { x0: 40., y0: 10., x1: 240., y1: 30. });
    }

    #[test]
    fn sub_word_secret_without_char_boxes_fails_safe_to_full_word_box() {
        let raw = "api_key=AKIAIOSFODNN7EXAMPLE";
        let word_box = OcrBox { x0: 12., y0: 10., x1: 220., y1: 30. };
        let ocr = OcrResult {
            width: 300,
            height: 50,
            lines: vec![OcrLine {
                text: raw.into(),
                bbox: word_box,
                confidence: Some(0.95),
                words: vec![OcrWord {
                    text: raw.into(),
                    bbox: word_box,
                    confidence: Some(0.95),
                    chars: Vec::new(),
                }],
            }],
        };
        let (text, idx) = build_indexed_text(&ocr);
        let spans = scan_deterministic(&text);
        let boxes = project_spans_to_boxes(&ocr, &idx, &spans);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].bbox, word_box);
    }

    #[test]
    fn ner_filter_keeps_underscore_usernames_and_drops_snake_case_person() {
        let text = "Handle @marcos_dev and john_doe with var user_id";
        let h1 = text.find("@marcos_dev").unwrap();
        let h2 = text.find("john_doe").unwrap();
        let v = text.find("user_id").unwrap();
        let ner = vec![
            PiiSpan { start: h1, end: h1 + "@marcos_dev".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: h2, end: h2 + "john_doe".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: v, end: v + "user_id".len(), category: PiiCategory::Person, deterministic: false },
        ];
        let fused = merge_hybrid(text, Vec::new(), ner);
        let kept: Vec<&str> = fused.iter().map(|s| &text[s.start..s.end]).collect();
        assert_eq!(kept, vec!["@marcos_dev", "john_doe"]);
    }

    #[test]
    fn deterministic_overlap_preserves_surrounding_email_around_embedded_secret() {
        let text = "user+ghp_123456789012345678901234567890123456@example.com";
        let spans = scan_deterministic(text);
        let mut covered = vec![false; text.len()];
        for s in &spans {
            for b in &mut covered[s.start..s.end] {
                *b = true;
            }
        }
        assert!(covered.into_iter().all(|c| c), "uncovered bytes in {spans:?}");
    }

    #[test]
    fn ocr_2d_prefers_longest_19_digit_luhn_card_over_16_digit_prefix() {
        let word = |text: &str, x0: f32, x1: f32| OcrWord {
            text: text.into(),
            bbox: OcrBox { x0, y0: 20., x1, y1: 38. },
            confidence: Some(0.95),
            chars: Vec::new(),
        };
        // Both 4532015112830366 (16 digits) and 4532015112830366005 (19 digits) pass Luhn.
        let ocr = OcrResult {
            width: 400,
            height: 80,
            lines: vec![OcrLine {
                text: "4532 0151 1283 0366 005".into(),
                bbox: OcrBox { x0: 10., y0: 20., x1: 310., y1: 38. },
                confidence: Some(0.95),
                words: vec![
                    word("4532", 10., 60.),
                    word("0151", 70., 120.),
                    word("1283", 130., 180.),
                    word("0366", 190., 240.),
                    word("005", 250., 290.),
                ],
            }],
        };
        let boxes = scan_ocr_2d(&ocr);
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        assert_eq!(boxes[0].bbox, OcrBox { x0: 10., y0: 20., x1: 290., y1: 38. });
    }

    #[test]
    fn merge_boxes_collapses_transitive_bridge_into_one_box() {
        let a = PiiBox { bbox: OcrBox { x0: 0., y0: 0., x1: 40., y1: 20. }, category: PiiCategory::Email };
        let b = PiiBox { bbox: OcrBox { x0: 100., y0: 0., x1: 140., y1: 20. }, category: PiiCategory::Person };
        // Bridges A and B when processed via slight vertical offset.
        let bridge = PiiBox { bbox: OcrBox { x0: 35., y0: 2., x1: 105., y1: 22. }, category: PiiCategory::Secret };
        let merged = merge_boxes(vec![a, b, bridge]);
        assert_eq!(merged.len(), 1, "{merged:?}");
        assert_eq!(merged[0].bbox, OcrBox { x0: 0., y0: 0., x1: 140., y1: 22. });
        assert_eq!(merged[0].category, PiiCategory::Secret);
    }

    #[test]
    fn detects_adjacent_space_separated_phone_numbers() {
        let es = "612345678 698765432";
        let es_hits = found(es, &scan_deterministic(es));
        assert_eq!(
            es_hits,
            vec![(PiiCategory::Phone, "612345678"), (PiiCategory::Phone, "698765432")]
        );

        let us = "415-555-0198 650-555-0199";
        let us_hits = found(us, &scan_deterministic(us));
        assert_eq!(
            us_hits,
            vec![(PiiCategory::Phone, "415-555-0198"), (PiiCategory::Phone, "650-555-0199")]
        );

        let intl = "+34 612 345 678 698 765 431";
        let intl_hits = found(intl, &scan_deterministic(intl));
        assert_eq!(
            intl_hits,
            vec![(PiiCategory::Phone, "+34 612 345 678"), (PiiCategory::Phone, "698 765 431")]
        );
    }

    #[test]
    fn repeated_m_underscore_token_input_stays_linear_and_detects_trailing_token() {
        let token = format!("{}.{}.{}", "M".repeat(24), "AbCdEf", "x".repeat(30));
        let input = format!("{} {}", "M_".repeat(8000), token);
        let hits = found(&input, &scan_deterministic(&input));
        assert_eq!(hits, vec![(PiiCategory::Secret, token.as_str())]);
    }
}
