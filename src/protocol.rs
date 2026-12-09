//! Messages between the tray process and the GPUI processes it starts, over their stdin and
//! a dedicated report pipe. All integers are little-endian; images are raw RGBA.
//!
//! - `Handoff`: an image and its editor metadata.
//! - `EditorInput`: prepare a capture image, then explicitly reveal its editor.
//! - `Report` (child to tray, macOS and Linux): results the long-lived tray must act on.
//!   Copies go through the tray because on Linux the clipboard belongs to a running process:
//!   an editor that copied and then closed would take the copied image with it.

use image::RgbaImage;
use std::io::{self, Read, Write};

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn get_u32(input: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn get_i32(input: &mut impl Read) -> io::Result<i32> {
    get_u32(input).map(|v| v as i32)
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    put_u32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn get_string(input: &mut impl Read) -> io::Result<String> {
    let mut text = vec![0; get_u32(input)? as usize];
    input.read_exact(&mut text)?;
    String::from_utf8(text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn put_image(out: &mut impl Write, image: &RgbaImage) -> io::Result<()> {
    let mut header = Vec::with_capacity(8);
    put_u32(&mut header, image.width());
    put_u32(&mut header, image.height());
    out.write_all(&header)?;
    out.write_all(image.as_raw())
}

fn get_image(input: &mut impl Read) -> io::Result<RgbaImage> {
    let (width, height) = (get_u32(input)?, get_u32(input)?);
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    input.read_exact(&mut pixels)?;
    RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "image size mismatch"))
}

/// A rectangle in physical pixels: left, top, right, bottom.
pub type Rect = [i32; 4];

/// An image for an editor process, the name its header shows ("Capture", a file name), the
/// screen point whose monitor it opens on and (on Windows) the window to refocus when it closes.
pub struct Handoff {
    pub image: RgbaImage,
    pub name: String,
    pub anchor: (i32, i32),
    pub previous: isize,
}

/// Capture editors receive the selected image before an explicit request to reveal it.
pub(crate) enum EditorInput {
    Prepare(Handoff),
    /// Reveal after the triggering X11 input event; zero means no X11 timestamp.
    Show(u32),
}

impl EditorInput {
    pub(crate) fn read(input: &mut impl Read) -> Option<Self> {
        let mut tag = [0];
        input.read_exact(&mut tag).ok()?;
        match tag[0] {
            b'P' => Handoff::read(input).map(Self::Prepare),
            b'S' => get_u32(input).ok().map(Self::Show),
            _ => None,
        }
    }

    pub(crate) fn write(&self, output: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Prepare(handoff) => {
                output.write_all(b"P")?;
                handoff.write(output)
            }
            Self::Show(input_time) => {
                let mut bytes = [0; 5];
                bytes[0] = b'S';
                bytes[1..].copy_from_slice(&input_time.to_le_bytes());
                output.write_all(&bytes)
            },
        }
    }
}

/// What the editor calls an image that has no file name.
pub const CAPTURE: &str = "Capture";
pub const CLIPBOARD: &str = "Clipboard image";

/// The name the editor shows for an image opened from `path`.
pub fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| CAPTURE.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The first "stem.png", "stem (2).png", ... in `folder` that is free.
pub fn free_path(folder: &std::path::Path, stem: &str) -> std::path::PathBuf {
    free_path_with_ext(folder, stem, "png")
}

/// The first "stem.<ext>", "stem (2).<ext>", ... in `folder` that is free. A dangling symlink
/// counts as taken. Callers still create the file with `create_new`, because another save can
/// take the name between this check and the write; on that error they ask again.
pub fn free_path_with_ext(folder: &std::path::Path, stem: &str, ext: &str) -> std::path::PathBuf {
    (1..)
        .map(|n| folder.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") }))
        .find(|path| std::fs::symlink_metadata(path).is_err())
        .expect("an unbounded range always finds a free name")
}

impl Handoff {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut header = Vec::with_capacity(16);
        put_i32(&mut header, self.anchor.0);
        put_i32(&mut header, self.anchor.1);
        header.extend_from_slice(&(self.previous as i64).to_le_bytes());
        put_string(&mut header, &self.name);
        out.write_all(&header)?;
        put_image(out, &self.image)
    }

    /// Reads one handoff; `None` when the pipe closed without one (the capture ended with
    /// Copy, Save or Escape and the prestarted editor isn't needed).
    pub fn read(input: &mut impl Read) -> Option<Handoff> {
        let anchor = (get_i32(input).ok()?, get_i32(input).ok()?);
        let mut previous = [0; 8];
        input.read_exact(&mut previous).ok()?;
        Some(Handoff {
            anchor,
            previous: i64::from_le_bytes(previous) as isize,
            name: get_string(input).ok()?,
            image: get_image(input).ok()?,
        })
    }
}

/// How the capture screen ended. Selections carry the cropped image and region; Color carries
/// the sampled `#RRGGBB` hex string.
pub enum Outcome {
    Copy(RgbaImage, Rect),
    Save(RgbaImage, Rect),
    Edit(RgbaImage, Rect),
    /// The selection was made under quick copy or save: run these on it.
    Quick(RgbaImage, Rect, crate::settings::QuickActions),
    /// C while hovering: copy this `#RRGGBB` hex color.
    Color(String),
    Cancel,
}

impl Outcome {
    /// The selected region (image pixels), unless cancelled or a color pick.
    pub fn region(&self) -> Option<Rect> {
        match self {
            Outcome::Copy(_, r) | Outcome::Save(_, r) | Outcome::Edit(_, r) | Outcome::Quick(_, r, _) => Some(*r),
            Outcome::Color(_) | Outcome::Cancel => None,
        }
    }
}

/// What a child process tells the tray.
pub enum Report {
    /// Put this image on the clipboard.
    Copy(RgbaImage),
    /// A quick copy (no action bar): the tray says "Copied" only once the clipboard took it.
    QuickCopy(RgbaImage),
    /// The capture screen has closed; another capture may start even if the editor stays open.
    SelectionFinished,
    /// A capture region was confirmed (plays the shutter cue on the tray's sound worker so
    /// the following copy or save completion stays ordered after it).
    Shutter,
    /// The selection that was used, for R on the next capture.
    Region(Rect),
    /// Put this text on the clipboard (from text recognition; never used for after-capture links).
    Text(String),
    /// An image was saved here (plays Done on the tray and runs the after-capture command).
    Saved(String),
}

impl Report {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Report::Copy(image) | Report::QuickCopy(image) => {
                out.write_all(if matches!(self, Report::Copy(_)) { b"C" } else { b"Q" })?;
                put_image(out, image)?;
            }
            Report::SelectionFinished => out.write_all(b"F")?,
            Report::Shutter => out.write_all(b"S")?,
            Report::Region(rect) => {
                let mut bytes = vec![b'R'];
                rect.iter().for_each(|&v| put_i32(&mut bytes, v));
                out.write_all(&bytes)?;
            }
            Report::Text(text) | Report::Saved(text) => {
                let mut bytes = vec![if matches!(self, Report::Text(_)) { b'T' } else { b'P' }];
                put_string(&mut bytes, text);
                out.write_all(&bytes)?;
            }
        }
        out.flush()
    }

    /// The next report, or `None` at the end of the stream.
    pub fn read(input: &mut impl Read) -> Option<Report> {
        let mut tag = [0u8; 1];
        input.read_exact(&mut tag).ok()?;
        match tag[0] {
            b'C' => get_image(input).ok().map(Report::Copy),
            b'Q' => get_image(input).ok().map(Report::QuickCopy),
            b'F' => Some(Report::SelectionFinished),
            b'S' => Some(Report::Shutter),
            b'R' => {
                let mut rect = [0; 4];
                for v in &mut rect {
                    *v = get_i32(input).ok()?;
                }
                Some(Report::Region(rect))
            }
            b'T' => get_string(input).ok().map(Report::Text),
            b'P' => get_string(input).ok().map(Report::Saved),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let image = RgbaImage::from_fn(3, 2, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
        let mut bytes = Vec::new();
        Handoff { image: image.clone(), name: "shot.png".into(), anchor: (5, -6), previous: 42 }.write(&mut bytes).unwrap();
        Report::Region([1, 2, 3, 4]).write(&mut bytes).unwrap();
        Report::Copy(image.clone()).write(&mut bytes).unwrap();
        Report::Saved("/tmp/a b.png".into()).write(&mut bytes).unwrap();
        Report::QuickCopy(image.clone()).write(&mut bytes).unwrap();
        Report::SelectionFinished.write(&mut bytes).unwrap();
        Report::Shutter.write(&mut bytes).unwrap();
        let mut input = bytes.as_slice();
        let handoff = Handoff::read(&mut input).unwrap();
        assert_eq!((handoff.anchor, handoff.previous, handoff.name.as_str(), handoff.image), ((5, -6), 42, "shot.png", image.clone()));
        assert!(matches!(Report::read(&mut input), Some(Report::Region([1, 2, 3, 4]))));
        assert!(matches!(Report::read(&mut input), Some(Report::Copy(c)) if c == image));
        assert!(matches!(Report::read(&mut input), Some(Report::Saved(p)) if p == "/tmp/a b.png"));
        assert!(matches!(Report::read(&mut input), Some(Report::QuickCopy(c)) if c == image));
        assert!(matches!(Report::read(&mut input), Some(Report::SelectionFinished)));
        assert!(matches!(Report::read(&mut input), Some(Report::Shutter)));
        assert!(Report::read(&mut input).is_none());
    }

    #[test]
    fn editor_reveal_preserves_input_time_and_message_boundaries() {
        let mut bytes = Vec::new();
        EditorInput::Show(u32::MAX).write(&mut bytes).unwrap();
        EditorInput::Show(0).write(&mut bytes).unwrap();
        let mut input = bytes.as_slice();
        assert!(matches!(EditorInput::read(&mut input), Some(EditorInput::Show(u32::MAX))));
        assert!(matches!(EditorInput::read(&mut input), Some(EditorInput::Show(0))));
        assert!(EditorInput::read(&mut input).is_none());
        assert!(EditorInput::read(&mut &bytes[..4]).is_none());
    }

    #[test]
    fn free_path_skips_taken_names() {
        let folder = std::env::temp_dir().join(format!("enquadre-free-path-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_path(&folder, "shot"), folder.join("shot.png"));
        std::fs::write(folder.join("shot.png"), b"").unwrap();
        std::fs::write(folder.join("shot (2).png"), b"").unwrap();
        assert_eq!(free_path(&folder, "shot"), folder.join("shot (3).png"));
        assert_eq!(free_path_with_ext(&folder, "shot", "jpg"), folder.join("shot.jpg"));
        std::fs::write(folder.join("shot.jpg"), b"").unwrap();
        assert_eq!(free_path_with_ext(&folder, "shot", "jpg"), folder.join("shot (2).jpg"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
