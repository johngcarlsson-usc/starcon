// Steam wisp particle: a soft, torn, curling puff. Colour and fade come
// from the effect's colour curve (`in.color`).
#import bevy_enoki::particle_vertex_out::{ VertexOutput }

@group(1) @binding(0) var<uniform> tint: vec4<f32>;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x);
    let b = mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(a, b, u.y);
}

fn fbm(p0: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var p = p0;
    for (var k = 0; k < 4; k = k + 1) {
        v = v + a * noise(p);
        p = p * 2.07;
        a = a * 0.5;
    }
    return v;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let seed = in.lifetime_total * 71.0;
    let t = in.lifetime_frac;
    let p = in.uv - vec2<f32>(0.5, 0.5);
    // Domain-warped noise gives the stringy, curling look of steam.
    let warp = vec2<f32>(fbm(p * 2.0 + vec2<f32>(seed, t * 1.3)), fbm(p * 2.0 + vec2<f32>(t * 1.1, seed)));
    let n = fbm(p * 3.0 + warp * 1.8 + vec2<f32>(seed * 0.3, -t * 2.0));
    let d = length(p) * 2.0 + (n - 0.5) * 1.1;
    let puff = smoothstep(1.0, 0.15, d);
    let strands = smoothstep(0.35, 0.75, n);
    let alpha = puff * (0.35 + 0.65 * strands) * in.color.a * tint.a;
    return vec4<f32>(in.color.rgb * tint.rgb, alpha);
}
