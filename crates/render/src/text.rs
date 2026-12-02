//! Text shaping and the glyph atlas, on cosmic-text.

use std::collections::HashMap;
use std::rc::Rc;

use cosmic_text::{Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent};

/// Line height as a multiple of the font size. The same as Iced's default.
pub const LINE_HEIGHT: f32 = 1.3;

/// A shaped single-line string, positioned relative to its top-left corner.
#[derive(Debug)]
pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    pub(crate) glyphs: Vec<Glyph>,
}

#[derive(Debug)]
pub(crate) struct Glyph {
    pub key: CacheKey,
    /// Pixel position of the glyph's origin on the baseline.
    pub x: i32,
    pub y: i32,
}

struct CachedLayout {
    layout: Rc<TextLayout>,
    last_used: u64,
}

/// Shapes text and caches the result per (string, size).
pub struct TextSystem {
    pub(crate) fonts: FontSystem,
    layouts: HashMap<(Box<str>, u32), CachedLayout>,
    frame: u64,
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem {
    /// Loads the system fonts, which takes a moment.
    pub fn new() -> Self {
        TextSystem {
            fonts: FontSystem::new(),
            layouts: HashMap::new(),
            frame: 0,
        }
    }

    /// Shapes `text` on one line in the default sans-serif font.
    pub fn layout(&mut self, text: &str, size: f32) -> Rc<TextLayout> {
        let frame = self.frame;
        if let Some(cached) = self.layouts.get_mut(&(Box::from(text), size.to_bits())) {
            cached.last_used = frame;
            return cached.layout.clone();
        }

        let line_height = size * LINE_HEIGHT;
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line_height));
        buffer.set_size(&mut self.fonts, None, None);
        // Complex shaping only where it can matter, as Iced does by default.
        let shaping = if text.is_ascii() {
            Shaping::Basic
        } else {
            Shaping::Advanced
        };
        buffer.set_text(
            &mut self.fonts,
            text,
            &Attrs::new().family(Family::SansSerif),
            shaping,
            None,
        );
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut layout = TextLayout {
            width: 0.0,
            height: line_height,
            glyphs: Vec::new(),
        };
        for run in buffer.layout_runs() {
            layout.width = layout.width.max(run.line_w);
            for glyph in run.glyphs {
                let physical = glyph.physical((0.0, run.line_y), 1.0);
                layout.glyphs.push(Glyph {
                    key: physical.cache_key,
                    x: physical.x,
                    y: physical.y,
                });
            }
        }
        let layout = Rc::new(layout);
        self.layouts.insert(
            (Box::from(text), size.to_bits()),
            CachedLayout {
                layout: layout.clone(),
                last_used: frame,
            },
        );
        layout
    }

    /// Ends a frame: forgets every layout that was not asked for during it.
    pub fn end_frame(&mut self) {
        let frame = self.frame;
        self.layouts.retain(|_, cached| cached.last_used == frame);
        self.frame += 1;
    }

    /// Number of cached layouts.
    pub fn cached(&self) -> usize {
        self.layouts.len()
    }
}

/// Where a rasterized glyph sits in the atlas, and how to place it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AtlasGlyph {
    /// Left, top, right, bottom in atlas texels.
    pub uv: [f32; 4],
    /// Offset of the bitmap's top-left corner from the glyph origin.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

pub(crate) const ATLAS_SIZE: u32 = 2048;

/// A single-channel coverage atlas, packed in shelves.
pub(crate) struct Atlas {
    pub texture: wgpu::Texture,
    swash: SwashCache,
    /// `None` for glyphs with no bitmap (spaces) or that did not fit.
    glyphs: HashMap<CacheKey, Option<AtlasGlyph>>,
    shelf_y: u32,
    shelf_height: u32,
    next_x: u32,
}

impl Atlas {
    pub fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Atlas {
            texture,
            swash: SwashCache::new(),
            glyphs: HashMap::new(),
            shelf_y: 0,
            shelf_height: 0,
            next_x: 0,
        }
    }

    /// The glyph's place in the atlas, rasterizing and uploading it first if
    /// this is the first time it is drawn.
    pub fn glyph(&mut self, fonts: &mut FontSystem, queue: &wgpu::Queue, key: CacheKey) -> Option<AtlasGlyph> {
        if let Some(known) = self.glyphs.get(&key) {
            return *known;
        }
        let placed = self.rasterize(fonts, queue, key);
        self.glyphs.insert(key, placed);
        placed
    }

    fn rasterize(&mut self, fonts: &mut FontSystem, queue: &wgpu::Queue, key: CacheKey) -> Option<AtlasGlyph> {
        let image = self.swash.get_image_uncached(fonts, key)?;
        let (width, height) = (image.placement.width, image.placement.height);
        if width == 0 || height == 0 {
            return None;
        }
        // Colour glyphs (emoji) are drawn from their alpha only.
        let coverage: Vec<u8> = match image.content {
            SwashContent::Mask => image.data,
            SwashContent::Color | SwashContent::SubpixelMask => {
                image.data.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
            }
        };

        // One texel of padding keeps neighbours out of bilinear samples.
        if self.next_x + width + 1 > ATLAS_SIZE {
            self.shelf_y += self.shelf_height;
            self.shelf_height = 0;
            self.next_x = 0;
        }
        if self.shelf_y + height + 1 > ATLAS_SIZE || width + 1 > ATLAS_SIZE {
            return None;
        }
        let (x, y) = (self.next_x, self.shelf_y);
        self.next_x += width + 1;
        self.shelf_height = self.shelf_height.max(height + 1);

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Some(AtlasGlyph {
            uv: [x as f32, y as f32, (x + width) as f32, (y + height) as f32],
            left: image.placement.left,
            top: image.placement.top,
            width,
            height,
        })
    }
}
