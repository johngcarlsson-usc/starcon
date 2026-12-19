// Explosion puff with a palette: same noisy flame body as vfx_fire, but
// the heat ramp runs core -> hot -> mid -> deep -> soot using colours
// from the material, so one effect renders fire, plasma, acid, etc.
// `in.color.a` scales the heat; `in.color.r` < 0.5 makes a tight spark.
#import bevy_enoki::particle_vertex_out::{ VertexOutput }

struct Palette {
    deep: vec4<f32>,
    mid: vec4<f32>,
    hot: vec4<f32>,
    core: vec4<f32>,
};

@group(1) @binding(0) var<uniform> pal: Palette;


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
    var d: f32;
    if (in.color.r < 0.5) {
        // Spark: a hard bright point with a soft halo, no turbulence.
        d = length(p) * 2.6;
    } else {
        let n = fbm(p * 3.2 + vec2<f32>(seed, seed * 0.61 - t * 4.0));
        d = length(p) * 2.0 + (n - 0.5) * 0.85;
    }
    let body = clamp(1.0 - d, 0.0, 1.0);
    let heat = body * (1.0 - t * 0.9) * in.color.a * 1.6;

    var col = mix(pal.deep.rgb * 0.14, pal.deep.rgb, smoothstep(0.0, 0.25, heat));
    col = mix(col, pal.mid.rgb, smoothstep(0.2, 0.55, heat));
    col = mix(col, pal.hot.rgb, smoothstep(0.5, 0.85, heat));
    col = mix(col, pal.core.rgb, smoothstep(0.85, 1.2, heat));

    let alpha = smoothstep(0.0, 0.3, body) * clamp(heat * 2.5 + 0.15 * (1.0 - t), 0.0, 1.0);
    return vec4<f32>(col, alpha);
}
