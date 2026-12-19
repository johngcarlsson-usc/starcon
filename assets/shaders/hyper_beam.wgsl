// Hyper-combo beams (additive). One quad per beam, local +Y along the
// beam: uv.y = 1 at the muzzle, 0 at the far end; uv.x across.
//
//   style 0  fusion flame column (Ur-Quan Kzer-Za): a white-hot core in
//            a churning orange/yellow body, flame tongues streaming
//            outward, heat shimmer wobbling the whole column.
//   style 1  antimatter beam (Umgah): a cyan-white core, twin helix
//            strands, rings of energy racing outward, violet haze.
//   style 2  radial flare / muzzle bloom (any colours).
//   style 3  targeting line (Kohr-Ah).
//   style 5  spinning hub ring (Druuge wheel): a glowing band with
//            sparks running round it; params2.w = the wheel angle.
//   style 7  prismatic column (Utwig discharge): white core, pale blue
//            body, rainbow fringes shimmering along the edges.
//   style 8  chrysanthemum burst (Tau Bomber requiem): two layers of
//            curved, pointed petals and fine radial streaks opening from
//            the centre; params2.z = bloom progress 0..1, params2.x seed.
//   style 4  antimatter cone (Umgah): the Drone's primary cone grown huge —
//            opening from params2.w (muzzle) to params2.y (far end) of the
//            quad half-width, glittering static like the primary, violet
//            body, cyan core and arcs of energy racing outward.
//
// Output is premultiplied and added to the frame (see fxlab::additive).
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Beam {
    core: vec4<f32>,
    mid: vec4<f32>,
    edge: vec4<f32>,
    // x time, y intensity, z style, w aspect (quad length / quad width)
    params: vec4<f32>,
    // x seed, y body radius (fraction of the quad half-width), z ignition
    // flash 0..1, w unused
    params2: vec4<f32>,
};
@group(2) @binding(0) var<uniform> b: Beam;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let bb = hash(i + vec2<f32>(1.0, 0.0));
    let c = hash(i + vec2<f32>(0.0, 1.0));
    let d = hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, bb, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 5; i = i + 1) {
        s = s + a * noise(q);
        q = q * 2.03 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return s;
}

fn flame(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let s = along * b.params.w;
    let r0 = b.params2.y;
    // Heat shimmer: the whole column wobbles sideways.
    let wob = (noise(vec2<f32>(s * 1.1 - t * 3.5, seed)) - 0.5) * 0.12
        + (noise(vec2<f32>(s * 3.7 - t * 9.0, seed + 3.0)) - 0.5) * 0.06;
    let xx = x + wob;
    // Flame tongues streaming outward.
    let n = fbm(vec2<f32>(xx * 2.6 + seed, s * 1.25 - t * 7.5));
    let n2 = fbm(vec2<f32>(xx * 5.5 + 4.0, s * 2.8 - t * 15.0));
    // Pinched at the muzzle, a touch wider toward the end.
    let pinch = 0.45 + 0.55 * smoothstep(0.0, 0.9, s);
    let flare = 1.0 + 0.22 * along;
    let r = r0 * pinch * flare * (0.82 + 0.36 * n);
    let d = abs(xx) / r;
    let tipn = fbm(vec2<f32>(xx * 3.0 + seed, t * 4.0));
    let tip = 1.0 - smoothstep(0.78 + 0.12 * tipn, 1.0, along);
    let body = smoothstep(1.3, 0.35, d + (n2 - 0.5) * 1.3) * (0.55 + 0.9 * n2);
    let inner = smoothstep(0.85, 0.1, d + (n - 0.5) * 0.5);
    let core = exp(-d * d * 4.5);
    let ax = abs(x);
    let halo = exp(-ax * ax * 10.0) * 0.3 + exp(-d * d * 0.6) * 0.15;
    // Bright streaks racing along the core.
    let streak = pow(noise(vec2<f32>(xx * 16.0, s * 0.7 - t * 22.0)), 5.0) * inner * 1.8;
    var col = b.edge.rgb * (body * 0.9 + halo)
        + b.mid.rgb * inner * 1.1
        + b.core.rgb * (core * 1.9 + streak);
    // Ignition: the column flashes white as it lights.
    col = col + b.core.rgb * b.params2.z * exp(-ax * ax * 4.0) * 1.2;
    return col * tip;
}

fn antimatter(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let s = along * b.params.w;
    let r0 = b.params2.y;
    let pinch = 0.5 + 0.5 * smoothstep(0.0, 0.6, s);
    let r = r0 * pinch * (0.88 + 0.16 * sin(s * 2.2 - t * 30.0));
    let d = abs(x) / r;
    let core = exp(-d * d * 9.0);
    let body = exp(-d * d * 2.0);
    // Twin helix strands spiralling out along the beam.
    let ph = s * 2.6 - t * 24.0;
    let w = 0.09;
    let h1 = exp(-pow((x - sin(ph) * r * 0.95) / w, 2.0));
    let h2 = exp(-pow((x + sin(ph) * r * 0.95) / w, 2.0));
    // Rings of energy racing outward.
    let rings = pow(max(0.0, sin(s * 1.5 - t * 26.0)), 14.0) * smoothstep(1.5, 0.2, d);
    let crackle = pow(fbm(vec2<f32>(x * 7.0 + seed, s * 2.2 - t * 13.0)), 2.5) * body * 1.6;
    let ax = abs(x);
    let halo = exp(-ax * ax * 10.0) * 0.35;
    let tipn = fbm(vec2<f32>(x * 3.0 + seed, t * 6.0));
    let tip = 1.0 - smoothstep(0.75 + 0.15 * tipn, 1.0, along);
    var col = b.edge.rgb * (halo + crackle)
        + b.mid.rgb * (body * 0.8 + (h1 + h2) * 0.9 + rings * 1.2)
        + b.core.rgb * core * 1.9;
    col = col + b.core.rgb * b.params2.z * exp(-ax * ax * 5.0);
    return col * tip;
}

fn flare(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let p = uv - vec2<f32>(0.5, 0.5);
    let d = length(p) * 2.0;
    let dir = p / max(length(p), 1e-4);
    // Ragged, flickering edge (noise sampled on the unit circle, so no seam).
    let n = fbm(dir * 2.2 + vec2<f32>(seed, -t * 5.0));
    let rays = pow(noise(dir * 7.0 + vec2<f32>(t * 3.0, seed)), 3.0);
    let r = 0.45 + 0.4 * n;
    let body = smoothstep(r, r * 0.25, d);
    let core = exp(-d * d * 16.0);
    let halo = pow(max(0.0, 1.0 - d), 2.2) * (0.5 + rays * 0.8);
    return b.edge.rgb * halo + b.mid.rgb * body * 1.1 + b.core.rgb * core * 2.2;
}

// Targeting line: a thin hot thread with bright dashes racing toward the
// far end (style 3).
fn lockline(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let s = along * b.params.w;
    let dash = smoothstep(0.35, 0.6, fract(s * 0.2 - t * 4.0));
    let thread = exp(-x * x * 40.0);
    let core = exp(-x * x * 300.0);
    let ends = smoothstep(0.0, 0.08, along) * smoothstep(1.0, 0.9, along);
    return (b.edge.rgb * thread * (0.35 + 0.65 * dash) + b.core.rgb * core * (0.4 + dash)) * ends;
}

fn amcone(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let s = along * b.params.w;
    let r = mix(b.params2.w, b.params2.y, along) * (0.93 + 0.08 * sin(along * 14.0 - t * 18.0));
    let d = abs(x) / max(r, 1e-3);
    let n = fbm(vec2<f32>(x * 4.0 + seed, along * 6.0 - t * 9.0));
    let body = smoothstep(1.15, 0.45, d + (n - 0.5) * 0.6);
    let core = exp(-d * d * 7.0) * (1.0 - 0.55 * along);
    // Arcs of energy racing out from the nose.
    let arcs = pow(max(0.0, sin(along * 22.0 - t * 26.0)), 10.0) * smoothstep(1.1, 0.2, d);
    // Glittering static, like the primary's noise cone.
    let cell = vec2<f32>(floor(x * 70.0), floor(along * 70.0 / max(b.params.w, 0.2)));
    let flick = floor(t * 24.0);
    let sp = step(0.8, hash(cell + vec2<f32>(flick, seed))) * body;
    let spc = mix(b.mid.rgb, b.edge.rgb * 1.6, hash(cell + vec2<f32>(3.1, flick)));
    let tipn = fbm(vec2<f32>(x * 3.0 + seed, t * 5.0));
    // The far end is an arc round the muzzle, like the primary's cone:
    // fade by distance from the nose, not by distance straight ahead.
    // (x * half-width / length = x / (2 * aspect).)
    let rr = length(vec2<f32>(along, x / (2.0 * max(b.params.w, 0.05))));
    let tip = 1.0 - smoothstep(0.7 + 0.2 * tipn, 1.0, rr);
    let col = b.edge.rgb * body * (0.45 + 0.5 * n)
        + b.mid.rgb * (core * 0.8 + arcs * 0.9)
        + b.core.rgb * core * core * 1.4
        + spc * sp * 1.3;
    return (col + b.core.rgb * b.params2.z * exp(-d * d * 3.0)) * tip;
}

fn ring(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let p = uv - vec2<f32>(0.5, 0.5);
    let d = length(p) * 2.0;
    let dir = p / max(length(p), 1e-4);
    let ang = atan2(p.y, p.x) - b.params2.w;
    let band = exp(-pow((d - 0.8) / 0.07, 2.0));
    let glow = exp(-pow((d - 0.8) / 0.25, 2.0)) * 0.35;
    // Sparks streaking round the ring (7 of them, never a cross).
    let sparks = pow(max(0.0, sin(ang * 7.0)), 18.0);
    let n = noise(dir * 4.0 + vec2<f32>(t * 3.0, 0.0));
    let edge_fade = 1.0 - smoothstep(0.9, 1.0, d);
    return (b.edge.rgb * (glow + band * (0.4 + 0.6 * n)) + b.core.rgb * band * sparks * 1.6) * edge_fade;
}

// Comet teardrop (style 6): a round white-hot head near along = 0
// tapering to a point at along = 1, flickering, orange to red down the
// tail. In units of the quad width: py = along * aspect.
fn teardrop(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let asp = max(b.params.w, 0.05);
    let py = along * asp;
    let px = abs(x) * 0.5;
    let hc = 0.5; // head centre, half a width in from the front
    var r: f32;
    if (py < hc) {
        r = sqrt(max(0.0, 0.25 - (hc - py) * (hc - py)));
    } else {
        // A smooth, concave taper: full round head easing into a long
        // fine point (a classic teardrop, no straight sides).
        let u = clamp((py - hc) / max(asp - hc, 0.05), 0.0, 1.0);
        let e = 1.0 - u;
        r = 0.5 * e * e * (3.0 - 2.0 * e) * pow(e, 0.6);
    }
    // Gentle shimmer only, so the outline stays clean.
    let n = fbm(vec2<f32>(x * 2.0 + seed, along * 3.0 - t * 6.0));
    r = r * (0.95 + 0.1 * n);
    let d = px / max(r, 1e-3);
    let body = smoothstep(1.0, 0.35, d);
    let k = clamp(py / asp, 0.0, 1.0);
    let core = exp(-d * d * 3.5) * pow(1.0 - k, 2.0);
    return b.edge.rgb * body * (1.0 - 0.5 * k) + b.mid.rgb * body * (1.0 - k) * 1.3 + b.core.rgb * core * 2.4;
}

fn hue(h: f32) -> vec3<f32> {
    let k = vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0);
    return clamp(abs(fract(vec3<f32>(h) + k) * 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn prism(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let s = along * b.params.w;
    let r = b.params2.y * (0.95 + 0.06 * sin(s * 3.0 - t * 25.0));
    let d = abs(x) / r;
    // A thin white-hot core inside a clearly blue body, so it never reads
    // as a flat white bar.
    let core = exp(-d * d * 22.0);
    let body = exp(-d * d * 1.8);
    let blue = vec3<f32>(0.25, 0.55, 1.0);
    // Rainbow fringe just outside the body, hues drifting along the beam.
    let fringe = exp(-pow((d - 1.0) / 0.35, 2.0));
    let rainbow = hue(fract(x * 0.7 + s * 0.12 - t * 1.2));
    let sheen = pow(noise(vec2<f32>(x * 9.0, s * 1.5 - t * 14.0)), 3.0) * body;
    let bands = 0.75 + 0.25 * sin(s * 2.0 - t * 30.0);
    let tip = 1.0 - smoothstep(0.85, 1.0, along);
    let col = blue * body * 0.55 * bands + b.core.rgb * (core * 0.9 + sheen * 0.35) + rainbow * fringe * 0.8
        + blue * exp(-x * x * 6.0) * 0.12 + b.core.rgb * b.params2.z * core * 0.6;
    return col * tip * 0.6;
}

// Chrysanthemum (style 8): petals open outward with a gentle swirl, the
// centre hollows out and everything fades as the bloom completes.
fn petal_layer(d: f32, ang: f32, n: f32, reach: f32, twist: f32, off: f32) -> f32 {
    let u = d / max(reach, 1e-3);
    let phi = ang * n + twist * u * u + off;
    let lobe = 0.5 + 0.5 * cos(phi);
    // Narrower toward the tip: rounded petals ending in a soft point.
    let th = 0.28 + 0.62 * u * u;
    let shape = smoothstep(th, th + 0.16, lobe);
    let along = smoothstep(1.02, 0.86, u) * smoothstep(0.05, 0.35, u);
    return shape * along * (0.35 + 0.65 * u);
}

fn chrysanthemum(uv: vec2<f32>) -> vec3<f32> {
    let k = clamp(b.params2.z, 0.0, 1.0);
    let seed = b.params2.x;
    let p = uv - vec2<f32>(0.5, 0.5);
    let d = length(p) * 2.0;
    let ang = atan2(p.y, p.x);
    let open = 1.0 - pow(1.0 - k, 4.0);
    let n = 11.0 + floor(fract(seed * 0.37) * 4.0);
    let outer = petal_layer(d, ang, n, 0.92 * open, 1.4, seed);
    let inner = petal_layer(d, ang, n, 0.62 * open, -1.1, seed + 3.14159);
    let streak = pow(0.5 + 0.5 * cos(ang * (n * 2.0 + 3.0) + seed * 1.7), 40.0)
        * smoothstep(0.98 * open + 0.04, 0.6 * open, d) * smoothstep(0.1, 0.4, d);
    let hollow = smoothstep(0.0, 0.25 + 0.4 * k, d);
    let fade = pow(1.0 - k, 2.4);
    let flash = exp(-d * d * 22.0) * pow(1.0 - k, 4.0) * 3.0;
    let halo = exp(-d * d * 6.0) * pow(1.0 - k, 6.0) * 0.12;
    let col = b.mid.rgb * outer * 1.2 * hollow + b.edge.rgb * inner * 1.1 + b.core.rgb * streak * 1.6
        + b.core.rgb * flash + b.edge.rgb * halo;
    return col * fade * smoothstep(1.0, 0.94, d);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let style = b.params.z;
    let along = 1.0 - in.uv.y;
    let x = (in.uv.x - 0.5) * 2.0;
    var col: vec3<f32>;
    if (style < 1.5) {
        if (style < 0.5) {
            col = flame(along, x);
        } else {
            col = antimatter(along, x);
        }
        // Never show the quad's edges.
        col = col * smoothstep(1.0, 0.6, abs(x)) * smoothstep(0.0, 0.02, along);
    } else if (style < 2.5) {
        col = flare(in.uv);
    } else if (style < 3.5) {
        col = lockline(along, x);
    } else if (style > 7.5) {
        col = chrysanthemum(in.uv);
    } else if (style > 6.5) {
        col = prism(along, x) * smoothstep(1.0, 0.7, abs(x)) * smoothstep(0.0, 0.02, along);
    } else if (style > 5.5) {
        col = teardrop(along, x) * smoothstep(1.0, 0.92, abs(x));
    } else if (style > 4.5) {
        col = ring(in.uv);
    } else {
        col = amcone(along, x) * smoothstep(1.0, 0.85, abs(x)) * smoothstep(0.0, 0.03, along);
    }
    return vec4<f32>(col * b.params.y, 0.0);
}
