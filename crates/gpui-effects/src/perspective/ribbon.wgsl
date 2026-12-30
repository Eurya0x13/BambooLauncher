@group(0) @binding(0) var sharp: texture_2d<f32>;
@group(0) @binding(1) var soft: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

struct Varying {
    @builtin(position) clip: vec4<f32>,
    @location(0) ink: vec4<f32>,
    @location(1) tint: vec4<f32>,
}

@vertex
fn project(@location(0) clip: vec4<f32>, @location(1) ink: vec4<f32>,
           @location(2) tint: vec4<f32>) -> Varying {
    return Varying(clip, ink, tint);
}

@fragment
fn ink(in: Varying) -> @location(0) vec4<f32> {
    let a = textureSample(sharp, linear_sampler, in.ink.xy).r;
    let b = textureSample(soft, linear_sampler, in.ink.xy).a;
    let coverage = mix(a, b, in.ink.z) * in.ink.w;
    return vec4(in.tint.rgb, in.tint.a * coverage);
}
