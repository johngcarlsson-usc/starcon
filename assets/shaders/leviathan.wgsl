// The Deep's sea monster: one 8x4 flipbook sheet, blending two frames.
// frames = first frame, second frame, blend, opacity.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> frames: vec4<f32>;
@group(2) @binding(1) var sheet: texture_2d<f32>;
@group(2) @binding(2) var sheet_sampler: sampler;

fn cell(uv: vec2<f32>, n: f32) -> vec4<f32> {
    let at = vec2<f32>(n % 8.0, floor(n / 8.0));
    let c = textureSampleLevel(sheet, sheet_sampler, (at + clamp(uv, vec2<f32>(0.002), vec2<f32>(0.998))) / vec2<f32>(8.0, 4.0), 0.0);
    return vec4<f32>(c.rgb * c.a, c.a);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = mix(cell(in.uv, frames.x), cell(in.uv, frames.y), frames.z);
    return vec4<f32>(c.rgb / max(c.a, 0.001), c.a * frames.w);
}
