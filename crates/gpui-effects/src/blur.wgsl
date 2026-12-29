// Horizontal pass stores coverage. The vertical pass emits straight RGBA for
// GPUI's polychrome sprite pipeline, which applies opacity and premultiplication.
struct Params {
    color: vec4<f32>,
    axis: vec2<i32>,
    radius: i32,
    reserved: i32,
    weights: array<vec4<f32>, 33>,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var out_image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: Params;

fn coverage(p: vec2<i32>, dim: vec2<i32>) -> f32 {
    if any(p < vec2(0)) || any(p >= dim) {
        return 0.0;
    }
    return textureLoad(source, p, 0).r;
}

@compute @workgroup_size(8, 8)
fn blur(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let dim = vec2<i32>(textureDimensions(source));
    if any(p >= dim) {
        return;
    }
    var a = textureLoad(source, p, 0).r * params.weights[0].x;
    for (var i = 1; i <= params.radius; i++) {
        let offset = params.axis * i;
        let w = params.weights[i / 4][i % 4];
        a += w * (coverage(p - offset, dim) + coverage(p + offset, dim));
    }
    let color = vec4<f32>(params.color.rgb, params.color.a * a);
    textureStore(out_image, p, select(color, vec4<f32>(a), params.axis.x == 1));
}
