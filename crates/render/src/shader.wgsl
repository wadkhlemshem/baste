// One pipeline draws everything: rounded rectangles with borders, and glyphs
// from the atlas. Instances are drawn in order, and each carries its own clip
// rectangle, so a whole frame is a single draw call with no state changes.

struct Globals {
    viewport: vec2<f32>,
    atlas: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;

struct Instance {
    @location(0) rect: vec4<f32>,         // x, y, width, height in pixels
    @location(1) clip: vec4<f32>,         // left, top, right, bottom in pixels
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) uv: vec4<f32>,           // glyphs: atlas left, top, right, bottom in texels
    @location(5) params: vec4<f32>,       // corner radius, border width, kind (0 quad, 1 glyph), unused
};

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,        // pixels from the rectangle's centre
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) half_size: vec2<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) color: vec4<f32>,
    @location(5) @interpolate(flat) border_color: vec4<f32>,
    @location(6) @interpolate(flat) params: vec4<f32>,
};

@vertex
fn vertex(@builtin(vertex_index) index: u32, instance: Instance) -> Varyings {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let pixel = instance.rect.xy + corner * instance.rect.zw;
    var out: Varyings;
    out.position = vec4<f32>(
        pixel.x / globals.viewport.x * 2.0 - 1.0,
        1.0 - pixel.y / globals.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.local = (corner - 0.5) * instance.rect.zw;
    out.uv = mix(instance.uv.xy, instance.uv.zw, corner) / globals.atlas;
    out.half_size = instance.rect.zw * 0.5;
    out.clip = instance.clip;
    out.color = instance.color;
    out.border_color = instance.border_color;
    out.params = instance.params;
    return out;
}

// Signed distance to a rounded box centred on the origin.
fn rounded_box(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(point) - half_size + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let pixel = in.position.xy;
    if pixel.x < in.clip.x || pixel.y < in.clip.y || pixel.x >= in.clip.z || pixel.y >= in.clip.w {
        discard;
    }
    if in.params.z > 0.5 {
        let coverage = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0).r;
        return vec4<f32>(in.color.rgb, in.color.a * coverage);
    }
    let radius = min(in.params.x, min(in.half_size.x, in.half_size.y));
    let distance = rounded_box(in.local, in.half_size, radius);
    let border = in.params.y;
    var color = in.color;
    if border > 0.0 {
        // 1 inside the border's inner edge, 0 on the border itself.
        let inside = clamp(0.5 - (distance + border), 0.0, 1.0);
        color = mix(in.border_color, in.color, inside);
    }
    return vec4<f32>(color.rgb, color.a * clamp(0.5 - distance, 0.0, 1.0));
}
