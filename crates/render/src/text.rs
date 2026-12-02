//! Text shaping and the glyph atlas, on cosmic-text.

use std::collections::HashMap;
use std::rc::Rc;

use cosmic_text::{Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight};

/// Line height as a multiple of the font size. The same as Iced's default.
pub const LINE_HEIGHT: f32 = 1.3;

/// How a run of text is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    /// Font size in pixels.
    pub size: f32,
    /// Font weight: 400 is regular, 600 semibold, 700 bold.
    pub weight: u16,
    /// The height of a line in pixels.
    pub line_height: f32,
}

impl TextStyle {
    /// Regular weight at the default line height.
    pub fn new(size: f32) -> Self {
        TextStyle {
            size,
            weight: 400,
            line_height: size * LINE_HEIGHT,
        }
    }
}

/// Shaped text, positioned relative to its top-left corner.
#[derive(Debug)]
pub struct TextLayout {
    /// The width of the widest line.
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

/// The string, then size, weight, line height and wrap width as bits.
type LayoutKey = (Box<str>, [u32; 4]);

/// Shapes text and caches the result per string, style and wrap width.
pub struct TextSystem {
    pub(crate) fonts: FontSystem,
    layouts: HashMap<LayoutKey, CachedLayout>,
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

    /// Makes the first installed family of a short list of common
    /// sans-serif fonts that comes in a regular and a bold weight the font
    /// of all text, and returns its name. Without this, text is set in
    /// cosmic-text's default sans-serif family, and when that family is not
    /// installed each weight falls back to a different font (on the machine
    /// this was written on, bold came out in a monospace one).
    pub fn use_family_with_weights(&mut self) -> Option<String> {
        const CANDIDATES: [&str; 7] = [
            "Inter",
            "Helvetica Neue",
            "Arial",
            "Noto Sans",
            "DejaVu Sans",
            "Liberation Sans",
            "Helvetica",
        ];
        let has = |fonts: &FontSystem, family: &str, weight: u16| {
            fonts
                .db()
                .faces()
                .any(|face| face.weight.0 == weight && face.families.iter().any(|(name, _)| name == family))
        };
        let family = CANDIDATES
            .into_iter()
            .find(|family| has(&self.fonts, family, 400) && has(&self.fonts, family, 700))?;
        self.fonts.db_mut().set_sans_serif_family(family);
        self.layouts.clear();
        Some(family.to_owned())
    }

    /// Shapes `text` on one line, in regular weight, in the default
    /// sans-serif font.
    pub fn layout(&mut self, text: &str, size: f32) -> Rc<TextLayout> {
        self.layout_styled(text, TextStyle::new(size), None)
    }

    /// Shapes `text` in the default sans-serif font. With a `wrap` width,
    /// lines break at words to fit it; without, the text is one line.
    pub fn layout_styled(&mut self, text: &str, style: TextStyle, wrap: Option<f32>) -> Rc<TextLayout> {
        let frame = self.frame;
        let key: LayoutKey = (
            Box::from(text),
            [
                style.size.to_bits(),
                style.weight as u32,
                style.line_height.to_bits(),
                wrap.map_or(u32::MAX, f32::to_bits),
            ],
        );
        if let Some(cached) = self.layouts.get_mut(&key) {
            cached.last_used = frame;
            return cached.layout.clone();
        }

        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, style.line_height));
        buffer.set_size(&mut self.fonts, wrap, None);
        // Complex shaping only where it can matter, as Iced does by default.
        let shaping = if text.is_ascii() {
            Shaping::Basic
        } else {
            Shaping::Advanced
        };
        let attrs = Attrs::new().family(Family::SansSerif).weight(Weight(style.weight));
        buffer.set_text(&mut self.fonts, text, &attrs, shaping, None);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut layout = TextLayout {
            width: 0.0,
            height: style.line_height,
            glyphs: Vec::new(),
        };
        let mut lines = 0;
        for run in buffer.layout_runs() {
            lines += 1;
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
        layout.height = style.line_height * lines.max(1) as f32;
        let layout = Rc::new(layout);
        self.layouts.insert(
            key,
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
