// Hyper-combo screen warp: bends the finished world image (before the UI)
// with up to sixteen lenses, then grades it. See `ultimate/warp.rs`.
//   kind 0 shock ring   aux = ring width (px)
//   kind 1 lens         strength > 0 magnifies, < 0 pinches inward
//   kind 2 heat haze
//   kind 3 swirl        strength in radians at the centre
//   kind 5 door         strength = short/long axis (< 0: nothing to show),
//                       aux = facing on screen, then the shift of the view
//   kind 4 crystal      shattered-glass facets, aux = facet size (px)
#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct Warp {
    viewport: vec4<f32>,
    // target size, time, lens count
    screen: vec4<f32>,
    // tint, amount
    tint: vec4<f32>,
    // vignette, flash, extra colour split
    misc: vec4<f32>,
    // x, y, radius, strength (px)
    lens: array<vec4<f32>, 16>,
    // kind, aux
    kind: array<vec4<f32>, 16>,
    // water sheet: centre, size (px); its axis, strength (px), on
    water: vec4<f32>,
    water_axis: vec4<f32>,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var<uniform> fx: Warp;
@group(0) @binding(3) var water_t: texture_2d<f32>;

fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973);
    var r = fract(q);
    r += dot(r, r.yzx + 33.33);
    return fract((r.xx + r.yz) * r.zy);
}
fn noise2(p: vec2<f32>) -> vec2<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    return mix(mix(hash2(i), hash2(i + vec2(1., 0.)), u.x),
        mix(hash2(i + vec2(0., 1.)), hash2(i + 1.), u.x), u.y) * 2. - 1.;
}
// Nearest facet: its id (xy) and how close we are to its border (z).
fn facet(p: vec2<f32>) -> vec3<f32> {
    let i = floor(p);
    let f = fract(p);
    var best = 9.;
    var next = 9.;
    var id = i;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2(f32(x), f32(y));
            let d = length(g + hash2(i + g) - f);
            if d < best {
                next = best;
                best = d;
                id = i + g;
            } else if d < next {
                next = d;
            }
        }
    }
    return vec3(id, next - best);
}
fn pick(p: vec2<f32>) -> vec3<f32> {
    let q = clamp(p, fx.viewport.xy + 0.5, fx.viewport.zw - 0.5);
    return textureSampleLevel(scene, scene_sampler, q / fx.screen.xy, 0.).rgb;
}

@fragment
fn fragment(input: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = input.uv * fx.screen.xy;
    let base = textureSampleLevel(scene, scene_sampler, input.uv, 0.);
    if any(p < fx.viewport.xy) || any(p >= fx.viewport.zw) {
        return base;
    }
    let t = fx.screen.z;
    var off = vec2(0.);
    var glint = 0.;
    var door = vec4(0.);
    let n = i32(fx.screen.w);
    for (var i = 0; i < n; i++) {
        let l = fx.lens[i];
        let k = fx.kind[i];
        let d = p - l.xy;
        let r = max(length(d), 0.001);
        let dir = d / r;
        let u = r / max(l.z, 1.);
        if k.x > 4.5 {
            let f = vec2(cos(k.y), sin(k.y));
            let e = vec2(dot(d, f) / max(abs(l.w), 0.1), dot(d, vec2(-f.y, f.x))) / max(l.z, 1.);
            let w = smoothstep(1., 0.84, length(e));
            if w > door.w {
                door = vec4(k.zw, sign(l.w), w);
            }
        } else if k.x < 0.5 {
            let x = (r - l.z) / max(k.y, 1.);
            off -= dir * l.w * x * exp(-x * x) * 2.33;
        } else if u < 1. {
            let edge = (1. - u * u) * (1. - u * u);
            if k.x < 1.5 {
                off -= dir * l.w * u * edge * 3.5;
            } else if k.x < 2.5 {
                let w = noise2(d / 26. + vec2(0., t * 3.1)) + 0.5 * noise2(d / 11. - vec2(t * 1.7, t * 4.3));
                off += w * l.w * edge;
            } else if k.x < 3.5 {
                let a = l.w * (1. - u) * (1. - u);
                let c = cos(a);
                let s = sin(a);
                off += vec2(d.x * c - d.y * s, d.x * s + d.y * c) - d;
            } else {
                let f = facet(d / max(k.y, 4.));
                let tilt = hash2(f.xy + 7.) * 2. - 1.;
                let soft = smoothstep(1., 0.55, u);
                off += tilt * l.w * soft;
                glint += (1. - smoothstep(0., 0.07, f.z)) * soft * min(abs(l.w) / 14., 1.);
            }
        }
    }
    // Disturbed water (the Earthling wake): refract along its slope.
    var shine = 0.;
    var wet = vec2(0.);
    if fx.water_axis.w > 0.5 {
        let ax = fx.water_axis.xy;
        let nr = vec2(ax.y, -ax.x);
        let d = p - fx.water.xy;
        let q = vec2(dot(d, ax), -dot(d, nr)) / fx.water.zw + 0.5;
        if all(q > vec2(0.)) && all(q < vec2(1.)) {
            // Five taps, so the coarse grid never shows as facets.
            let e = 0.75 / vec2<f32>(textureDimensions(water_t));
            var s = textureSampleLevel(water_t, scene_sampler, q, 0.).ba * 2.;
            s += textureSampleLevel(water_t, scene_sampler, q + e, 0.).ba;
            s += textureSampleLevel(water_t, scene_sampler, q - e, 0.).ba;
            s += textureSampleLevel(water_t, scene_sampler, q + vec2(e.x, -e.y), 0.).ba;
            s += textureSampleLevel(water_t, scene_sampler, q + vec2(-e.x, e.y), 0.).ba;
            // The sheet calms towards its borders, so it has no visible edge.
            let calm = smoothstep(vec2(0.), vec2(0.14), q) * smoothstep(vec2(0.), vec2(0.14), 1. - q);
            s = (s / 6. - 128. / 255.) * 2. * calm.x * calm.y;
            let slope = ax * s.x + nr * s.y;
            wet = slope * fx.water_axis.z;
            off += wet;
            // Light from the upper left catches the faces of the waves.
            shine = dot(slope, vec2(0.6, 0.8));
        }
    }
    // Colour split: red bends more than blue, plus a radial fringe.
    let mid = (fx.viewport.xy + fx.viewport.zw) * 0.5;
    let half = (fx.viewport.zw - fx.viewport.xy) * 0.5;
    let c = (p - mid) / max(half.x, 1.);
    let split = (off - wet * 0.75) * 0.22 + c * fx.misc.z;
    var col = vec3(pick(p + off + split).r, pick(p + off).g, pick(p + off - split).b);
    if door.w > 0. {
        // Through the door: another part of the picture, or the dark.
        let there = select(vec3(0.01, 0.012, 0.03), pick(p + door.xy) * 0.92, door.z > 0.);
        col = mix(col, there, door.w);
    }
    col += vec3(0.55, 0.75, 1.) * glint * 0.35;
    col *= 1. + 0.6 * clamp(shine, -0.6, 0.8);
    // Only a faint glint on the steepest faces: the bending does the work.
    let crest = smoothstep(0.25, 0.95, shine);
    col += vec3(0.2, 0.45, 1.) * crest * 0.045;
    let gray = dot(col, vec3(0.3, 0.59, 0.11));
    col = mix(col, (col * 0.55 + gray * 0.6) * fx.tint.rgb, fx.tint.w);
    let v = length((p - mid) / half);
    col *= 1. - fx.misc.x * smoothstep(0.45, 1.45, v);
    // A flash lifts what is already bright and glows softly at the centre,
    // so it never turns the frame into one flat colour.
    col = col * (1. + 2.5 * fx.misc.y) + fx.tint.rgb * fx.misc.y * 0.45 * exp(-v * v * 3.);
    return vec4(col, base.a);
}
