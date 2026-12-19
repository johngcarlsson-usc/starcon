// Earthling hyper-combo wake (see src/wakefx.rs). A long quad laid
// along the blast: R = smoke density (sqrt-encoded), G = ripple
// lighting (0.5 = flat). Same palette and glow handling as the Arilou
// trail (blade_trail.wgsl).
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Params {
    // time, brightness, ripple strength, master alpha
    a: vec4<f32>,
    // quad size (along, across) in world units, turbulence, grid
    // origin distance along the blast (keeps detail world-anchored)
    b: vec4<f32>,
};

@group(2) @binding(0) var<uniform> P: Params;
@group(2) @binding(1) var field_t: texture_2d<f32>;
@group(2) @binding(2) var field_s: sampler;

fn hash(q: vec2<f32>) -> f32 {
    var p = fract(q * vec2<f32>(123.34, 456.21));
    p = p + dot(p, p + 45.32);
    return fract(p.x * p.y);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x),
               mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

fn fbm(p0: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var p = p0;
    for (var k = 0; k < 5; k = k + 1) {
        v = v + a * noise(p);
        p = p * 2.03 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return v;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let T = P.a.x;
    let f = textureSample(field_t, field_s, in.uv);
    var dens = f.r * f.r * 2.0;
    // World-anchored fine detail (~60 unit features).
    let w = vec2<f32>(in.uv.x * P.b.x + P.b.w, (0.5 - in.uv.y) * P.b.y);
    let detail = 0.55 + 0.9 * fbm(w / 61.0 + vec2<f32>(T * 0.2, -T * 0.1));
    dens = dens * mix(1.0, detail, 0.45);

    let deep = vec3<f32>(0.04, 0.12, 0.55);
    let mid = vec3<f32>(0.3, 0.66, 1.0);
    let hi = vec3<f32>(0.82, 0.97, 1.0);
    var g = mix(deep, mid, smoothstep(0.05, 0.55, dens));
    g = mix(g, hi, smoothstep(0.6, 1.4, dens));
    var c = g * (1.0 - exp(-dens * 2.6)) * 1.6
        + vec3<f32>(0.55, 0.8, 1.0) * smoothstep(0.9, 2.0, dens) * 0.5;
    c = c * P.a.y;
    // Ripple crests catch a little pale light.
    // Only the sharpest crests, faintly: it should read as a shimmer.
    let lit = smoothstep(0.62, 0.9, f.g);
    c = c + vec3<f32>(0.45, 0.7, 1.0) * lit * 0.12 * P.a.z;
    c = 1.0 - exp(-c * 1.4);
    // Soft edges all round (the grid also absorbs towards them).
    let e = smoothstep(0.0, 0.12, in.uv.x) * smoothstep(1.0, 0.96, in.uv.x)
        * smoothstep(0.5, 0.36, abs(in.uv.y - 0.5));
    c = c * e * P.a.w;
    let a = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
    return vec4<f32>(c / max(a, 0.0001), a);
}
