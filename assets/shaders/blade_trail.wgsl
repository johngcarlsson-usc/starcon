// Arilou hyper-blade light trail (see src/bladefx.rs). One quad
// centred on where the combo started; three looks:
//   style 1 (Smoke) / 2 (Fluid): density simulated on the CPU, sampled
//     from `field` and given fine noise detail here.
//   style 3 (Noise): analytic — how long ago the blade swept each
//     point, dissolved into warped wisps. No texture needed.
// Output is "additive-looking" glow over the dark arena: colour is
// normalised by its brightest channel and that channel is the alpha.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Params {
    // th1 (blade angle, rad), |spin| (rad/s), active time, time since end
    a: vec4<f32>,
    // on (0..1), blade length (quad units), trail life (s), turbulence
    b: vec4<f32>,
    // time, style, unused, brightness
    c: vec4<f32>,
    // spin sign, blade origin offset x/y (quad units), streak amount
    d: vec4<f32>,
};

@group(2) @binding(0) var<uniform> P: Params;
@group(2) @binding(1) var field_t: texture_2d<f32>;
@group(2) @binding(2) var field_s: sampler;

const TAU: f32 = 6.2831853;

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

fn modp(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}

fn streak(r: f32, t: f32) -> f32 {
    let s = smoothstep(0.38, 0.78, fbm(vec2<f32>(r * 20.0, t * 0.25))) + 0.12;
    return mix(0.55, s, P.d.w);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = (in.uv * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
    let T = P.c.x;
    let style = P.c.y;
    let turb = P.b.w;
    let life = P.b.z;
    let len = P.b.y;
    var dens = 0.0;
    var heat = 0.0;

    if (style < 2.5) {
        dens = textureSample(field_t, field_s, in.uv).r * 2.0;
        let detail = 0.55 + 0.9 * fbm(p * 9.0 + vec2<f32>(T * 0.2, -T * 0.1));
        dens = dens * mix(1.0, detail, 0.45);
    } else {
        let sgn = P.d.x;
        let spin = max(P.a.y, 0.5);
        let th1 = P.a.x * sgn;
        let t_end = P.a.z;
        let since0 = P.a.w;
        let pb = p - P.d.yz;
        let r = length(pb);
        let per = TAU / spin;
        var dsum = 0.0;
        var hsum = 0.0;
        for (var k = 0; k < 4; k = k + 1) {
            let wob = (fbm(pb * 2.2 + vec2<f32>(T * 0.2, 0.0)) - 0.5) * turb;
            let ang = atan2(pb.y, pb.x) * sgn;
            let since = modp(th1 - ang - wob * 0.35, TAU) / spin + f32(k) * per;
            if (since > t_end) {
                break;
            }
            let age = since + since0;
            let drift = r - age * 0.07;
            let q = pb * (1.0 - age * 0.05) + vec2<f32>(0.0, -age * 0.06);
            let n = fbm(q * 3.0 + vec2<f32>(age * 0.7, -age * 0.4) * turb + wob);
            let feather = 0.015 + age * 0.22 * (0.4 + turb * 0.6);
            let rad = smoothstep(len + feather, len - feather, drift) * smoothstep(0.04, 0.09, r);
            let body = exp(-age / life) * 0.6 * streak(drift, T - age);
            let wisp = smoothstep(0.15 + age / life * 0.35, 0.75, n);
            dsum = dsum + rad * body * mix(1.0, wisp * 1.7, clamp(age * 2.2, 0.0, 1.0));
            hsum = hsum + rad * exp(-age / 0.05);
        }
        dens = dsum * 1.25;
        heat = min(hsum, 1.0) * P.b.x * 0.8;
    }

    let deep = vec3<f32>(0.04, 0.12, 0.55);
    let mid = vec3<f32>(0.3, 0.66, 1.0);
    let hi = vec3<f32>(0.82, 0.97, 1.0);
    var g = mix(deep, mid, smoothstep(0.05, 0.55, dens));
    g = mix(g, hi, smoothstep(0.6, 1.4, dens));
    var c = g * (1.0 - exp(-dens * 2.6)) * 1.6
        + vec3<f32>(0.55, 0.8, 1.0) * smoothstep(0.9, 2.0, dens) * 0.5
        + vec3<f32>(0.9, 0.97, 1.0) * heat;
    c = c * P.c.w;
    c = 1.0 - exp(-c * 1.4);
    // Hide the quad's square edge.
    c = c * smoothstep(1.0, 0.86, max(abs(p.x), abs(p.y)));
    let a = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
    return vec4<f32>(c / max(a, 0.0001), a);
}
