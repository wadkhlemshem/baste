// One pipeline draws everything: rounded rectangles with borders, their soft
// shadows, and glyphs from the atlas. Instances are drawn in order, and each carries its own clip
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
    @location(4) uv: vec4<f32>,           // glyphs: atlas left, top, right, bottom in texels;
                                          // otherwise corner radii: top-left, top-right, bottom-right, bottom-left
    @location(5) params: vec4<f32>,       // border width, rotation in radians, kind (0 quad, 1 glyph, 2 shadow), blur
};

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,        // pixels from the rectangle's centre
    @location(1) uv: vec2<f32>,
    @location(7) @interpolate(flat) radii: vec4<f32>,
    @location(2) @interpolate(flat) half_size: vec2<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) color: vec4<f32>,
    @location(5) @interpolate(flat) border_color: vec4<f32>,
    @location(6) @interpolate(flat) params: vec4<f32>,
    // How far from the centre a fragment is certain to have the plain fill
    // colour: clear of every corner, the border, the edge and a shadow's
    // blur. Negative where there is no such region.
    @location(8) @interpolate(flat) inner: vec2<f32>,
};

@vertex
fn vertex(@builtin(vertex_index) index: u32, instance: Instance) -> Varyings {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    // A shadow reaches beyond its rectangle by its blur, and a turned
    // rectangle beyond its upright one by at most half its diagonal.
    var grow = vec2<f32>(0.0);
    if instance.params.z > 1.5 {
        grow = vec2<f32>(instance.params.w);
    } else if instance.params.y != 0.0 {
        grow = vec2<f32>(length(instance.rect.zw) * 0.5) - instance.rect.zw * 0.5;
    }
    let size = instance.rect.zw + grow * 2.0;
    let whole = instance.rect.xy - grow + corner * size;
    var pixel = whole;
    // An upright instance is cut to its clip rectangle here, so no fragment
    // of it lies outside. A turned one is cut per fragment instead.
    if instance.params.y == 0.0 {
        pixel = clamp(pixel, instance.clip.xy, max(instance.clip.xy, instance.clip.zw));
    }
    var out: Varyings;
    out.position = vec4<f32>(
        pixel.x / globals.viewport.x * 2.0 - 1.0,
        1.0 - pixel.y / globals.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.local = (corner - 0.5) * size + (pixel - whole);
    out.radii = instance.uv;
    let uv_step = (instance.uv.zw - instance.uv.xy) / max(instance.rect.zw, vec2<f32>(1.0));
    out.uv = (mix(instance.uv.xy, instance.uv.zw, corner) + (pixel - whole) * uv_step) / globals.atlas;
    out.half_size = instance.rect.zw * 0.5;
    out.clip = instance.clip;
    out.color = instance.color;
    out.border_color = instance.border_color;
    out.params = instance.params;
    out.inner = vec2<f32>(-1.0);
    if instance.params.y == 0.0 && (instance.params.z < 0.5 || instance.params.z > 1.5) {
        let radii = instance.uv;
        let radius = min(max(max(radii.x, radii.y), max(radii.z, radii.w)), min(out.half_size.x, out.half_size.y));
        var margin = radius + instance.params.x + 1.0;
        if instance.params.z > 1.5 {
            margin = radius + instance.params.w;
        }
        out.inner = out.half_size - vec2<f32>(margin);
    }
    return out;
}

// The radius of the corner nearest to a point: top-left, top-right,
// bottom-right, bottom-left.
fn corner_radius(point: vec2<f32>, radii: vec4<f32>, half_size: vec2<f32>) -> f32 {
    var radius = radii.x;
    if point.x >= 0.0 && point.y < 0.0 {
        radius = radii.y;
    } else if point.x >= 0.0 {
        radius = radii.z;
    } else if point.y >= 0.0 {
        radius = radii.w;
    }
    return min(radius, min(half_size.x, half_size.y));
}

// Signed distance to a rounded box centred on the origin.
fn rounded_box(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(point) - half_size + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let pixel = in.position.xy;
    if in.params.y != 0.0
        && (pixel.x < in.clip.x || pixel.y < in.clip.y || pixel.x >= in.clip.z || pixel.y >= in.clip.w)
    {
        return vec4<f32>(0.0);
    }
    // Most of a large rectangle is plain fill. Leaving early there is what
    // keeps full-window backgrounds cheap: the distance maths below cost
    // about 0.5 ms a frame over the dashboard's backgrounds on an M1 Max.
    let from_centre = abs(in.local);
    if from_centre.x <= in.inner.x && from_centre.y <= in.inner.y {
        return in.color;
    }
    if in.params.z > 0.5 && in.params.z < 1.5 {
        let coverage = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0).r;
        return vec4<f32>(in.color.rgb, in.color.a * coverage);
    }
    var local = in.local;
    if in.params.y != 0.0 {
        let c = cos(in.params.y);
        let s = sin(in.params.y);
        local = vec2<f32>(c * local.x + s * local.y, c * local.y - s * local.x);
    }
    let distance = rounded_box(local, in.half_size, corner_radius(local, in.radii, in.half_size));
    if in.params.z > 1.5 {
        // A shadow: opaque well inside the box, gone one blur outside it.
        let blur = max(in.params.w, 0.001);
        return vec4<f32>(in.color.rgb, in.color.a * (1.0 - smoothstep(-blur, blur, distance)));
    }
    let border = in.params.x;
    var color = in.color;
    if border > 0.0 {
        // 1 inside the border's inner edge, 0 on the border itself.
        let inside = clamp(0.5 - (distance + border), 0.0, 1.0);
        color = mix(in.border_color, in.color, inside);
    }
    return vec4<f32>(color.rgb, color.a * clamp(0.5 - distance, 0.0, 1.0));
}
