// Flame particle: a noisy soft blob whose colour runs white-hot ->
// yellow -> orange -> deep red -> smoke as it cools over its life.
// `in.color.a` scales the heat (so emitters can run hotter or cooler).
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
        p = p * 2.03;
        a = a * 0.5;
    }
    return v;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let seed = in.lifetime_total * 53.0;
    let t = in.lifetime_frac;
    let p = in.uv - vec2<f32>(0.5, 0.5);
    // Licking turbulence that scrolls as the particle ages.
    let n = fbm(p * 3.2 + vec2<f32>(seed, seed * 0.61 - t * 4.0));
    let d = length(p) * 2.0 + (n - 0.5) * 0.85;
    let body = clamp(1.0 - d, 0.0, 1.0);
    let heat = body * (1.0 - t * 0.9) * in.color.a * 1.6;

    var col = mix(vec3<f32>(0.12, 0.03, 0.02), vec3<f32>(0.85, 0.12, 0.02), smoothstep(0.0, 0.25, heat));
    col = mix(col, vec3<f32>(1.0, 0.5, 0.06), smoothstep(0.2, 0.55, heat));
    col = mix(col, vec3<f32>(1.0, 0.86, 0.35), smoothstep(0.5, 0.85, heat));
    col = mix(col, vec3<f32>(1.0, 1.0, 0.92), smoothstep(0.85, 1.2, heat));

    let alpha = smoothstep(0.0, 0.3, body) * clamp(heat * 2.5 + 0.15 * (1.0 - t), 0.0, 1.0);
    return vec4<f32>(col * tint.rgb, alpha * tint.a);
}
