// Tau Slider "Rewind": a cool, washed-out grade over the arena with VHS
// scanlines and tracking wobble, a huge translucent clock whose hands run
// backwards, a prismatic aura that keeps the Slider in full colour, the
// enemy's landing ghost ring, and the resume flash. Everything is soft:
// exponential falloffs, no hard edges.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> at: vec4<f32>;
@group(2) @binding(1) var<uniform> look: vec4<f32>;
@group(2) @binding(2) var<uniform> more: vec4<f32>;

const tau = 6.2831853;

fn hash(p: vec2<f32>) -> f32 {
    let v = fract(p * vec2<f32>(0.1031, 0.11369));
    let b = v + dot(v, v.yx + 19.19);
    return fract(b.x * b.y * 17.0);
}
fn halo(d: f32, w: f32) -> f32 {
    return exp(-abs(d) / w);
}
fn hue(h: f32) -> vec3<f32> {
    return clamp(abs(fract(h + vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
}
// Distance from p to a soft capsule from the origin along angle a.
fn hand(p: vec2<f32>, a: f32, len: f32) -> f32 {
    let d = vec2<f32>(sin(a), cos(a));
    let h = clamp(dot(p, d), 0.0, len);
    return length(p - d * h);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = look.x;
    let grade = look.y;
    let flash = look.z;
    let hands = look.w;
    let slow = more.z;
    let view_h = max(more.w, 1.0);
    let uv = vec2<f32>(in.uv.x, 1.0 - in.uv.y);
    let w = in.world_position.xy;
    // World units per uv on each axis gives the screen's aspect.
    let fw = vec2<f32>(abs(dpdx(w.x) / max(abs(dpdx(in.uv.x)), 1e-6)), abs(dpdy(w.y) / max(abs(dpdy(in.uv.y)), 1e-6)));

    // ---- Grade: cool sepia wash, darker at the edges. ----
    let vig = length((uv - 0.5) * vec2<f32>(1.25, 1.0));
    var tint = mix(vec3<f32>(0.012, 0.018, 0.032), vec3<f32>(0.03, 0.022, 0.012), 0.35 + 0.25 * sin(uv.y * 3.0 + t * 0.2));
    tint *= 1.0 - 0.55 * smoothstep(0.35, 0.85, vig);
    var a = grade * (0.36 + 0.36 * smoothstep(0.3, 0.9, vig));

    // ---- VHS: scanlines, a rolling tracking band, sideways wobble. ----
    let wob = 0.004 * sin(uv.y * 40.0 + t * 13.0) * grade;
    let scan = 0.5 + 0.5 * sin((uv.y + wob) * view_h * 0.9);
    a += grade * 0.08 * scan;
    let band_y = fract(t * 0.23);
    let band = halo(uv.y - band_y, 0.018) + 0.5 * halo(uv.y - fract(band_y + 0.37), 0.008);
    let snow = hash(floor(vec2<f32>(uv.x * 220.0 + sin(t * 31.0) * 9.0, uv.y * 140.0 + t * 60.0)));
    var glow = vec3<f32>(0.0);
    var ga = grade * band * (0.04 + 0.12 * snow);
    glow += vec3<f32>(0.85, 0.9, 1.0) * ga;

    // ---- The clock face: centred on screen, hands spinning backwards. ----
    let aspect = clamp(fw.x / max(fw.y, 1e-4), 0.3, 4.0);
    let q = (uv - 0.5) * vec2<f32>(aspect, 1.0);
    let r = length(q);
    let R = 0.36;
    let gold = vec3<f32>(1.0, 0.86, 0.55);
    var clock = 0.55 * halo(r - R, 0.006) + 0.25 * halo(r - R * 0.94, 0.003) + 0.12 * halo(r - R, 0.05);
    let ang = atan2(q.x, q.y);
    for (var i = 0; i < 12; i++) {
        let ta = f32(i) / 12.0 * tau;
        let tp = vec2<f32>(sin(ta), cos(ta)) * R * 0.86;
        let big = select(0.55, 1.0, i % 3 == 0);
        clock += big * halo(length(q - tp), 0.008 * big);
    }
    // Minute ticks: a soft ring of dots.
    let mt = fract(ang / tau * 60.0 + 0.5) - 0.5;
    clock += 0.25 * halo(mt, 0.04) * halo(r - R * 0.9, 0.004);
    clock += 0.9 * halo(hand(q, hands, R * 0.78), 0.006);
    clock += 0.9 * halo(hand(q, hands / 12.0, R * 0.5), 0.010);
    clock += 0.6 * halo(hand(q, hands * 7.0, R * 0.82), 0.002);
    clock += 0.8 * halo(r, 0.012);
    let cl = clock * grade * 0.24;
    glow += gold * cl;
    ga += cl;

    // ---- The Slider stays outside time: clear hole + prismatic aura. ----
    let rs = more.y * (1.0 + 0.08 * sin(t * 6.0));
    let ds = length(w - at.xy);
    let hole = smoothstep(rs * 1.35, rs * 0.75, ds);
    a *= 1.0 - hole;
    ga *= 1.0 - hole;
    glow *= 1.0 - hole;
    let pa = atan2(w.y - at.y, w.x - at.x);
    let aura = (halo(ds - rs, 3.5) + 0.3 * halo(ds - rs, 14.0)) * (0.4 + 0.4 * grade + 0.4 * slow);
    let prism = hue(pa / tau + t * 0.6) * 1.4 + 0.2;
    glow += prism * aura * 0.7;
    ga += aura * 0.6;
    // Prismatic sparks orbiting the aura.
    for (var i = 0; i < 6; i++) {
        let sa = t * (1.6 + 0.2 * f32(i)) + f32(i) * 1.047;
        let sp = at.xy + vec2<f32>(cos(sa), sin(sa)) * rs * 1.05;
        let s = halo(length(w - sp), 4.0) * grade;
        glow += hue(f32(i) / 6.0 + t * 0.3) * s * 1.5;
        ga += s;
    }

    // ---- Landing ghost: a pale cyan ring with a turning dashed rim. ----
    if more.x > 0.5 {
        let dg = length(w - at.zw);
        let ag = atan2(w.y - at.w, w.x - at.z);
        let dash = smoothstep(0.2, 0.8, 0.5 + 0.5 * sin(ag * 10.0 - t * 4.0));
        let ring = halo(dg - 44.0, 3.0) * (0.35 + 0.65 * dash) + 0.25 * halo(dg - 44.0, 14.0);
        let g = ring * (0.65 + 0.35 * sin(t * 5.0));
        glow += vec3<f32>(0.55, 0.92, 1.0) * g;
        ga += g;
    }

    // ---- Resume: white-blue flash and a shock ring from the Slider. ----
    let shock = halo(ds - (1.0 - flash) * view_h * 1.2, 18.0) * flash;
    let fl = flash * flash;
    glow += vec3<f32>(1.3, 1.35, 1.5) * (fl * 0.75 + shock);
    ga += fl * 0.75 + shock;

    let ta = clamp(a + ga, 0.0, 1.0);
    if ta <= 0.001 {
        discard;
    }
    let col = (tint * a + glow) / max(a + ga, 1e-4);
    return vec4<f32>(min(col, vec3<f32>(1.4)), ta);
}
