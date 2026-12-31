// Additive glow (fxlab). Disc: soft radial falloff with exponent
// params.x. Ring: params.y > 0 is the ring thickness (in radius units),
// a gaussian band just inside the edge. params.z adds a noisy flicker
// to the band. Output is premultiplied and added to the frame.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Glow {
    color: vec4<f32>,
    params: vec4<f32>,
};
@group(2) @binding(0) var<uniform> g: Glow;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv - vec2<f32>(0.5, 0.5);
    let d = length(p) * 2.0;
    var a: f32;
    if (g.params.y > 0.0) {
        let w = g.params.y;
        let ang = atan2(p.y, p.x);
        let wob = 1.0 + g.params.z * (hash(vec2<f32>(floor(ang * 18.0), g.params.w)) - 0.5);
        let x = (d - (1.0 - w)) / (w * 0.5);
        a = exp(-x * x) * wob;
    } else {
        a = pow(clamp(1.0 - d, 0.0, 1.0), g.params.x);
    }
    // Always reach zero before the quad's edge (a gaussian ring never
    // does on its own, which showed the quad as a faint square).
    a = a * (1.0 - smoothstep(0.9, 1.0, d));
    return vec4<f32>(g.color.rgb * g.color.a * a, 0.0);
}
