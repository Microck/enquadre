use ab_glyph::{Font, FontRef, ScaleFont};
use std::{fmt::Write, path::Path, sync::Arc};

fn outline(text: &str, name: &str, size: usize, fonts: &usvg::Options<'_>) -> String {
    let input = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="128"><text x="0" y="0" font-size="{size}" font-family="{name}" font-weight="500">{text}</text></svg>"#
    );
    let xml = usvg::Tree::from_str(&input, fonts)
        .unwrap()
        .to_string(&Default::default());
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert!(!doc.descendants().any(|n| n.has_attribute("transform")));
    let paths = doc.descendants().filter(|n| n.has_tag_name("path"));
    paths
        .map(|n| n.attribute("d").unwrap())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn generate(out: &Path) -> Vec<u8> {
    let dir = Path::new("assets/fonts");
    let mut db = usvg::fontdb::Database::new();
    for name in ["Inter-Medium.ttf", "ioskeley-mono-medium.ttf"] {
        let path = dir.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        db.load_font_data(std::fs::read(path).unwrap());
    }
    let fonts = usvg::Options {
        fontdb: Arc::new(db),
        ..Default::default()
    };
    let bytes = std::fs::read(dir.join("Inter-Medium.ttf")).unwrap();
    let face = FontRef::try_from_slice(&bytes).unwrap();
    let font = face.as_scaled(14. * face.height_unscaled() / face.units_per_em().unwrap());
    let mut rust = String::new();
    let mut paths = Vec::new();
    let mut store = |path: String| {
        let start = paths.len();
        paths.extend_from_slice(path.as_bytes());
        start..paths.len()
    };
    for (name, label) in [("COPY", "Copy"), ("SAVE", "Save"), ("EDIT", "Edit"), ("ACTIVATE_CAPTURE", "Click or drag to activate")] {
        if name == "ACTIVATE_CAPTURE" && std::env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
            continue;
        }
        let mut previous = None;
        let width: f32 = label
            .chars()
            .map(|ch| {
                let id = font.glyph_id(ch);
                let kern = previous.map_or(0., |p| font.kern(p, id));
                previous = Some(id);
                kern + font.h_advance(id)
            })
            .sum();
        let path = store(outline(label, "Inter", 14, &fonts));
        writeln!(rust, "const {name}: (std::ops::Range<usize>, f32) = ({path:?}, {width:?});").unwrap();
    }
    for (name, size, chars) in [
        ("BADGE_GLYPHS", 12, "0123456789-,×#ABCDEF"),
        ("COUNTDOWN_GLYPHS", 18, "0123456789-,×"),
    ] {
        let glyphs: Vec<_> = chars
            .chars()
            .map(|c| store(outline(&c.to_string(), "Ioskeley Mono", size, &fonts)))
            .collect();
        let count = glyphs.len();
        writeln!(rust, "const {name}: [std::ops::Range<usize>; {count}] = {glyphs:?};").unwrap();
    }
    std::fs::write(out.join("capture-type.rs"), rust).unwrap();
    paths
}
