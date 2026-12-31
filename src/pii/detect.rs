//! Pure-std deterministic PII/secret scanner facade and shared detection types.
//!
//! Secret prefix patterns in `secrets» are adapted from Betterleaks/Gitleaks (MIT License,
//! Copyright (c) 2019-2026 Zachary Rice).

use super::{fusion, secrets, validators};
use crate::ocr::OcrBox;

#[allow(unused_imports)]
pub use super::fusion::{filter_ner_spans, merge_hybrid};
pub use super::geometry::{
    IndexedUnit, build_indexed_text, merge_boxes, project_spans_to_boxes, scan_ocr_2d,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use super::validators::{iban_valid, iin_valid, luhn_valid, valid_cif, valid_dni, valid_nie};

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
    pub(super) fn priority(self) -> u8 {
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

pub(super) fn is_alnum_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

pub(super) fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(super) fn left_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || !is_alnum_byte(bytes[i - 1])
}

pub(super) fn right_boundary(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || !is_alnum_byte(bytes[i])
}

pub(super) fn left_word_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || !is_word_byte(bytes[i - 1])
}

pub(super) fn right_word_boundary(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || !is_word_byte(bytes[i])
}

pub(super) fn take_while(bytes: &[u8], pred: impl Fn(u8) -> bool) -> usize {
    bytes.iter().take_while(|&&c| pred(c)).count()
}

/// Scans `text» with curated secret prefixes, assignment/URI parsers, and checksum-validated
/// international PII rules. All returned offsets are valid UTF-8 byte indices into `text».
pub fn scan_deterministic(text: &str) -> Vec<PiiSpan> {
    let mut out = Vec::new();
    let mut push = |start: usize, end: usize, category: PiiCategory| {
        if start < end
            && end <= text.len()
            && text.is_char_boundary(start)
            && text.is_char_boundary(end)
        {
            out.push(PiiSpan {
                start,
                end,
                category,
                deterministic: true,
            });
        }
    };

    secrets::scan_private_keys(text, &mut push);
    secrets::scan_secret_prefixes(text, &mut push);
    secrets::scan_bearer_tokens(text, &mut push);
    secrets::scan_uri_credentials(text, &mut push);
    secrets::scan_assignments(text, &mut push);
    validators::scan_emails(text, &mut push);
    validators::scan_credit_cards(text, &mut push);
    validators::scan_cvv_inline(text, &mut push);
    validators::scan_ibans(text, &mut push);
    validators::scan_spanish_ids(text, &mut push);
    validators::scan_us_ssn(text, &mut push);
    validators::scan_ips(text, &mut push);
    validators::scan_phones(text, &mut push);

    fusion::resolve_deterministic_overlaps(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::{OcrChar, OcrLine, OcrResult, OcrWord};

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
    fn detects_prefixed_env_assignments_and_complex_uri_credentials() {
        let text = concat!(
            "POSTGRES_PASSWORD=pg_secret_val_99\n",
            "OPENAI_API_KEY=custom_openai_key_12345\n",
            "APP_SECRET=app_signing_secret_42\n",
            "SLACK_TOKEN=custom_slack_tok_8899\n",
            "notapassword=should_not_match_123\n",
            "PASSWORD_HINT=should_not_match_456\n",
            "REDIS_URL=redis://:S3cr3tPass@host:6379/0\n",
            "PG_URL=postgres://user:p@ss@word@db.internal:5432/prod\n",
            "redis://admin:S3cr3t,Pass@localhost:6379/0\n",
            "postgres://ops:p'a(s)s;w@rd@db.internal:5432/prod\n",
            "https://host:8080?email=alice@example.com\n"
        );
        let hits = found(text, &scan_deterministic(text));
        assert!(hits.contains(&(PiiCategory::Secret, "pg_secret_val_99")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "custom_openai_key_12345")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "app_signing_secret_42")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "custom_slack_tok_8899")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "should_not_match_123"), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "should_not_match_456"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, ":S3cr3tPass")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "user:p@ss@word")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "admin:S3cr3t,Pass")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "ops:p'a(s)s;w@rd")), "{hits:?}");
        assert!(!hits.iter().any(|(c, v)| *c == PiiCategory::Secret && v.contains("host:8080")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Email, "alice@example.com")), "{hits:?}");
    }

    #[test]
    fn detects_credit_card_followed_by_cvv_or_expiry_digits() {
        let with_cvv = "4532 0151 1283 0366 842";
        assert_eq!(
            found(with_cvv, &scan_deterministic(with_cvv)),
            vec![(PiiCategory::Card, "4532 0151 1283 0366")]
        );

        let with_exp = "Card:4532 0151 1283 0366 12/28";
        assert_eq!(
            found(with_exp, &scan_deterministic(with_exp)),
            vec![(PiiCategory::Card, "4532 0151 1283 0366")]
        );
    }

    #[test]
    fn detects_spanish_special_nifs_and_lowercase_ids() {
        let text = "dni 12345678z nie x1234567l cif b12345674 nif K1234567D l1234567l M1234567L bad K1234567Z K12345674";
        let hits = found(text, &scan_deterministic(text));
        assert!(hits.contains(&(PiiCategory::GovId, "12345678z")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "x1234567l")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "b12345674")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "K1234567D")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "l1234567l")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::GovId, "M1234567L")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "K1234567Z"), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "K12345674"), "{hits:?}");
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
    fn wordless_ocr_line_projects_span_onto_line_bbox() {
        let line_box = OcrBox { x0: 15., y0: 25., x1: 280., y1: 45. };
        let ocr = OcrResult {
            width: 400,
            height: 100,
            lines: vec![OcrLine {
                text: "Contact marcos@example.es".into(),
                bbox: line_box,
                confidence: Some(0.92),
                words: Vec::new(),
            }],
        };
        let (text, units) = build_indexed_text(&ocr);
        assert_eq!(
            units,
            vec![IndexedUnit {
                start: 0,
                end: text.len(),
                line: 0,
                word: None,
            }]
        );
        let spans = scan_deterministic(&text);
        let boxes = project_spans_to_boxes(&ocr, &units, &spans);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].category, PiiCategory::Email);
        assert_eq!(boxes[0].bbox, line_box);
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
    fn merge_boxes_never_horizontally_bridges_qr_with_adjacent_email() {
        let qr = PiiBox {
            bbox: OcrBox { x0: 10., y0: 10., x1: 190., y1: 190. },
            category: PiiCategory::Qr,
        };
        let email = PiiBox {
            bbox: OcrBox { x0: 196., y0: 80., x1: 360., y1: 98. },
            category: PiiCategory::Email,
        };
        let merged = merge_boxes(vec![qr, email]);
        assert_eq!(merged.len(), 2, "{merged:?}");
        assert!(merged.contains(&qr), "{merged:?}");
        assert!(merged.contains(&email), "{merged:?}");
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

    #[test]
    fn detects_sentence_final_ips_phones_mapped_ipv6_and_symbol_prefixed_secrets() {
        let text = concat!(
            "Client IP: 192.168.1.42. Mapped ::ffff:192.0.2.128. Bad 1.2.3.4.5\n",
            "Call (415) 555-2671. Keep 415-555-2671.9 out\n",
            "password = \"$uperSecret987!\" token = \"<MySecret987!>\"\n",
            "password = \"$DB_PASSWORD\" token = \"<YOUR_API_KEY>\" api_key = \"${SECRET}\"\n"
        );
        let hits = found(text, &scan_deterministic(text));
        assert!(hits.contains(&(PiiCategory::Ip, "192.168.1.42")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Ip, "::ffff:192.0.2.128")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| v.contains("1.2.3.4")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Phone, "(415) 555-2671")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "415-555-2671"), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "$uperSecret987!")), "{hits:?}");
        assert!(hits.contains(&(PiiCategory::Secret, "<MySecret987!>")), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "$DB_PASSWORD"), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "<YOUR_API_KEY>"), "{hits:?}");
        assert!(!hits.iter().any(|(_, v)| *v == "${SECRET}"), "{hits:?}");
    }

    #[test]
    fn ner_filter_keeps_unicode_handles_and_trailing_dob_cues() {
        let text = "Handles @张三 @иван @éa\n1990-01-02 (date of birth)\n[2026-12-30 14:22:01] INFO ok";
        let s1 = text.find("@张三").unwrap();
        let s2 = text.find("@иван").unwrap();
        let s3 = text.find("@éa").unwrap();
        let dob = text.find("1990-01-02").unwrap();
        let log = text.find("2026-12-30").unwrap();
        let ner = vec![
            PiiSpan { start: s1, end: s1 + "@张三".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: s2, end: s2 + "@иван".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: s3, end: s3 + "@éa".len(), category: PiiCategory::Username, deterministic: false },
            PiiSpan { start: dob, end: dob + 10, category: PiiCategory::Dob, deterministic: false },
            PiiSpan { start: log, end: log + 10, category: PiiCategory::Dob, deterministic: false },
        ];
        let kept = found(text, &filter_ner_spans(text, ner));
        assert_eq!(
            kept,
            vec![
                (PiiCategory::Username, "@张三"),
                (PiiCategory::Username, "@иван"),
                (PiiCategory::Username, "@éa"),
                (PiiCategory::Dob, "1990-01-02"),
            ]
        );
    }

    #[test]
    fn partial_char_boxes_fail_safe_to_full_word_box() {
        let word_box = OcrBox { x0: 10., y0: 20., x1: 250., y1: 38. };
        let text = "KEY=AKIAIOSFODNN7EXAMPLE";
        // Missing final character box so chars.len() < text.len().
        let chars: Vec<OcrChar> = text[..text.len() - 1]
            .chars()
            .enumerate()
            .map(|(i, ch)| OcrChar {
                ch,
                bbox: OcrBox::from_xywh(10. + (i as f32) * 10., 20., 10., 18.),
                confidence: Some(0.99),
            })
            .collect();
        let ocr = OcrResult {
            width: 300,
            height: 60,
            lines: vec![OcrLine {
                text: text.into(),
                bbox: word_box,
                confidence: Some(0.99),
                words: vec![OcrWord {
                    text: text.into(),
                    bbox: word_box,
                    confidence: Some(0.99),
                    chars,
                }],
            }],
        };
        let (flat, units) = build_indexed_text(&ocr);
        let boxes = project_spans_to_boxes(&ocr, &units, &scan_deterministic(&flat));
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].bbox, word_box);
    }
}
