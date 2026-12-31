//! CPU rendering for native windows. Scene order and color math follow Blade's shaders.

mod raster;
mod surface;

use crate::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, GpuSpecs,
    PlatformAtlas, PrimitiveBatch, Scene, Size, TileId,
};
use collections::FxHashMap;
use parking_lot::Mutex;
use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
};
pub(crate) use surface::Surface;

#[derive(Default)]
pub(crate) struct SoftwareAtlas(Mutex<AtlasStorage>);

#[derive(Default)]
struct AtlasStorage {
    tiles: FxHashMap<AtlasKey, AtlasTile>,
    textures: Vec<Option<Texture>>,
    free: Vec<usize>,
}

struct Texture {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
    kind: AtlasTextureKind,
    opaque: bool,
}

impl PlatformAtlas for SoftwareAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: &AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> anyhow::Result<Option<AtlasTile>> {
        let mut storage = self.0.lock();
        if let Some(tile) = storage.tiles.get(key) {
            return Ok(Some(tile.clone()));
        }
        let Some((size, bytes)) = build()? else {
            return Ok(None);
        };
        let width = usize::try_from(size.width.0)?;
        let height = usize::try_from(size.height.0)?;
        let kind = key.texture_kind();
        let stride = if kind == AtlasTextureKind::Monochrome {
            1
        } else {
            4
        };
        anyhow::ensure!(
            width > 0 && height > 0 && bytes.len() == width * height * stride,
            "Invalid software atlas image dimensions"
        );
        let index = storage.free.pop().unwrap_or(storage.textures.len());
        let texture = Some(Texture {
            width,
            height,
            opaque: stride == 4 && bytes.iter().skip(3).step_by(4).all(|&alpha| alpha == 255),
            bytes: bytes.into_owned(),
            kind,
        });
        if index == storage.textures.len() {
            storage.textures.push(texture)
        } else {
            storage.textures[index] = texture
        }
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: index as u32,
                kind,
            },
            tile_id: TileId(index as u32),
            padding: 0,
            bounds: Bounds {
                origin: Default::default(),
                size,
            },
        };
        storage.tiles.insert(key.clone(), tile.clone());
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        let mut storage = self.0.lock();
        if let Some(tile) = storage.tiles.remove(key) {
            let index = tile.texture_id.index as usize;
            storage.textures[index] = None;
            storage.free.push(index);
        }
    }
}

impl Texture {
    /// Atlas bytes are BGRA (or one coverage byte). Bilinear samples use pixel centers.
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let x = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let x0 = x as usize;
        let y0 = y as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let read = |x, y| {
            let index = y * self.width + x;
            if self.kind == AtlasTextureKind::Monochrome {
                [1.0, 1.0, 1.0, self.bytes[index] as f32 / 255.0]
            } else {
                let p = &self.bytes[index * 4..index * 4 + 4];
                [
                    p[2] as f32 / 255.0,
                    p[1] as f32 / 255.0,
                    p[0] as f32 / 255.0,
                    p[3] as f32 / 255.0,
                ]
            }
        };
        raster::mix(
            raster::mix(read(x0, y0), read(x1, y0), x.fract()),
            raster::mix(read(x0, y1), read(x1, y1), x.fract()),
            y.fract(),
        )
    }
}

/// Splits a frame into bands of rows and picks how many threads paint them. Bands
/// are smaller than one per thread so a band full of blurred shadows doesn't
/// leave the other threads waiting. Small windows stay on the calling thread.
fn bands(height: usize) -> (usize, usize) {
    const MIN_ROWS: usize = 32;
    const BANDS_PER_THREAD: usize = 4;
    // Threads are spawned for every frame, so keep their number modest.
    const MAX_THREADS: usize = 8;
    static THREADS: OnceLock<usize> = OnceLock::new();
    let threads = *THREADS.get_or_init(|| {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS))
    });
    if threads == 1 {
        return (height, 1);
    }
    let rows = height.div_ceil(threads * BANDS_PER_THREAD).max(MIN_ROWS);
    (rows, threads.min(height.div_ceil(rows)))
}

pub(crate) struct SoftwareRenderer {
    surface: Surface,
    size: Size<DevicePixels>,
    #[cfg(not(target_os = "windows"))]
    pixels: Vec<u32>,
    #[cfg(target_os = "windows")]
    pixels: Option<surface::WindowBitmap>,
    transparent: bool,
    /// Size and transparency of the frame the compositor holds, if any.
    #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
    presented: Option<(Size<DevicePixels>, bool)>,
    atlas: Arc<SoftwareAtlas>,
    glyphs: raster::GlyphCorrection,
}

impl SoftwareRenderer {
    pub(crate) fn new(surface: Surface, size: Size<DevicePixels>, transparent: bool) -> Self {
        Self {
            surface,
            size,
            transparent,
            pixels: Default::default(),
            #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
            presented: None,
            atlas: Arc::default(),
            glyphs: raster::GlyphCorrection::from_env(),
        }
    }

    #[cfg(all(not(target_os = "windows"), feature = "x11"))]
    pub(crate) fn x11_mapped(&mut self) -> anyhow::Result<()> {
        use surface::FirstFrame;
        use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};

        if let Surface::X11 { connection, window, gc, first_frame, .. } = &mut self.surface
            && let FirstFrame::Ready(pixmap) = std::mem::replace(first_frame, FirstFrame::Mapped)
        {
            // CopyArea clips to both drawables if the window manager changed the size.
            connection.copy_area(pixmap, *window, *gc, 0, 0, 0, 0,
                self.size.width.0 as u16, self.size.height.0 as u16)?;
            connection.free_pixmap(pixmap)?;
            connection.flush()?;
        }
        Ok(())
    }

    pub(crate) fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        #[cfg(target_os = "windows")]
        if self.size != size {
            self.pixels = None;
        }
        self.size = size;
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn has_frame(&self) -> bool {
        self.pixels.is_some()
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn present_cached(&mut self) -> bool {
        self.pixels.as_ref().is_some_and(|bitmap| self.surface.present(bitmap).is_ok())
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn release_idle_frame(&mut self) {
        // DWM owns the displayed frame once the presentation loop goes idle. A
        // hidden window still needs its prepared frame for its first paint.
        if self.surface.is_visible() {
            self.pixels = None;
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub(crate) fn update_transparency(&mut self, transparent: bool) {
        self.transparent = transparent;
    }

    /// Whether the compositor already shows a frame of the current size. Re-presenting
    /// an unchanged scene would rasterize the whole window again for the same pixels.
    #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
    pub(crate) fn has_presented_frame(&self) -> bool {
        self.presented == Some((self.size, self.transparent))
    }

    #[cfg(not(target_os = "windows"))]
    pub(crate) fn viewport_size(&self) -> Size<DevicePixels> {
        self.size
    }

    pub(crate) fn sprite_atlas(&self) -> &Arc<SoftwareAtlas> {
        &self.atlas
    }

    pub(crate) fn gpu_specs(&self) -> GpuSpecs {
        GpuSpecs {
            is_software_emulated: true,
            device_name: "CPU".into(),
            driver_name: "GPUI software renderer".into(),
            driver_info: String::new(),
        }
    }

    pub(crate) fn draw(&mut self, scene: &Scene) {
        let width = self.size.width.0.max(0) as usize;
        let height = self.size.height.0.max(0) as usize;
        if width == 0 || height == 0 {
            return;
        }
        #[cfg(target_os = "windows")]
        let bitmap = {
            if self.pixels.is_none() {
                match surface::WindowBitmap::new(width as i32, height as i32) {
                    Ok(bitmap) => self.pixels = Some(bitmap),
                    Err(error) => {
                        log::error!("Unable to allocate software frame: {error:#}");
                        return;
                    }
                }
            }
            self.pixels.as_mut().expect("software frame allocated")
        };
        #[cfg(target_os = "windows")]
        let pixels = bitmap.pixels_mut();
        #[cfg(not(target_os = "windows"))]
        let pixels = {
            self.pixels.resize(width * height, 0);
            self.pixels.as_mut_slice()
        };
        let storage = self.atlas.0.lock();
        let textures = &storage.textures;
        let glyphs = &self.glyphs;
        // Every band replays the whole scene clipped to its own rows, so the result
        // is the same as painting the window in one pass.
        let paint = |frame: &mut raster::Frame| {
            for batch in scene.batches() {
                match batch {
                    PrimitiveBatch::Quads(quads) => {
                        for quad in quads {
                            frame.quad(quad)
                        }
                    }
                    PrimitiveBatch::Shadows(shadows) => {
                        for shadow in shadows {
                            frame.shadow(shadow)
                        }
                    }
                    PrimitiveBatch::Paths(paths) => {
                        for path in paths {
                            frame.path(path)
                        }
                    }
                    PrimitiveBatch::Underlines(lines) => {
                        for line in lines {
                            frame.underline(line)
                        }
                    }
                    PrimitiveBatch::MonochromeSprites {
                        texture_id,
                        sprites,
                    } => {
                        let texture = textures[texture_id.index as usize].as_ref().unwrap();
                        for sprite in sprites {
                            frame.mono_sprite(sprite, texture, glyphs)
                        }
                    }
                    PrimitiveBatch::PolychromeSprites {
                        texture_id,
                        sprites,
                    } => {
                        let texture = textures[texture_id.index as usize].as_ref().unwrap();
                        for sprite in sprites {
                            frame.poly_sprite(sprite, texture)
                        }
                    }
                    // Video surfaces contain native CVPixelBuffers and are implemented only on macOS.
                    PrimitiveBatch::Surfaces(_) => {}
                }
            }
        };
        let (rows, threads) = bands(height);
        let clear = if self.transparent { 0 } else { 0xff000000 };
        let bands = Mutex::new(pixels.chunks_mut(rows * width).enumerate());
        let worker = || {
            loop {
                // Take the next band and release the lock before painting it.
                let next = bands.lock().next();
                let Some((index, band)) = next else {
                    break;
                };
                band.fill(clear);
                let top = index * rows;
                paint(&mut raster::Frame {
                    width,
                    top,
                    bottom: (top + rows).min(height),
                    pixels: band,
                });
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..threads {
                scope.spawn(worker);
            }
            worker();
        });
        drop(storage);
        #[cfg(target_os = "windows")]
        let presented = self.surface.present(bitmap);
        #[cfg(not(target_os = "windows"))]
        let presented = self.surface.present(&self.pixels, width, height);
        #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
        {
            self.presented = presented.is_ok().then_some((self.size, self.transparent));
        }
        if let Err(error) = presented {
            log::error!("Unable to present software frame: {error:#}");
        }
    }
}
