// Shockwave ring: a thin bright annulus that thins and fades as the
// particle (scaled up by its scale curve) ages. Colour from the palette.
#import bevy_enoki::particle_vertex_out::{ VertexOutput }

struct Palette {
    deep: vec4<f32>,
    mid: vec4<f32>,
    hot: vec4<f32>,
    core: vec4<f32>,
};

@group(1) @binding(0) var<uniform> pal: Palette;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = in.lifetime_frac;
    let r = length(in.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let w = mix(0.16, 0.04, t);
    let ring = exp(-pow((r - 0.86) / w, 2.0));
    let inner = smoothstep(0.86, 0.2, r) * 0.12 * (1.0 - t);
    let col = mix(pal.hot.rgb, pal.core.rgb, ring * (1.0 - t));
    let a = (ring * 0.85 + inner) * (1.0 - t) * (1.0 - t) * in.color.a;
    return vec4<f32>(col, clamp(a, 0.0, 1.0));
}
