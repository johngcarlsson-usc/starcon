// Arilou hyper-blade light trail (see src/bladefx.rs). One quad
// centred on where the combo started. Smoke density is simulated on
// the CPU, sampled from `field` and given fine noise detail here.
// Output is "additive-looking" glow over the dark arena: colour is
// normalised by its brightest channel and that channel is the alpha.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Params {
    // th1 (blade angle, rad), |spin| (rad/s), active time, time since end
    a: vec4<f32>,
    // on (0..1), blade length (quad units), trail life (s), turbulence
    b: vec4<f32>,
    // time, unused, look scale, brightness
    c: vec4<f32>,
    // spin sign, blade origin offset x/y (quad units), streak amount
    d: vec4<f32>,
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
    let p = (in.uv * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
    let T = P.c.x;
    var dens = 0.0;

    // Field units: the look was tuned on a smaller quad; P.c.z rescales.
    let pl = p * P.c.z;
    let enc = textureSample(field_t, field_s, in.uv).r;
    dens = enc * enc * 2.0;
    let detail = 0.55 + 0.9 * fbm(pl * 9.0 + vec2<f32>(T * 0.2, -T * 0.1));
    dens = dens * mix(1.0, detail, 0.45);

    let deep = vec3<f32>(0.04, 0.12, 0.55);
    let mid = vec3<f32>(0.3, 0.66, 1.0);
    let hi = vec3<f32>(0.82, 0.97, 1.0);
    var g = mix(deep, mid, smoothstep(0.05, 0.55, dens));
    g = mix(g, hi, smoothstep(0.6, 1.4, dens));
    var c = g * (1.0 - exp(-dens * 2.6)) * 1.6
        + vec3<f32>(0.55, 0.8, 1.0) * smoothstep(0.9, 2.0, dens) * 0.5;
    c = c * P.c.w;
    c = 1.0 - exp(-c * 1.4);
    // Round fade (the field is also absorbed towards a circle).
    c = c * smoothstep(1.0, 0.8, length(p));
    let a = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
    return vec4<f32>(c / max(a, 0.0001), a);
}
