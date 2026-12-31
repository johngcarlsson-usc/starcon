#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct CutView {
    line: vec4<f32>,
    viewport: vec4<f32>,
    screen: vec4<f32>,
    timing: vec4<f32>,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var<uniform> fx: CutView;

fn hash(i: f32) -> f32 {
    let v = fract(i * 0.1031);
    return fract(v * (v + 33.33) * (v + v));
}
fn jag(x: f32) -> f32 {
    return mix(hash(floor(x)), hash(floor(x) + 1.), fract(x));
}
fn light(distance: f32, width: f32) -> f32 {
    let u = distance / width;
    return 1. / (1. + u * u);
}

@fragment
fn fragment(input: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = fx.screen.xy;
    let p = input.uv * size;
    let lo = fx.viewport.xy;
    let hi = fx.viewport.zw;
    if any(p < lo) || any(p >= hi) {
        return textureSampleLevel(scene, scene_sampler, input.uv, 0.);
    }
    let axis = fx.line.zw;
    let normal = vec2(-axis.y, axis.x);
    let d = dot(p - fx.line.xy, normal);
    let x = dot(p - fx.line.xy, axis);
    let side = sign(d);
    let t = fx.timing.x;
    let u = fx.timing.y;
    let impact = fx.timing.z;
    let fade = 1. - smoothstep(0.65, 1., u);
    let split = impact * smoothstep(0., 0.18, u) * (1. - smoothstep(0.56, 0.94, u));
    let scale = fx.screen.w;
    let hair = max(0.7, scale / 900.);
    let gap = scale * 0.048 * split;
    // Slide the two camera images past each other, leaving a slit between them.
    let q = p - side * (normal * gap + axis * split * scale * 0.078);
    let margin = min(q - lo, hi - q);
    let sample_uv = clamp(q, lo + 0.5, hi - 0.5) / size;
    let tex = textureSampleLevel(scene, scene_sampler, sample_uv, 0.);
    let gray = dot(tex.rgb, vec3(0.26, 0.64, 0.10));
    let wash = smoothstep(0., 0.23, t) * (1. - smoothstep(0.36, 0.98, u));
    var color = mix(tex.rgb, vec3(0.91,0.96,1.08) * gray * 1.23, wash);
    color *= smoothstep(-0.1, 3., min(margin.x,margin.y));
    let blood = vec3(1.,0.012,0.044);
    let fire = vec3(1.,0.39,0.17);
    let white = vec3(1.,0.9,0.81);
    let a = abs(d);
    let edge = a - gap;
    if impact == 0. {
        // The two quieter lines mark the exact damage limits.
        let w = fx.screen.z;
        let glint = x - (t * 2.5 - 1.) * length(hi - lo);
        color += blood * (0.085 * (1. - smoothstep(w-1., w+1., a))
            + 0.27 * light(a - w, 0.65 * hair)
            + light(a, hair) * 1.5 + light(a, 7. * hair) * (0.17 + 0.43*t*t));
        color += white * (light(a, hair*0.45)*t*t + light(glint,54.)*light(a,2.)
            + light(glint,1.2)*light(a,18.));
    } else {
        let seed = x / hair + side * 172.;
        let serration = jag(seed/43.)*5. + jag(seed/9.)*2. + jag(seed/2.4);
        let rim = edge - split * hair * serration;
        if rim < 0. {
            color = vec3(0.005,0.001,0.01);
            // Filaments in the void shear in opposite directions.
            let flow = seed + side * u * 370.;
            let vein = (jag(flow/73.)-0.5)*0.91 + (jag(flow/12.)-0.5)*0.25;
            color += blood * (0.7 * light(d-gap*vein, hair) + 0.25*light(d, gap*0.43+hair));
        }
        let heat = light(rim, hair*2.1);
        color += blood * (0.65*light(rim, hair*21.) + 1.3*light(rim, hair*6.));
        color += fire * heat * 2. + white * light(rim,hair*0.91);
        // Scattered, tapering sparks thrown off each lip of the cut.
        let cell = floor(seed/31.);
        let life = fract(u*1.73 + hash(cell));
        let arc = life * scale * (0.04 + 0.21*hash(cell+17.));
        let dx = fract(seed/31.)*31. - 15.5;
        let dy = (edge - arc)/hair;
        let spark = light(dx - side*dy*0.43, 0.95)*light(dy, 3.+8.*life);
        color += (blood + fire)*spark*split*(1.-life)*3.;
        color += white * 0.86 * (1.-smoothstep(0.,0.12,u));
    }
    return vec4(mix(tex.rgb, color, fade), tex.a);
}
