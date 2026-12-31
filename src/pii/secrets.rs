//! Pure-std deterministic secret scanners (PEM keys, prefixed API tokens, bearer tokens,
//! URI credentials, and key-value assignments).
//!
//! Secret prefix patterns are adapted from Betterleaks/Gitleaks (MIT License,
//! Copyright (c) 2019-2026 Zachary Rice).

use super::detect::{
    PiiCategory, left_boundary, left_word_boundary, right_boundary, right_word_boundary, take_while,
};

#[derive(Clone, Copy)]
enum TailClass {
    UpperDigit,
    Alnum,
    AlnumUnder,
    AlnumDash,
    AlnumDashUnder,
}

impl TailClass {
    fn matches(self, c: u8) -> bool {
        match self {
            Self::UpperDigit => c.is_ascii_uppercase() || c.is_ascii_digit(),
            Self::Alnum => c.is_ascii_alphanumeric(),
            Self::AlnumUnder => c.is_ascii_alphanumeric() || c == b'_',
            Self::AlnumDash => c.is_ascii_alphanumeric() || c == b'-',
            Self::AlnumDashUnder => c.is_ascii_alphanumeric() || c == b'_' || c == b'-',
        }
    }
}

#[derive(Clone, Copy)]
struct PrefixRule {
    prefix: &'static [u8],
    class: TailClass,
    min_tail: usize,
    exact_tail: bool,
}

// Longer overlapping prefixes (such as sk-proj- / sk-ant-) must precede shorter ones (sk-).
const PREFIX_RULES: &[PrefixRule] = &[
    PrefixRule { prefix: b"AKIA", class: TailClass::UpperDigit, min_tail: 16, exact_tail: true },
    PrefixRule { prefix: b"ASIA", class: TailClass::UpperDigit, min_tail: 16, exact_tail: true },
    PrefixRule { prefix: b"ABIA", class: TailClass::UpperDigit, min_tail: 16, exact_tail: true },
    PrefixRule { prefix: b"ACCA", class: TailClass::UpperDigit, min_tail: 16, exact_tail: true },
    PrefixRule { prefix: b"ghp_", class: TailClass::Alnum, min_tail: 36, exact_tail: true },
    PrefixRule { prefix: b"gho_", class: TailClass::Alnum, min_tail: 36, exact_tail: true },
    PrefixRule { prefix: b"ghu_", class: TailClass::Alnum, min_tail: 36, exact_tail: true },
    PrefixRule { prefix: b"ghs_", class: TailClass::Alnum, min_tail: 36, exact_tail: true },
    PrefixRule { prefix: b"ghr_", class: TailClass::Alnum, min_tail: 36, exact_tail: true },
    PrefixRule { prefix: b"github_pat_", class: TailClass::AlnumUnder, min_tail: 22, exact_tail: false },
    PrefixRule { prefix: b"sk_live_", class: TailClass::Alnum, min_tail: 16, exact_tail: false },
    PrefixRule { prefix: b"sk_test_", class: TailClass::Alnum, min_tail: 16, exact_tail: false },
    PrefixRule { prefix: b"rk_live_", class: TailClass::Alnum, min_tail: 16, exact_tail: false },
    PrefixRule { prefix: b"rk_test_", class: TailClass::Alnum, min_tail: 16, exact_tail: false },
    PrefixRule { prefix: b"xoxb-", class: TailClass::AlnumDash, min_tail: 10, exact_tail: false },
    PrefixRule { prefix: b"xoxa-", class: TailClass::AlnumDash, min_tail: 10, exact_tail: false },
    PrefixRule { prefix: b"xoxp-", class: TailClass::AlnumDash, min_tail: 10, exact_tail: false },
    PrefixRule { prefix: b"xoxr-", class: TailClass::AlnumDash, min_tail: 10, exact_tail: false },
    PrefixRule { prefix: b"xoxs-", class: TailClass::AlnumDash, min_tail: 10, exact_tail: false },
    PrefixRule { prefix: b"sk-proj-", class: TailClass::AlnumDashUnder, min_tail: 20, exact_tail: false },
    PrefixRule { prefix: b"sk-ant-", class: TailClass::AlnumDashUnder, min_tail: 20, exact_tail: false },
    PrefixRule { prefix: b"sk-", class: TailClass::AlnumDashUnder, min_tail: 20, exact_tail: false },
    PrefixRule { prefix: b"AIza", class: TailClass::AlnumDashUnder, min_tail: 35, exact_tail: true },
    PrefixRule { prefix: b"npm_", class: TailClass::Alnum, min_tail: 30, exact_tail: false },
    PrefixRule { prefix: b"pypi-", class: TailClass::AlnumDashUnder, min_tail: 20, exact_tail: false },
];

pub(super) fn scan_private_keys(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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

fn match_prefix_rule(b: &[u8], i: usize) -> Option<usize> {
    let rest = &b[i..];
    for rule in PREFIX_RULES {
        if !rest.starts_with(rule.prefix) {
            continue;
        }
        let plen = rule.prefix.len();
        if rule.exact_tail {
            let total = plen + rule.min_tail;
            if rest.len() >= total
                && rest[plen..total].iter().all(|&c| rule.class.matches(c))
                && right_boundary(b, i + total)
            {
                return Some(total);
            }
        } else {
            let tail = take_while(&rest[plen..], |c| rule.class.matches(c));
            if tail >= rule.min_tail {
                return Some(plen + tail);
            }
        }
        return None;
    }
    None
}

fn match_jwt(b: &[u8], i: usize) -> Option<usize> {
    let rest = &b[i..];
    if !rest.starts_with(b"eyJ") || (i > 0 && matches!(b[i - 1], b'_' | b'-')) {
        return None;
    }
    let is_jwt = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let p1 = take_while(rest, is_jwt);
    if p1 < 11 || p1 >= rest.len() || rest[p1] != b'.' {
        return None;
    }
    let p2 = take_while(&rest[p1 + 1..], is_jwt);
    let dot2 = p1 + 1 + p2;
    if p2 < 8 || dot2 >= rest.len() || rest[dot2] != b'.' {
        return None;
    }
    let p3 = take_while(&rest[dot2 + 1..], is_jwt);
    (p3 >= 8).then_some(dot2 + 1 + p3)
}

fn match_telegram_token(b: &[u8], i: usize) -> Option<usize> {
    let rest = &b[i..];
    if !rest[0].is_ascii_digit() {
        return None;
    }
    let digits = take_while(&rest[..rest.len().min(11)], |c| c.is_ascii_digit());
    if !(8..=10).contains(&digits) || digits >= rest.len() || rest[digits] != b':' {
        return None;
    }
    let s2 = &rest[digits + 1..];
    let tail = take_while(&s2[..s2.len().min(36)], |c| {
        c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
    });
    let total = digits + 1 + tail;
    (tail == 35 && right_boundary(b, i + total)).then_some(total)
}

fn match_discord_token(b: &[u8], i: usize) -> Option<usize> {
    let rest = &b[i..];
    if !matches!(rest[0], b'M' | b'N') {
        return None;
    }
    let is_tok = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    // Cap fixed-length prefix scans so repeated "M_" inputs stay linear-time.
    let p1 = take_while(&rest[..rest.len().min(27)], is_tok);
    if !(24..=26).contains(&p1) || p1 >= rest.len() || rest[p1] != b'.' {
        return None;
    }
    let s2 = &rest[p1 + 1..];
    let p2 = take_while(&s2[..s2.len().min(7)], is_tok);
    let dot2 = p1 + 1 + p2;
    if p2 != 6 || dot2 >= rest.len() || rest[dot2] != b'.' {
        return None;
    }
    let p3 = take_while(&rest[dot2 + 1..], is_tok);
    (p3 >= 27).then_some(dot2 + 1 + p3)
}

pub(super) fn scan_secret_prefixes(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if !left_boundary(b, i) {
            i += 1;
            continue;
        }
        let matched = match_prefix_rule(b, i)
            .or_else(|| match_jwt(b, i))
            .or_else(|| match_telegram_token(b, i))
            .or_else(|| match_discord_token(b, i));
        if let Some(len) = matched {
            push(i, i + len, PiiCategory::Secret);
            i += len;
        } else {
            i += 1;
        }
    }
}

pub(super) fn scan_bearer_tokens(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i + 7 < n {
        if left_word_boundary(b, i)
            && b[i..i + 6].eq_ignore_ascii_case(b"bearer")
            && b[i + 6].is_ascii_whitespace()
        {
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

pub(super) fn scan_uri_credentials(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
            // Stop only at RFC 3986 authority terminators (whitespace, '/', '?', '#') or
            // non-URI wrappers ('"', '>') so valid userinfo punctuation (',', ';', '\'', '(', ')')
            // inside passwords stays covered.
            if ch.is_ascii_whitespace() || matches!(ch, b'/' | b'?' | b'#' | b'"' | b'>') {
                break;
            }
            if ch == b':' && colon.is_none() {
                colon = Some(idx);
            } else if ch == b'@' {
                // Keep advancing to the last '@' in the authority so passwords containing '@'
                // are redacted in full rather than truncated at the first '@'.
                at = Some(idx);
            }
        }
        // Allow c == 0 for password-only URIs such as redis://:secret@host:6379.
        if let (Some(c), Some(a)) = (colon, at)
            && a > c + 1
        {
            push(cred_start, cred_start + a, PiiCategory::Secret);
            i = cred_start + a + 1;
            continue;
        }
        i = cred_start;
    }
}

pub(super) fn scan_assignments(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
        // Use left_boundary (non-alphanumeric) so prefixed env vars like POSTGRES_PASSWORD,
        // OPENAI_API_KEY, APP_SECRET, and SLACK_TOKEN match while words like "notapassword" do not.
        if !left_boundary(b, i) {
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
        "none"
            | "null"
            | "true"
            | "false"
            | "string"
            | "option"
            | "str"
            | "bool"
            | "usize"
            | "changeme"
            | "example"
            | "placeholder"
            | "redacted"
    ) {
        return false;
    }
    let is_env_ref = val.starts_with("${")
        || val.starts_with("env(")
        || (val.starts_with('$')
            && val.len() >= 2
            && val[1..]
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'));
    let is_bracket_placeholder = val.starts_with("{{")
        || ((val.starts_with('<') && val.ends_with('>') || val.starts_with('{') && val.ends_with('}'))
            && val.len() >= 3
            && val[1..val.len() - 1]
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b' ')));
    if is_env_ref || is_bracket_placeholder {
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
