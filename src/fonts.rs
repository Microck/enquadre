use std::{borrow::Cow, sync::OnceLock};

// The editor's font system and the annotation rasterizer borrow the same bytes.
static SEMIBOLD: OnceLock<Vec<u8>> = OnceLock::new();

pub(crate) fn inflate(bytes: &[u8]) -> Vec<u8> {
    let (length, deflate) = bytes.split_at(4);
    let mut asset = vec![0; u32::from_le_bytes(length.try_into().unwrap()) as usize];
    #[cfg(windows)]
    let written = unsafe {
        use windows_sys::Win32::Storage::Compression::*;
        let mut handle = std::ptr::null_mut();
        let mut written = 0;
        assert_ne!(CreateDecompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle), 0);
        let ok = Decompress(handle, deflate.as_ptr().cast(), deflate.len(), asset.as_mut_ptr().cast(), asset.len(), &mut written);
        CloseDecompressor(handle);
        assert_ne!(ok, 0);
        written
    };
    #[cfg(not(windows))]
    let written = miniz_oxide::inflate::decompress_slice_iter_to_slice(
        &mut asset,
        std::iter::once(deflate),
        false,
        false,
    )
    .expect("valid bundled asset data");
    debug_assert_eq!(written, asset.len());
    asset
}

fn medium() -> Vec<u8> {
    inflate(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/Inter-Medium.deflate"
    )))
}

fn weight(medium: &[u8], delta: &[u8], length: usize) -> Vec<u8> {
    let patch = inflate(delta);
    let mut font = Vec::with_capacity(length);
    bsdiff::patch(medium, &mut &patch[..], &mut font).expect("valid bundled font");
    font
}

fn semibold_from(medium: &[u8]) -> Vec<u8> {
    weight(
        medium,
        include_bytes!(concat!(env!("OUT_DIR"), "/Inter-SemiBold.delta")),
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf").len(),
    )
}

/// The text tool uses the same face when it draws annotations into exported images.
pub(crate) fn semibold() -> &'static [u8] {
    SEMIBOLD.get_or_init(|| semibold_from(&medium()))
}

/// Only an editor process needs the four full font files. Shape the fixed capture text at build time.
pub(crate) fn editor_faces() -> Vec<Cow<'static, [u8]>> {
    let medium = medium();
    let regular = weight(
        &medium,
        include_bytes!(concat!(env!("OUT_DIR"), "/Inter-Regular.delta")),
        include_bytes!("../assets/fonts/Inter-Regular.ttf").len(),
    );
    let semibold = SEMIBOLD.get_or_init(|| semibold_from(&medium));
    let mono = inflate(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/ioskeley-mono-medium.deflate"
    )));
    vec![
        Cow::Owned(regular),
        Cow::Owned(medium),
        Cow::Borrowed(semibold),
        Cow::Owned(mono),
    ]
}

#[cfg(test)]
#[test]
fn editor_faces_match_the_source_fonts() {
    let expected: [&[u8]; 4] = [
        include_bytes!("../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../assets/fonts/ioskeley-mono-medium.ttf"),
    ];
    assert!(
        editor_faces()
            .iter()
            .zip(expected)
            .all(|(font, source)| font.as_ref() == source)
    );
}
