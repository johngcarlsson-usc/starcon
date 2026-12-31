// Blast light on a sprite (fxlab): the sprite's own texture, tinted by
// the light, brightest on the side facing it, with a hot rim on edges
// that face the light. Added on top of the normal sprite.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct Lit {
    light: vec4<f32>,
    // xy: unit direction toward the light in sprite space (+y up);
    // z: how directional the light is (0 = flat wash).
    dir: vec4<f32>,
};
@group(2) @binding(0) var<uniform> l: Lit;
@group(2) @binding(1) var tex: texture_2d<f32>;
@group(2) @binding(2) var samp: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    let dims = vec2<f32>(textureDimensions(tex));
    let toward = l.dir.xy;
    let step = vec2<f32>(toward.x, -toward.y) * 3.0 / dims;
    let a_off = textureSample(tex, samp, in.uv + step).a;
    let rim = clamp(c.a - a_off, 0.0, 1.0);
    let p = vec2<f32>(in.uv.x - 0.5, 0.5 - in.uv.y);
    let n = p / max(length(p), 0.001);
    let facing = dot(n, toward);
    let side = mix(1.0, clamp(0.45 + facing * 0.75, 0.08, 1.2), l.dir.z);
    let lum = dot(c.rgb, vec3<f32>(0.3, 0.59, 0.11));
    let body = mix(c.rgb, vec3<f32>(lum), 0.4) * side * 1.3;
    let col = (body + vec3<f32>(rim * 2.2 * l.dir.z)) * l.light.rgb * c.a;
    return vec4<f32>(col, 0.0);
}
