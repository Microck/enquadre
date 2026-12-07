//! CPU rendering for native windows. Scene order and color math follow Blade's shaders.

mod raster;
mod surface;

use crate::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, GpuSpecs,
    PlatformAtlas, PrimitiveBatch, Scene, Size, TileId,
};
use collections::FxHashMap;
use parking_lot::Mutex;
use std::{borrow::Cow, sync::Arc};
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

pub(crate) struct SoftwareRenderer {
    surface: Surface,
    size: Size<DevicePixels>,
    pixels: Vec<u32>,
    transparent: bool,
    atlas: Arc<SoftwareAtlas>,
    glyphs: raster::GlyphCorrection,
}

impl SoftwareRenderer {
    pub(crate) fn new(surface: Surface, size: Size<DevicePixels>, transparent: bool) -> Self {
        Self {
            surface,
            size,
            transparent,
            pixels: Vec::new(),
            atlas: Arc::default(),
            glyphs: raster::GlyphCorrection::from_env(),
        }
    }

    pub(crate) fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        #[cfg(target_os = "windows")]
        if self.size != size {
            self.pixels.clear();
            if size.width.0 <= 1 || size.height.0 <= 1 {
                self.pixels = Vec::new();
            }
        }
        self.size = size;
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn has_frame(&self) -> bool {
        !self.pixels.is_empty()
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn present_cached(&mut self) -> bool {
        self.has_frame()
            && self.surface.present(
                &self.pixels,
                self.size.width.0 as usize,
                self.size.height.0 as usize,
            ).is_ok()
    }

    #[cfg(not(target_os = "windows"))]
    pub(crate) fn update_transparency(&mut self, transparent: bool) {
        self.transparent = transparent;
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
        self.pixels.resize(width * height, 0);
        self.pixels
            .fill(if self.transparent { 0 } else { 0xff000000 });
        let storage = self.atlas.0.lock();
        let mut frame = raster::Frame {
            pixels: &mut self.pixels,
            width,
            height,
        };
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
                    let texture = storage.textures[texture_id.index as usize]
                        .as_ref()
                        .unwrap();
                    for sprite in sprites {
                        frame.mono_sprite(sprite, texture, &self.glyphs)
                    }
                }
                PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites,
                } => {
                    let texture = storage.textures[texture_id.index as usize]
                        .as_ref()
                        .unwrap();
                    for sprite in sprites {
                        frame.poly_sprite(sprite, texture)
                    }
                }
                // Video surfaces contain native CVPixelBuffers and are implemented only on macOS.
                PrimitiveBatch::Surfaces(_) => {}
            }
        }
        drop(storage);
        if let Err(error) = self.surface.present(&self.pixels, width, height) {
            log::error!("Unable to present software frame: {error:#}");
        }
    }
}
