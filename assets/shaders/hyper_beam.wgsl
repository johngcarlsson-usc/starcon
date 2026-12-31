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
//   style 9  lightning bolt: jagged, forking, re-striking 22 times a second.
//   style 10 royal star (Yehat): a pentagram drawn in one stroke;
//            params2.z = how much is drawn, params2.w = charge 0..1.
//   style 11 crystal cluster (Chenjesu): params2.z = growth, params2.w =
//            cracks 0..1.
//   style 12 phoenix (Pkunk): a bird of flame facing +Y; params2.z =
//            wings unfurled 0..1, params2.w = wing beat phase; params2.y
//            and params.w = how far wingtips and tail trail behind a turn
//            (radians).
//   style 13 wall of fire (Thraddash ignition): a ring, or the part of it burning so
//            far; see firewall().
//   style 14 flower (Supox): params2.z = open 0..1, params2.w = petals still
//            on 0..1.
//   styles 20-26 Kitamura shots: saw blade, tornado, bubble, boomerang, leaf,
//            bomb (params2.z = blink) and the slowed-space field.
//   style 27 spinning throwing star (Hasegawa Dervish).
//   style 19 light spilling out of the front of a door (Sigma).
//   style 18 round boiling fireball (Thraddash); params2.w = burnt out 0..1.
//   style 17 rim of a door in space (Sigma); params2.z = open 0..1.4,
//            params2.w = 1 linked, less when it leads nowhere yet.
//   style 16 spluttering gout of flame (Thraddash), a ragged cone;
//            params2.z = how far it has shot out, params2.w = burnt out 0..1.
//   style 15 thorned vine (Supox): params2.z = 1 while it drinks.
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

fn jag(x: f32) -> f32 {
    let i = floor(x);
    return mix(hash(vec2<f32>(i, 3.7)), hash(vec2<f32>(i + 1.0, 3.7)), fract(x)) - 0.5;
}

fn bolt(along: f32, x: f32) -> vec3<f32> {
    let k = floor(b.params.x * 22.0) * 17.3 + b.params2.x * 61.7;
    let s = along * b.params.w;
    let ends = min(1.0, along * (1.0 - along) * 9.0);
    let path = (jag(s * 0.9 + k) * 1.1 + jag(s * 2.9 + k * 1.7) * 0.5 + jag(s * 8.0 + k * 2.3) * 0.2) * ends;
    let d = abs(x - path);
    // A fork that leaves the trunk part-way and dies out.
    let root = 0.25 + 0.4 * fract(k * 0.137);
    let fk = clamp((along - root) / 0.35, 0.0, 1.0);
    let fd = abs(x - path - sign(jag(k)) * fk * 0.55 - jag(s * 5.0 + k) * 0.3 * fk);
    let fork = step(root, along) * (1.0 - fk);
    let flick = 0.65 + 0.35 * fract(k * 0.71);
    let core = exp(-d * d * 1400.0) + 0.6 * fork * exp(-fd * fd * 2200.0);
    let glow = exp(-d * 9.0) * 0.5 + exp(-d * d * 90.0) * 0.8 + fork * exp(-fd * fd * 160.0) * 0.4;
    return (b.core.rgb * core * 2.4 + b.mid.rgb * glow) * flick * smoothstep(1.0, 0.7, abs(x));
}

fn star_tip(i: i32) -> vec2<f32> {
    // One stroke: 0, 2, 4, 1, 3 round the five points, first one up.
    let a = 1.5707963 + f32((i * 2) % 5) * 1.2566371;
    return vec2<f32>(cos(a), sin(a)) * 0.74;
}

fn royal_star(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let p = vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0;
    let r = length(p);
    let drawn = clamp(b.params2.z, 0.0, 1.0) * 5.0;
    let charge = clamp(b.params2.w, 0.0, 1.0);
    var line = 0.0;
    var halo = 0.0;
    var run = 0.0;
    for (var i = 0; i < 5; i = i + 1) {
        let part = clamp(drawn - f32(i), 0.0, 1.0);
        if (part > 0.0) {
            let a = star_tip(i);
            let e = star_tip(i + 1) - a;
            let h = clamp(dot(p - a, e) / dot(e, e), 0.0, part);
            let d = length(p - a - e * h);
            line = line + exp(-d * d * 9000.0);
            halo = max(halo, exp(-d * 16.0));
            // Light racing along the stroke.
            let q = fract(h + f32(i) * 0.37 - t * 1.3);
            run = run + exp(-d * d * 2600.0) * pow(q, 9.0);
            // The pen's burning tip.
            if (part < 1.0) {
                let w = length(p - a - e * part);
                run = run + exp(-w * w * 500.0) * 2.0;
            }
        }
    }
    let whole = smoothstep(4.5, 5.0, drawn);
    // Rim of the shield: a fine double ring with turning tick marks.
    let ang = atan2(p.y, p.x);
    let tick = smoothstep(0.75, 0.95, cos((ang + t * 0.25) * 30.0));
    let rim = exp(-pow((r - 0.80) / 0.008, 2.0)) + exp(-pow((r - 0.86) / 0.005, 2.0)) * 0.6
        + tick * smoothstep(0.80, 0.815, r) * smoothstep(0.86, 0.845, r) * 0.5;
    let dir = p / max(r, 1e-3);
    let mist = fbm(dir * 2.0 + p * 2.5 + vec2<f32>(0.0, t * 0.5));
    let dome = smoothstep(0.82, 0.5, r) * (0.05 + 0.35 * charge * mist) + exp(-pow((r - 0.80) / 0.07, 2.0)) * (0.12 + 0.4 * charge * mist);
    let col = b.core.rgb * (line * (1.0 + charge) + run * 1.6)
        + b.mid.rgb * (halo * (0.5 + 0.8 * charge) + rim * whole * 0.7)
        + b.edge.rgb * dome * whole;
    return col * smoothstep(1.0, 0.88, r);
}

fn crystal(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let grow = clamp(b.params2.z, 0.0, 1.0);
    let crack = clamp(b.params2.w, 0.0, 1.0);
    let p = vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0;
    let r = length(p);
    var col = vec3<f32>(0.0);
    for (var i = 0; i < 9; i = i + 1) {
        let fi = f32(i);
        let rnd = hash(vec2<f32>(fi, seed));
        let a = fi * 0.6981317 + (rnd - 0.5) * 0.35;
        let dir = vec2<f32>(cos(a), sin(a));
        // Spikes shoot out one after another.
        let g = smoothstep(rnd * 0.45, rnd * 0.45 + 0.5, grow);
        let len = (0.42 + 0.42 * rnd) * g;
        let u = dot(p, dir) / max(len, 0.01);
        let v = p.x * dir.y - p.y * dir.x;
        let w = (0.05 + 0.07 * (1.0 - rnd)) * g;
        // A gem spar: widening, then cut to a point.
        let prof = w * (0.7 + 0.3 * clamp(u / 0.3, 0.0, 1.0)) * clamp((1.0 - u) / 0.3, 0.0, 1.0);
        let k = abs(v) / max(prof, 1e-4);
        let inside = step(0.0, u) * smoothstep(1.0, 0.93, k);
        // Two faces, one lit, with light sliding down them.
        let face = select(0.22, 0.6, v > 0.0);
        let slide = pow(0.5 + 0.5 * sin(u * 9.0 - t * 5.0 + fi * 2.1), 6.0);
        let ridge = exp(-k * k * 60.0) + smoothstep(0.80, 0.97, k) * inside;
        let fire = hue(fract(u * 0.6 + fi * 0.13 + t * 0.12));
        col = col + inside * (mix(b.edge.rgb, b.mid.rgb, u) * face * 1.1 + fire * (0.05 + 0.22 * slide)) + b.core.rgb * inside * ridge * 0.55;
        let tip = length(p - dir * len);
        col = col + b.core.rgb * exp(-tip * tip * 900.0) * g * (0.6 + 0.6 * sin(t * 9.0 + fi * 4.0));
    }
    // Cracks of white light just before it goes.
    let dirn = p / max(r, 1e-3);
    let vein = 1.0 - smoothstep(0.0, 0.035, abs(noise(dirn * 5.0 + p * 6.0 + vec2<f32>(seed, 0.0)) - 0.5));
    col = col + b.core.rgb * vein * crack * smoothstep(0.75, 0.1, r) * 1.6;
    col = col + (b.mid.rgb * 0.35 + b.core.rgb * crack * 0.5) * exp(-r * r * (34.0 - 16.0 * crack)) * grow;
    return col * smoothstep(1.0, 0.85, r);
}

fn phoenix(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let open = clamp(b.params2.z, 0.0, 1.0);
    let beat = sin(b.params2.w);
    var p = vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0;
    // Flames don't turn with the bird: the farther out, the more they still
    // point the old way, and the faster the turn the more ragged they get.
    let far = length(p);
    let lag = mix(b.params2.y, b.params.w, smoothstep(0.1, -0.45, p.y));
    let rag = fbm(p * 4.0 + vec2<f32>(seed, t * 4.0)) - 0.5;
    let th = lag * pow(far, 1.25) * (1.0 + 1.1 * rag);
    p = vec2<f32>(cos(th) * p.x + sin(th) * p.y, cos(th) * p.y - sin(th) * p.x);
    p = p + normalize(p + vec2<f32>(0.0001, 0.0)) * rag * min(abs(lag), 1.0) * far * 0.35;
    // The whole bird boils: the farther from its heart, the looser its shape.
    let loose = smoothstep(0.08, 0.75, far);
    let slow = vec2<f32>(
        fbm(p * 2.3 + vec2<f32>(seed, t * 1.3)),
        fbm(p * 2.3 + vec2<f32>(19.0 - seed, t * 1.6 + 7.0))) - 0.5;
    let fast = vec2<f32>(
        fbm(p * 6.0 + vec2<f32>(seed + 3.0, t * 3.4)),
        fbm(p * 6.0 + vec2<f32>(31.0 + seed, t * 3.9))) - 0.5;
    p = p + (slow * 0.44 + fast * 0.20) * loose;
    let q = vec2<f32>(abs(p.x), p.y);
    // Tongues of fire, drawn out along the way they flow: back and outward.
    let lick = fbm(vec2<f32>(p.x * 7.0 - p.y * 1.5 * sign(p.x) + seed, p.y * 2.4 + t * 3.4));
    let fine = fbm(vec2<f32>(p.x * 14.0 - seed, p.y * 6.0 + t * 6.0));
    // Wings: a bright front that rolls out to the tips a little after the
    // shoulders (each wing in its own time), with flame pouring off behind.
    let span = 0.15 + 0.80 * open;
    let u = q.x / span;
    let roll = sin(b.params2.w - u * 1.9 + sign(p.x) * 0.3);
    let spine = 0.10 + (0.46 + 0.22 * roll) * sin(min(u, 1.2) * 2.0) * open - 0.36 * u * u;
    let d = spine - p.y;
    let trail = 0.10 + 0.30 * open * (1.0 - 0.35 * u);
    let sheet = select(exp(-d / trail), exp(-pow(d / 0.085, 2.0)), d < 0.0);
    let fade = smoothstep(1.05, 0.35, u + (lick - 0.5) * 0.5);
    let wing = smoothstep(0.24, 0.85, sheet * fade * (0.05 + 1.9 * lick));
    // The front burns hottest, in broken patches.
    let front = exp(-pow(d / 0.10, 2.0)) * fade * smoothstep(0.25, 0.7, lick + 0.25 * fine);
    // Heart, head and one streaming tail that splits as it goes.
    let bx = (p.x + slow.x * 0.10) / (0.10 - 0.05 * p.y);
    let body = exp(-bx * bx) * smoothstep(-0.5, -0.05, p.y) * smoothstep(0.50, 0.28, p.y);
    let y = clamp((0.08 - p.y) / 0.98, 0.0, 1.0);
    let sway = sin(y * 5.0 - t * 4.6) * 0.10 * y;
    let tw = 0.07 + 0.20 * y;
    let plume = exp(-pow((p.x - sway) / tw, 2.0)) * step(0.001, y) * smoothstep(1.0, 0.35, y);
    let tail = smoothstep(0.14, 0.75, plume * (0.25 + 1.5 * lick) * (1.0 - 0.25 * y));
    let hot = wing * (0.25 + 1.0 * fine) + front * 0.75 + body + tail * (0.4 + 0.6 * fine);
    let col = b.edge.rgb * (wing + tail) * (0.12 + 0.75 * lick)
        + b.mid.rgb * hot * hot * 0.75
        + b.core.rgb * (body * 0.75 + pow(hot * 0.62, 4.0));
    let r = length(uv - vec2<f32>(0.5)) * 2.0;
    return (col + b.edge.rgb * exp(-r * r * 6.0) * 0.16) * smoothstep(1.0, 0.8, r);
}

// A ring of fire, lit anticlockwise from local +X. params2.z = its radius and
// params.w its thickness, as fractions of half the quad; params2.w = how much
// of the circle burns.
fn firewall(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let bw = b.params.w;
    let p = vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0;
    let r = length(p);
    let dir = p / max(r, 0.001);
    // Noise in units of the wall's thickness, streaming outward and round.
    let w = p / bw;
    let swirl = vec2<f32>(-dir.y, dir.x);
    let slow = fbm(w * 0.35 - dir * t * 0.9 - swirl * t * 0.5);
    let lick = fbm(w * 0.85 - dir * t * 2.6 + swirl * slow * 2.0);
    let fine = fbm(w * 2.2 - dir * t * 4.5);
    let d = (r - b.params2.z) / bw + (slow - 0.5) * 1.5 + (fine - 0.5) * 0.4;
    // A sharp inner face; tongues reach outward.
    let sheet = select(exp(-d / 1.15), exp(-pow(d / 0.5, 2.0)), d < 0.0);
    let body = smoothstep(0.2, 0.85, sheet * (0.12 + 1.8 * lick));
    let heart = exp(-pow(d / 0.42, 2.0)) * (0.45 + 0.8 * fine);
    var lit = 1.0;
    var fresh = 0.0;
    if (b.params2.w < 0.999) {
        let turn = 6.2831853;
        let a = atan2(p.y, p.x);
        let ahead = b.params2.w * turn - select(a, a + turn, a < 0.0);
        lit = smoothstep(0.0, 0.10, ahead);
        // The end lit first tapers off until the circle joins up.
        let a0 = select(a, a + turn, a < 0.0);
        lit = lit * mix(smoothstep(0.0, 0.35, a0), 1.0, pow(b.params2.w, 4.0));
        fresh = lit * exp(-max(ahead, 0.0) * 1.8);
    }
    let hot = body * (0.3 + 0.8 * fine) + heart * (0.8 + 0.5 * fresh);
    let col = b.edge.rgb * body * (0.2 + 0.8 * lick)
        + b.mid.rgb * hot * hot * 0.8
        + b.core.rgb * pow(hot * 0.62, 4.0)
        + b.edge.rgb * exp(-abs(d) * 0.75) * 0.14;
    return col * lit * smoothstep(1.0, 0.85, r);
}

// One whorl of `n` rounded petals: x how much petal, y how far along it.
fn whorl(d: f32, ang: f32, n: f32, reach: f32, turn: f32) -> vec2<f32> {
    let a = abs(cos((ang + turn) * n * 0.5));
    let rim = reach * (0.30 + 0.70 * pow(a, 0.75));
    let u = d / max(rim, 0.001);
    return vec2<f32>(smoothstep(1.0, 0.86, u) * smoothstep(0.02, 0.25, a), u);
}

fn bloom(uv: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let open = clamp(b.params2.z, 0.0, 1.0);
    let left = clamp(b.params2.w, 0.0, 1.0);
    var p = vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0;
    // Petals ripple and curl a little, never quite still.
    let sway = fbm(p * 2.2 + vec2<f32>(seed, t * 0.7)) - 0.5;
    p = p * (1.0 + sway * 0.22);
    let d = length(p);
    let ang = atan2(p.y, p.x) + sway * 0.35 + (1.0 - open) * 2.2 * d;
    let outer = whorl(d, ang, 6.0, 0.92 * open, 0.12 * sin(t * 1.1));
    let middle = whorl(d, ang, 6.0, 0.64 * open, 0.5236 - 0.10 * sin(t * 1.4));
    let inner = whorl(d, ang, 5.0, 0.36 * open, t * 0.25);
    // Fine veins, brighter rims, darker throats.
    let vein = 0.72 + 0.28 * sin(ang * 42.0 + sway * 9.0);
    var col = b.edge.rgb * outer.x * (0.16 + 0.62 * pow(outer.y, 3.0)) * vein
        + b.mid.rgb * outer.x * 0.16 * outer.y
        + b.mid.rgb * middle.x * (0.18 + 0.70 * pow(middle.y, 2.5)) * vein
        + mix(b.mid.rgb, b.core.rgb, 0.45) * inner.x * (0.25 + 0.65 * inner.y);
    // Heart of gold with dancing stamens.
    let st = pow(0.5 + 0.5 * cos(ang * 12.0 - t * 1.6), 14.0) * exp(-pow((d - 0.20 * open) / 0.035, 2.0));
    col = col + b.core.rgb * (exp(-d * d * 60.0) * 0.8 + st * 1.3);
    col = col + b.mid.rgb * exp(-d * d * 4.5) * 0.12;
    let gone = smoothstep(left * 1.3, left * 1.3 - 0.3, fbm(p * 5.0 + seed) + 0.0001);
    return col * mix(gone, 1.0, step(0.999, left)) * smoothstep(1.0, 0.9, length(uv - vec2<f32>(0.5)) * 2.0);
}

fn vine(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let s = along * b.params.w;
    // It writhes, but both ends stay put.
    let env = smoothstep(0.0, 0.25, along) * smoothstep(1.0, 0.75, along);
    let c = env * (sin(s * 1.7 - t * 2.1 + seed) * 0.34 + sin(s * 4.3 + t * 3.0 + seed * 2.3) * 0.12);
    let e = x - c;
    let r = mix(0.115, 0.05, along) * (1.0 + 0.12 * sin(s * 9.0));
    let tube = smoothstep(r, r * 0.55, abs(e));
    let shine = exp(-pow((e + r * 0.35) / (r * 0.35), 2.0));
    // Thorns, left and right in turn, hooked toward the tip.
    let cell = s / 0.30;
    let f = fract(cell);
    let side = select(-1.0, 1.0, fract(floor(cell) * 0.5) < 0.25);
    let out = e * side - r * 0.6;
    let len = 0.17 * smoothstep(0.02, 0.12, along) * smoothstep(1.0, 0.9, along);
    let half = 0.24 * clamp(1.0 - out / len, 0.0, 1.0);
    let thorn = smoothstep(half, half * 0.4, abs(f - 0.45 - out * 1.2)) * step(0.0, out) * step(out, len);
    // Leaves here and there.
    let lc = s / 0.95 + seed;
    let lside = select(-1.0, 1.0, fract(floor(lc) * 0.5) < 0.25);
    let q = vec2<f32>((fract(lc) - 0.5) * 0.95 - (e * lside - 0.2) * 0.5, e * lside - 0.2);
    let leaf = smoothstep(1.0, 0.75, length(q / vec2<f32>(0.085, 0.17))) * env;
    let rib = exp(-pow(q.x / 0.012, 2.0));
    // What it drinks runs home along it.
    let gulp = b.params2.z * exp(-pow((fract(s * 0.42 + t * 1.5) - 0.5) / 0.13, 2.0));
    var col = b.edge.rgb * (tube * 0.75 + leaf * (0.38 + 0.4 * rib) + exp(-pow(e / (r * 3.0), 2.0)) * 0.16)
        + b.core.rgb * (shine * tube * 0.55 + gulp * tube * 1.1)
        + b.mid.rgb * (thorn * (0.35 + 0.65 * clamp(out / len, 0.0, 1.0)) + gulp * exp(-pow(e / (r * 2.5), 2.0)) * 0.5);
    return col * smoothstep(1.0, 0.9, abs(x)) * smoothstep(0.0, 0.03, along);
}

fn fireball(q: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let over = b.params2.w;
    let r = length(q);
    // Boils outward: the noise is pulled in along the radius with time.
    let big = fbm(q * (1.9 + 0.5 * r) + vec2<f32>(seed, -t * 1.3));
    let small = fbm(q * 5.2 + vec2<f32>(-t * 1.1, seed * 1.7 - t * 2.0));
    let solid = 0.95 - r * 1.35 + (big - 0.5) * 1.25 + (small - 0.5) * 0.5 - over * 0.85;
    let body = smoothstep(0.0, 0.42, solid);
    let heart = smoothstep(0.35, 0.95, solid);
    let hot = body * (0.3 + 0.7 * small) + heart * 0.6;
    let col = b.edge.rgb * body * (0.35 + 0.7 * big) + b.mid.rgb * hot * hot * 1.1 + b.core.rgb * pow(hot * 0.72, 4.0);
    return col * smoothstep(1.0, 0.7, r);
}

fn spill(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let half = 0.50 + 0.32 * along;
    let soft = exp(-pow(abs(x) / half, 2.0) * 3.0) * smoothstep(1.0, 0.7, abs(x));
    let fade = pow(1.0 - along, 1.7) * smoothstep(0.0, 0.10, along);
    // Faint ripples, bowed, moving away from the door.
    let bow = along + 0.10 * x * x;
    let wave = pow(0.5 + 0.5 * sin(bow * 17.0 - t * 6.5 + b.params2.x), 3.0);
    return (b.edge.rgb * 0.5 + b.mid.rgb * (0.45 + 0.9 * wave)) * soft * fade;
}

fn spin(q: vec2<f32>, a: f32) -> vec2<f32> {
    return vec2<f32>(q.x * cos(a) - q.y * sin(a), q.x * sin(a) + q.y * cos(a));
}

// The Kitamura Variable's shots, nose up.
fn weapon(style: f32, q: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let core = b.core.rgb;
    let mid = b.mid.rgb;
    let edge = b.edge.rgb;
    let r = length(q);
    let halo = edge * exp(-r * r * 5.0) * 0.35 * smoothstep(1.0, 0.7, r);
    if (style < 20.5) {
        // Saw blade: eight swept teeth, a polished rim and a hub.
        let p = spin(q, -t * 22.0 + seed);
        let a = atan2(p.y, p.x) + r * 0.9;
        let tooth = fract(a * 8.0 / 6.28318);
        let rim = 0.50 + 0.24 * tooth * tooth;
        let body = smoothstep(rim, rim - 0.06, r) * smoothstep(0.11, 0.16, r);
        let line = exp(-pow((r - rim) / 0.05, 2.0));
        let ring = exp(-pow((r - 0.33) / 0.035, 2.0));
        let sheen = pow(0.5 + 0.5 * cos((atan2(q.y, q.x) - 0.8) * 2.0), 4.0);
        return halo + mid * body * (0.42 + 0.7 * sheen) + core * line * 0.75 + edge * ring * 0.9;
    }
    if (style < 21.5) {
        // Tornado from above: spiral arms wound tight round a dark eye.
        let a = atan2(q.y, q.x);
        let n = fbm(q * 3.0 + vec2<f32>(seed, -t * 1.4));
        let w = a * 3.0 + log(max(r, 0.03)) * 6.5 + t * 19.0 + n * 2.2;
        let arm = pow(0.5 + 0.5 * sin(w), 2.4);
        let fine = pow(0.5 + 0.5 * sin(w * 2.0 + 1.3 + r * 9.0), 3.0);
        let env = smoothstep(0.05, 0.24, r) * smoothstep(0.98, 0.35, r + (n - 0.5) * 0.25);
        return halo + (mid * (arm * 0.95 + 0.16) + core * fine * arm * 0.7 + edge * 0.35) * env;
    }
    if (style < 22.5) {
        // Bubble: a bright skin, thicker below, with two highlights.
        let skin = exp(-pow((r - 0.72) / 0.055, 2.0));
        let film = smoothstep(0.76, 0.2, abs(r - 0.6) + 0.16) * step(r, 0.76);
        let hue = 0.5 + 0.5 * sin(atan2(q.y, q.x) * 2.0 + r * 9.0 + t * 2.2 + seed);
        let hi = exp(-dot(q - vec2<f32>(-0.27, 0.33), q - vec2<f32>(-0.27, 0.33)) * 70.0);
        let lo = exp(-dot(q - vec2<f32>(0.30, -0.34), q - vec2<f32>(0.30, -0.34)) * 130.0);
        let fill = step(r, 0.76) * 0.10;
        return halo * 0.8 + mix(mid, core, hue * 0.6) * (skin * (0.8 + 0.4 * hue) + film * 0.16 + fill)
            + core * (hi * 1.1 + lo * 0.6);
    }
    if (style < 23.5) {
        // Boomerang: a spinning crescent.
        let p = spin(q, -t * 26.0 + seed);
        let o = length(p - vec2<f32>(0.0, -0.10)) - 0.66;
        let i = 0.60 - length(p - vec2<f32>(0.0, -0.36));
        let d = max(o, i);
        let body = smoothstep(0.02, -0.05, d);
        let line = exp(-pow(d / 0.045, 2.0)) * smoothstep(0.95, 0.75, r);
        let ghost = smoothstep(0.78, 0.6, r) * smoothstep(0.25, 0.55, r) * 0.16;
        return halo + mid * body * 0.95 + core * line * 0.8 + edge * ghost;
    }
    if (style < 24.5) {
        // Leaf: two arcs meeting in points, a midrib and side veins.
        let half = 0.40 * (1.0 - q.y * q.y / 0.74) * (1.0 + 0.25 * -q.y);
        let d = abs(q.x) - half;
        let body = smoothstep(0.03, -0.04, d) * step(abs(q.y), 0.86);
        let rim = exp(-pow(d / 0.045, 2.0)) * smoothstep(0.90, 0.78, abs(q.y));
        let rib = exp(-pow(q.x / 0.03, 2.0)) * body;
        let side = pow(0.5 + 0.5 * cos((q.y - abs(q.x) * 0.9) * 26.0), 10.0) * body;
        return halo + mid * body * (0.45 + 0.35 * (q.x + 0.5)) + core * (rim * 0.5 + rib * 0.55 + side * 0.22);
    }
    if (style < 25.5) {
        // Crash bomb: a drill-nosed capsule with a blinking lamp.
        let blink = b.params2.z;
        let y = clamp(q.y, -0.26, 0.22);
        let nose = smoothstep(0.18, 0.75, q.y);
        let d = length(vec2<f32>(q.x * (1.0 + 1.3 * nose), q.y - y)) - 0.34;
        let body = smoothstep(0.03, -0.04, d);
        let shade = 0.45 + 0.6 * pow(clamp(1.0 - abs(q.x + 0.10) * 2.4, 0.0, 1.0), 1.5);
        let band = smoothstep(0.07, 0.04, abs(q.y + 0.18)) * body;
        let groove = nose * (0.5 + 0.5 * sin(q.y * 38.0 + q.x * 9.0 - t * 20.0)) * body;
        let lamp = exp(-dot(q - vec2<f32>(0.0, 0.03), q - vec2<f32>(0.0, 0.03)) * 60.0);
        return halo * (0.5 + blink) + mid * body * shade * (1.0 - 0.45 * groove) + core * band * 0.55
            + core * lamp * (0.25 + 1.6 * blink) + edge * exp(-pow(d / 0.05, 2.0)) * 0.5;
    }
    if (style > 26.5) {
        // Throwing star: four hooked points, whirling, with a bright hub.
        let p = spin(q, -t * 15.0 + seed);
        let a = atan2(p.y, p.x) + r * 1.5;
        let c = pow(abs(cos(a * 2.0)), 3.0);
        let rim = 0.24 + 0.56 * c;
        let d = r - rim;
        let body = smoothstep(0.03, -0.05, d);
        let line = exp(-pow(d / 0.05, 2.0)) * smoothstep(0.92, 0.7, r);
        let hub = exp(-pow((r - 0.13) / 0.04, 2.0));
        let blur = smoothstep(0.86, 0.6, r) * smoothstep(0.2, 0.6, r) * 0.14;
        return halo * 1.6 + mid * body * (0.55 + 0.6 * (1.0 - r)) + core * (line * 0.8 + hub * 0.9) + edge * blur;
    }
    // Slowed space: a soft shell with rings sinking slowly inward.
    let n = fbm(q * 3.2 + vec2<f32>(t * 0.12, -t * 0.09));
    let rr = r + (n - 0.5) * 0.10;
    let wave = pow(0.5 + 0.5 * sin(rr * 26.0 + t * 1.6), 6.0);
    let shell = exp(-pow((rr - 0.86) / 0.07, 2.0));
    let env = smoothstep(0.98, 0.80, r);
    return (edge * (0.10 + 0.25 * r * r) + mid * wave * 0.16 * r + mid * shell * 0.45) * env;
}

fn portal(q: vec2<f32>) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let r = length(q);
    let dir = q / max(r, 0.001);
    // Fire running round the rim: noise on a circle, so it has no seam.
    let c1 = cos(t * 1.9);
    let s1 = sin(t * 1.9);
    let run = vec2<f32>(dir.x * c1 - dir.y * s1, dir.x * s1 + dir.y * c1);
    let n = fbm(run * 2.2 + vec2<f32>(seed, r * 3.0 - t * 0.7));
    let n2 = fbm(run * 5.5 + vec2<f32>(-seed, r * 6.0 + t * 1.3));
    let edge = 0.70 + 0.05 * (n - 0.5);
    let d = r - edge;
    let lick = max(d, 0.0) / (0.05 + 0.20 * n * n2);
    // The front (up) is a heavy lip, the back a thin line; the wall of the
    // short tunnel shows inside the front.
    let front = smoothstep(-0.75, 0.95, dir.y);
    let deep = 0.020 + 0.105 * front * front;
    let rim = exp(-pow(abs(min(d, 0.0)) / deep, 1.6)) * exp(-lick * 1.5) * (0.55 + 0.6 * front);
    let line = exp(-pow(abs(d) / (0.014 + 0.026 * front), 2.0)) * (0.5 + 0.6 * front);
    let halo = exp(-abs(d) * 9.0) * 0.35;
    // Faint spiral drawn into the middle.
    let a = atan2(q.y, q.x);
    let arm = pow(0.5 + 0.5 * sin(a * 3.0 + log(max(r, 0.02)) * 5.0 + t * 4.0), 3.0);
    let inner = arm * smoothstep(0.1, 0.66, r) * step(r, edge) * 0.22;
    let col = b.edge.rgb * (rim * 1.1 + halo) + b.mid.rgb * (rim * (0.5 + n2) + inner) + b.core.rgb * line * (0.45 + 0.8 * n);
    return col * (0.55 + 0.45 * b.params2.w) * smoothstep(1.0, 0.82, r);
}

fn gout(along: f32, x: f32) -> vec3<f32> {
    let t = b.params.x;
    let seed = b.params2.x;
    let front = b.params2.z;
    let over = b.params2.w;
    // Torn sideways, more the farther out.
    let tear = fbm(vec2<f32>(along * 3.5 - t * 3.0 + seed, x * 2.0)) - 0.5;
    let e = x + tear * 0.75 * along;
    let half = 0.07 + 0.74 * along;
    let off = abs(e) / half;
    // Clots of burning fuel racing outward in polar streaks.
    let fan = e / (along + 0.16);
    let big = fbm(vec2<f32>(fan * 2.6 + seed, along * 3.2 - t * 4.2));
    let small = fbm(vec2<f32>(fan * 7.5 - seed, along * 8.5 - t * 8.0));
    // Spatter: loose drops past the edge of the flame.
    let g = vec2<f32>(fan * 7.0 + seed * 3.0, along * 11.0 - t * 5.0);
    let cell = floor(g);
    let h = hash(cell + vec2<f32>(seed, 1.7));
    let at = fract(g) - vec2<f32>(0.3 + 0.4 * h, 0.3 + 0.4 * fract(h * 7.3));
    let drop = step(0.60, h) * smoothstep(0.24, 0.05, length(at)) * smoothstep(1.35, 0.9, off);
    let tip = front * (0.80 + 0.35 * big);
    let reach = smoothstep(tip, tip - 0.18, along);
    let solid = (1.0 - smoothstep(0.35, 1.15, off)) * 0.62 - along * 0.30 + 0.12;
    let eat = over * 0.95;
    // Nothing burns far outside the cone, however hot the noise.
    let inside = 1.0 - smoothstep(1.0, 1.55, off);
    let body = inside * smoothstep(0.42, 0.72, solid + big * 0.72 + (small - 0.5) * 0.55 - eat);
    let heart = inside * smoothstep(0.62, 1.0, solid + big * 0.55 + (small - 0.5) * 0.4 - eat - along * 0.35);
    let hot = body * (0.35 + 0.75 * small) + heart * 0.8;
    let col = b.edge.rgb * body * (0.35 + 0.7 * big)
        + b.mid.rgb * hot * hot * 0.95
        + b.core.rgb * pow(hot * 0.66, 4.0)
        + (b.mid.rgb * 0.9 + b.core.rgb * 0.5) * drop * (1.0 - over)
        + b.edge.rgb * exp(-off * off * 1.6) * 0.10 * (1.0 - over);
    return col * reach * smoothstep(1.0, 0.85, abs(x)) * smoothstep(1.0, 0.88, along) * smoothstep(0.0, 0.02, along);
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
    } else if (style > 19.5) {
        col = weapon(style, vec2<f32>(x, along * 2.0 - 1.0));
    } else if (style > 18.5) {
        col = spill(along, x);
    } else if (style > 17.5) {
        col = fireball(vec2<f32>(x, along * 2.0 - 1.0));
    } else if (style > 16.5) {
        col = portal(vec2<f32>(x, along * 2.0 - 1.0));
    } else if (style > 15.5) {
        col = gout(along, x);
    } else if (style > 14.5) {
        col = vine(along, x);
    } else if (style > 13.5) {
        col = bloom(in.uv);
    } else if (style > 12.5) {
        col = firewall(in.uv);
    } else if (style > 11.5) {
        col = phoenix(in.uv);
    } else if (style > 10.5) {
        col = crystal(in.uv);
    } else if (style > 9.5) {
        col = royal_star(in.uv);
    } else if (style > 8.5) {
        col = bolt(along, x);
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
