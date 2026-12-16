// CRT breakdown. Rolling interference is screen-locked. The glassy
// wavefront and plasma filaments use the emitting ship's world position.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> origin: vec4<f32>;
@group(2) @binding(1) var<uniform> timing: vec4<f32>;

fn noise(p: vec2<f32>) -> f32 {
    let a = fract(p * vec2<f32>(0.1031, 0.11369));
    let b = a + dot(a, a.yx + 19.19);
    return fract(b.x * b.y * 17.0);
}
fn glow(d: f32, w: f32) -> f32 {
    return exp(-abs(d) / w);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = timing.x;
    let gain = timing.y;
    let uv = in.uv;
    let px = in.position.xy;
    let red = vec3<f32>(1.0, 0.04, 0.24);
    let cyan = vec3<f32>(0.01, 0.91, 1.0);
    let violet = vec3<f32>(0.37, 0.12, 1.0);
    let hot = vec3<f32>(0.85, 1.0, 1.0);
    let field = floor(t * 24.0);
    let row = floor(px.y / 2.0);
    let snow = noise(floor(px * vec2<f32>(0.48,1.0)) + field);
    let roll = fract(uv.y - t * 0.78 + 0.32) - 0.5;
    let scan = 0.5 + 0.5*cos(px.y*1.5707963);
    let tear = pow(noise(vec2<f32>(row,field)), 18.0);
    let edge = pow(length(uv-0.5)*1.41, 3.0);
    let static_band = glow(roll,0.042) * (0.12+snow*0.7);
    let rgb = mix(cyan,red,noise(vec2<f32>(row,field+14.0)));
    var light = gain * (rgb * tear * snow * (0.24+edge)
        + violet * edge * 0.48 + hot * snow * snow * 0.075
        + cyan * static_band + red * glow(roll+0.016,0.004)*snow*0.55);
    let q = in.world_position.xy-origin.xy;
    let r = length(q);
    let a = atan2(q.y,q.x+0.00001);
    let start = max(0.0,t);
    let radius = select(42.0 + start*965.0, 52.0-t*225.0, t<0.0);
    let d = r-radius;
    let amp = select(1.0-smoothstep(0.38,1.12,start),gain,t<0.0);
    let split = 5.0 + 6.0*gain;
    let corona = sin(a*13.0 + t*17.0) + 0.56*sin(a*29.0 - t*31.0)
               + 0.27*sin(a*71.0 + t*51.0) + 0.12*sin(a*119.0 - t*53.0);
    let wave = d - (7.0+gain*10.0)*corona;
    light += amp*(cyan*glow(d-split,4.0) + red*glow(d+split,3.2)
        + hot*glow(d,1.8)*1.7 + violet*glow(d,38.0)*0.7
        + cyan*glow(wave,2.5) + hot*glow(wave,0.95)
        + violet*glow(r-radius*0.78,2.0)*0.8);
    // Cathode flare and charged particles following the shock front.
    let spokes = pow(abs(sin(a*44.0+sin(a*11.0)*4.0)),18.0);
    light += amp * (hot*spokes*glow(wave,36.0)*0.72 + cyan*glow(r-37.0,6.0));
    let flash = exp(-abs(t)*8.0);
    light += flash*(hot*glow(q.y,6.0)*glow(q.x,320.0) + cyan*glow(r,135.0));
    // Keep the countdown readable as the expanding front crosses it.
    let caption = length((uv - vec2<f32>(0.5,0.90)) * vec2<f32>(2.6,12.0));
    light *= 0.16 + 0.84*smoothstep(0.55,1.15,caption);
    let dark = gain * (0.16*scan + 0.15*edge + 0.08*timing.z);
    let alpha = clamp(dark+max(light.r,max(light.g,light.b)),0.0,1.0);
    return vec4<f32>(light / max(0.001,alpha),alpha);
}
