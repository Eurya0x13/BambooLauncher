// Composite against transparency so the launcher wallpaper remains live. The last
// presented frame is the source of the next wipe, including a partially finished one.
struct Composition {
    reveal: f32,
    light: f32,
    span: f32,
    floor: f32,
    viewport: vec2f,
    offset: vec2f,
    output: vec2f,
    gathering: f32,
    // Positive hides the paper. Negative blends in the phone overview grid.
    paper_mode: f32,
    clip: vec4f,
}

@group(0) @binding(0) var terrain: texture_2d<f32>;
@group(0) @binding(1) var previous: texture_2d<f32>;
@group(0) @binding(2) var bilinear: sampler;
@group(0) @binding(3) var<uniform> c: Composition;

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(uv * 2. - 1., 0., 1.);
}

// Screen-space drafting paper. Use logical pixels, not the scaled camera span:
// zooming or following an animal must not change the pitch of the paper.
fn ground(uv: vec2f) -> vec4f {
    let size = c.viewport;
    let origin = vec2f(uv.x + .07, 1. - uv.y) * size;
    let phone = max(0., -c.paper_mode);
    let first = vec2f(.34694, .93788);
    let second = mix(vec2f(.55484, .83195), first, phone);
    let bands = vec2f(dot(origin, first), dot(vec2f((1.03 - uv.x) * size.x, origin.y), second));
    let pitch = mix(vec2f(23., 28.), vec2f(14.), phone);
    let distance = abs(fract((bands - .575) / pitch + .5) - .5) * pitch;
    let pixel = max(.25, size.y / c.output.y);
    let line = 1. - smoothstep(vec2f(.16), vec2f(.58 + .49 * pixel), distance);
    let stroke = max(line.x, line.y);

    // The fade peaks below the model, at 68% of the viewport height.
    let radial = length((uv - vec2f(.48, .68)) / vec2f(.715, .54));
    let mask = max(0., 1. - min(radial, .52) * 1.28205 - max(0., radial - .52) * .9009);
    let margin = min(uv, 1. - uv);
    let edge = smoothstep(0., .056, margin.x) * smoothstep(0., .045, margin.y);
    let grid_color = mix(vec3f(.588, .671, .639), vec3f(.361, .51, .494), c.light);
    let grid_alpha = mask * stroke * mix(.57, .42, c.light) * edge * (1. - .56 * phone);

    let paper = (uv - vec2f(.5, .53)) / vec2f(.55, .47);
    let haze = max(0., 1. - length(paper)) * mix(.446, .46, c.light) * edge * (1. - phone);
    let wash = mix(vec3f(.827, .922, .886), vec3f(.075, .2, .298), c.light);
    let point = (uv - .5 - c.offset) * size / c.span;
    let center = mix(vec2f(-.056, .205), vec2f(0., .28), phone);
    let p = (point - center) * mix(vec2f(2.42, 5.1), vec2f(1.95, 7.6), phone);
    let shadow = exp(-dot(p, p) * 1.56) * mix(.25, .68, c.light) * c.floor * edge;
    let tint = mix(vec3f(.094, .2, .15), vec3f(0.), c.light);
    let base = vec4f(grid_color, 1.) * grid_alpha
        + vec4f(wash, 1.) * (haze * (1. - grid_alpha));

    return vec4f(tint, 1.) * shadow + base * (1. - shadow);
}

// Integrate the pixel footprint before the readback. At exactly 2x the hardware
// bilinear tap is the average of four resolved pixels (16 coverage samples).
fn filtered(uv: vec2f, at: vec2i) -> vec4f {
    let view = vec2f(textureDimensions(terrain));
    if all(view == c.output) {
        return textureLoad(terrain, at, 0);
    }
    if all(view == c.output * 2.) {
        return textureSampleLevel(terrain, bilinear, uv, 0.);
    }
    // A slightly wider tent stabilizes leaves and fine edges on the small diorama.
    let ratio = view.x / c.output.x;
    let d = vec2f(mix(.26, .36, smoothstep(1.25, 1.75, ratio))) / c.output;
    let e = vec2f(d.x, -d.y);
    let first = textureSampleLevel(terrain, bilinear, uv + d, 0.)
        + textureSampleLevel(terrain, bilinear, uv - d, 0.);
    let last = textureSampleLevel(terrain, bilinear, uv + e, 0.)
        + textureSampleLevel(terrain, bilinear, uv - e, 0.);
    return (first + last) * .25;
}

fn compose(point: vec4f, previous_bgra: bool) -> vec4f {
    let uv = point.xy / c.output;
    let layer = filtered(uv, vec2i(point.xy));
    var color = layer;
    if c.gathering > 0. {
        // Let the hillside fall back into the desktop canvas at the edge of the shot.
        // The outermost guests stand within the full-opacity center.
        let rim = min(uv, 1. - uv);
        let fade = smoothstep(vec2f(0.), vec2f(.14, .15), rim);
        color *= mix(1., fade.x * fade.y, smoothstep(.04, .45, c.gathering));
    }
    if layer.a < .999 && c.gathering < .45 && c.paper_mode <= 0. {
        let slot_uv = c.clip.xy + uv * c.clip.zw;
        color += ground(slot_uv) * ((1. - layer.a) * (1. - smoothstep(0., .45, c.gathering)));
    }

    if c.reveal < 1. {
        let t = c.reveal;
        let cell = floor(vec2f(uv.x, 1. - uv.y) * 54.);
        let jitter = fract(sin(dot(cell, vec2f(1.51, 4.71))) * 4731.) * .045;
        let edge = dot(cell, vec2f(.7, .3)) / 54. + jitter;
        let a = smoothstep(edge - .18, edge + .18, mix(-.2, 1.24, t));
        let sample_uv = (uv - .5) * (1. + t * t * .12) + .5 + vec2f(.032, .02) * t;
        let sampled = textureSampleLevel(previous, bilinear, sample_uv, 0.);
        let old = select(sampled, sampled.bgra, previous_bgra);
        color = mix(vec4f(old.rgb * old.a, old.a), color, a);
    }

    return color;
}

@fragment
fn resolve(@builtin(position) point: vec4f) -> @location(0) vec4f {
    let color = compose(point, true);
    // RenderImage accepts straight-alpha BGRA bytes. Avoid a second CPU swizzle pass.
    let rgb = select(color.bgr / max(color.a, .0001), color.bgr, color.a >= .999);
    return vec4f(rgb, color.a);
}

@fragment
fn resolve_rgba(@builtin(position) point: vec4f) -> @location(0) vec4f {
    let color = compose(point, false);
    // Zero-copy GPUI textures sample straight RGBA directly without channel swizzling.
    let rgb = select(color.rgb / max(color.a, .0001), color.rgb, color.a >= .999);
    return vec4f(rgb, color.a);
}
