// Zoq-Fot-Pik hyper combo tongue: a long fleshy tube from the Stinger's
// mouth (uv.y = 1) to a round sticky tip (uv.y = 0), wiggling as it
// lashes, with a wet highlight and slow peristalsis. Alpha-blended flesh,
// not a glow.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Tongue {
    // x time, y length / width, z wiggle amount, w alpha
    params: vec4<f32>,
};
@group(2) @binding(0) var<uniform> tg: Tongue;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = tg.params.x;
    let len = max(tg.params.y, 0.6);
    // Work in quad-width units: x across -0.5..0.5, s along 0..len.
    let s = (1.0 - in.uv.y) * len;
    let along = s / len;
    let wig = sin(along * 3.14159) * tg.params.z * sin(t * 24.0 + s * 0.9) * 0.12;
    let x = in.uv.x - 0.5 - wig;
    // Tube: thick at the mouth, thinner toward the tip, with slow bulges
    // travelling along it.
    let r = mix(0.24, 0.17, along) * (1.0 + 0.1 * sin(s * 2.2 - t * 10.0));
    let tip = len - 0.5;
    let tube_d = select(length(vec2<f32>(x, s - tip)), abs(x), s < tip) - r;
    let knob_d = length(vec2<f32>(x, s - tip)) - 0.46;
    let d = min(tube_d, knob_d);
    let a = smoothstep(0.03, -0.02, d) * tg.params.w;
    if (a <= 0.001) {
        discard;
    }
    let on_knob = knob_d < tube_d;
    let rr = select(r, 0.46, on_knob);
    // Fake roundness from the distance to the centre line / knob centre.
    let q = select(abs(x) / rr, length(vec2<f32>(x, s - tip)) / 0.46, on_knob);
    let round = sqrt(clamp(1.0 - q * q, 0.0, 1.0));
    let flesh = vec3<f32>(0.78, 0.22, 0.32);
    let dark = vec3<f32>(0.32, 0.04, 0.1);
    var col = mix(dark, flesh, 0.35 + 0.65 * round);
    // Wet highlight running down one side.
    let hx = select(x / rr, (x + 0.12) / 0.46, on_knob);
    col = col + vec3<f32>(1.0, 0.75, 0.8) * pow(max(0.0, 1.0 - abs(hx + 0.35) * 4.0), 3.0) * 0.55;
    // Sticky tip: paler, with glistening bumps.
    if (on_knob) {
        let cell = floor(vec2<f32>(x, s) * 14.0);
        let bump = step(0.72, hash(cell)) * round;
        col = mix(col, vec3<f32>(0.95, 0.55, 0.62), 0.35) + vec3<f32>(0.6, 0.5, 0.5) * bump * 0.5;
    }
    return vec4<f32>(col, a);
}
