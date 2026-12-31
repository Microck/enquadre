//! Checksum-validated and structured international PII scanners (email, payment cards,
//! CVV, IBAN, Spanish DNI/NIE/CIF/NIF, US SSN, IPv4/IPv6, and phone numbers).

use super::detect::{
    PiiCategory, is_alnum_byte, left_boundary, left_word_boundary, right_boundary,
    right_word_boundary, take_while,
};
use std::net::{Ipv4Addr, Ipv6Addr};

const DNI_LETTERS: &[u8; 23] = b"TRWAGMYFPDXBNJZSQVHLCKE";

pub(super) fn scan_emails(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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

pub(super) fn scan_credit_cards(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
        let mut best_valid_end: Option<usize> = None;
        while j < n {
            if b[j].is_ascii_digit() {
                digits.push(b[j] as char);
                let digit_end = j + 1;
                sep_run = 0;
                if digits.len() > 19 {
                    break;
                }
                // Record the longest valid Luhn/IIN boundary so trailing CVV or expiry digits
                // (for example "4532 0151 1283 0366 842" or "... 12/28") do not invalidate the card.
                if (13..=19).contains(&digits.len())
                    && right_boundary(b, digit_end)
                    && iin_valid(&digits)
                    && luhn_valid(&digits)
                {
                    best_valid_end = Some(digit_end);
                }
            } else if matches!(b[j], b' ' | b'-') && sep_run < 3 {
                sep_run += 1;
            } else {
                break;
            }
            j += 1;
        }
        if let Some(end) = best_valid_end {
            push(i, end, PiiCategory::Card);
            i = end;
            continue;
        }
        i += take_while(&b[i..], |c| c.is_ascii_digit()).max(1);
    }
}

pub(super) fn scan_cvv_inline(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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

pub(super) fn scan_ibans(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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

/// Validates Spanish CIF entity prefixes and special natural-person NIF prefixes (K, L, M).
/// For K/L/M, accepts both the CIF letter control (JABCDEFGHI) and the AEAT mod-23 letter
/// (TRWAGMYFPDXBNJZSQVHLCKE) over the 7 digits.
pub fn valid_cif(prefix: u8, digits: &str, ctrl: u8) -> bool {
    let prefix = prefix.to_ascii_uppercase();
    if !b"ABCDEFGHJKLMNPQRSUVW".contains(&prefix)
        || digits.len() != 7
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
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
    if b"KLM".contains(&prefix) {
        ctrl == letter_ctrl
            || digits
                .parse::<usize>()
                .is_ok_and(|n| DNI_LETTERS[n % 23] == ctrl)
    } else if b"PQRSNW".contains(&prefix) {
        ctrl == letter_ctrl
    } else if b"ABEH".contains(&prefix) {
        ctrl == digit_ctrl
    } else {
        ctrl == digit_ctrl || ctrl == letter_ctrl
    }
}

/// Parses a prefixed Spanish ID (NIE/CIF/NIF K-L-M): prefix byte + optional separator + 7 digits
/// + optional separator + check byte, returning `(digits_start, check_pos, end)».
fn parse_prefixed_spanish_id(b: &[u8], i: usize, allow_space: bool) -> Option<(usize, usize, usize)> {
    let n = b.len();
    if i + 9 > n {
        return None;
    }
    let is_sep = |c: u8| c == b'-' || (allow_space && c == b' ');
    let dstart = if is_sep(b[i + 1]) { i + 2 } else { i + 1 };
    if dstart + 8 > n || !b[dstart..dstart + 7].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let cpos = if dstart + 9 <= n && is_sep(b[dstart + 7]) {
        dstart + 8
    } else {
        dstart + 7
    };
    let end = cpos + 1;
    (end <= n && right_boundary(b, end)).then_some((dstart, cpos, end))
}

pub(super) fn scan_spanish_ids(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
                && b[lpos].is_ascii_alphabetic()
                && right_boundary(b, end)
                && valid_dni(&text[i..i + 8], b[lpos])
            {
                push(i, end, PiiCategory::GovId);
                i = end;
                continue;
            }
        }
        let prefix = b[i].to_ascii_uppercase();
        if matches!(prefix, b'X' | b'Y' | b'Z')
            && let Some((dstart, cpos, end)) = parse_prefixed_spanish_id(b, i, true)
            && b[cpos].is_ascii_alphabetic()
            && valid_nie(prefix, &text[dstart..dstart + 7], b[cpos])
        {
            push(i, end, PiiCategory::GovId);
            i = end;
            continue;
        }
        if b"ABCDEFGHJKLMNPQRSUVW".contains(&prefix)
            && let Some((dstart, cpos, end)) = parse_prefixed_spanish_id(b, i, false)
            && (b[cpos].is_ascii_digit() || b[cpos].is_ascii_alphabetic())
            && valid_cif(prefix, &text[dstart..dstart + 7], b[cpos])
        {
            push(i, end, PiiCategory::GovId);
            i = end;
            continue;
        }
        i += 1;
    }
}

pub(super) fn scan_us_ssn(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
            if area != b"000"
                && area != b"666"
                && area[0] != b'9'
                && group != b"00"
                && serial != b"0000"
            {
                push(i, i + 11, PiiCategory::GovId);
                i += 11;
                continue;
            }
        }
        i += 1;
    }
}

pub(super) fn scan_ips(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        if b[i].is_ascii_digit() && (i == 0 || (!is_alnum_byte(b[i - 1]) && b[i - 1] != b'.')) {
            let mut len = take_while(&b[i..], |c| c.is_ascii_digit() || c == b'.');
            while len > 0 && b[i + len - 1] == b'.' {
                len -= 1;
            }
            let cand = &text[i..i + len];
            if cand.bytes().filter(|c| *c == b'.').count() == 3
                && (i + len == n
                    || (!is_alnum_byte(b[i + len])
                        && (b[i + len] != b'.'
                            || i + len + 1 == n
                            || (!is_alnum_byte(b[i + len + 1]) && b[i + len + 1] != b'.'))))
                && cand
                    .split('.')
                    .all(|part| !part.is_empty() && !(part.len() > 1 && part.starts_with('0')))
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
            let len = take_while(&b[i..], |c| c.is_ascii_hexdigit() || matches!(c, b':' | b'.'));
            if len >= 4 {
                let slice = &text[i..i + len];
                let trimmed_start = slice.len() - slice.trim_start_matches(':').len();
                let s = i + if slice.starts_with("::") { 0 } else { trimmed_start };
                let mut e = i + len;
                while e > s && b[e - 1] == b'.' {
                    e -= 1;
                }
                while e > s && b[e - 1] == b':' && !(e >= s + 2 && b[e - 2] == b':') {
                    e -= 1;
                }
                if e > s {
                    let cand = &text[s..e];
                    if cand.bytes().filter(|c| *c == b':').count() >= 2
                        && cand.bytes().any(|c| c.is_ascii_hexdigit())
                        && (e == n
                            || (!is_alnum_byte(b[e])
                                && (b[e] != b'.'
                                    || e + 1 == n
                                    || (!is_alnum_byte(b[e + 1]) && b[e + 1] != b'.'))))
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

fn is_non_phone_numeric(raw: &str, digits_len: usize) -> bool {
    let is_ssn_shape = raw.len() == 11
        && raw.as_bytes()[3] == b'-'
        && raw.as_bytes()[6] == b'-'
        && digits_len == 9;
    is_ssn_shape || raw.parse::<Ipv4Addr>().is_ok()
}

pub(super) fn scan_phones(text: &str, push: &mut impl FnMut(usize, usize, PiiCategory)) {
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
            && (last_digit_end == n
                || !(is_alnum_byte(b[last_digit_end]) || b[last_digit_end] == b'.'))
            && is_non_phone_numeric(&text[i..last_digit_end], digits.len())
        {
            i = last_digit_end;
            continue;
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
    if end <= start
        || (end < n
            && (is_alnum_byte(b[end])
                || (b[end] == b'.' && end + 1 < n && b[end + 1].is_ascii_digit())))
    {
        return false;
    }
    if is_non_phone_numeric(&text[start..end], digits.len()) {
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
