// Ice Age. Frost is anchored in screen UVs, the ray and prison in world space.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> beam: vec4<f32>;
@group(2) @binding(1) var<uniform> ice: vec4<f32>;
@group(2) @binding(2) var<uniform> params: vec4<f32>;

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.11369));
    let r = q + dot(q, q.yx + 19.19);
    return fract(r.x * r.y * 17.0);
}

// A tapering fern with opposing pairs of branches, repeated along each edge.
fn fern(uv: vec2<f32>, growth: f32) -> f32 {
    let id = floor(uv.x);
    let h = hash(vec2<f32>(id, 7.2));
    let y = uv.y / (0.5 + h);
    let x = abs(fract(uv.x) - 0.5 + (h - 0.5) * y * 0.55 + 0.024*sin(6.0*y+h*13.0));
    let width = max(0.0, 0.29 - 0.21*y);
    let rib = abs(fract(9.0*(y-x)) - 0.5);
    let stem = exp(-x*65.0);
    let leaf = exp(-rib*12.0) * (1.0-smoothstep(width*0.35, width+0.001, x));
    return (stem+leaf) * (1.0-smoothstep(1.1*growth,1.4*growth+0.01,y+x));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = params.x;
    let power = params.y;
    let uv = in.uv;
    let edge = min(uv, 1.0 - uv);
    let d = min(edge.x, edge.y);
    let p = in.world_position.xy;
    let cyan = vec3<f32>(0.2, 0.85, 1.0);
    let blue = vec3<f32>(0.12, 0.38, 0.95);
    let white = vec3<f32>(0.88, 1.0, 1.0);
    var light = vec3<f32>(0.0);
    if d < 0.26 {
        let fronds = fern(vec2<f32>(uv.x*24.0+floor(uv.y*2.0)*2.7,edge.y*9.5),power)
                   + fern(vec2<f32>(uv.y*17.0+floor(uv.x*2.0)*5.4,edge.x*11.0),power);
        let grit = hash(floor(uv*1100.0));
        let fade = 1.0-smoothstep(0.11,0.25,d);
        light += power * fade * (white*fronds*0.88 + (blue+cyan*grit*0.58) * exp(-d*24.0)*0.62);
    }
    let delta = p-beam.xy;
    let dir = beam.zw;
    let x = dot(delta,dir);
    let y = dot(delta,vec2<f32>(-dir.y,dir.x));
    if params.w < 2.5 && x >= 0.0 && x < params.z {
        let fade = smoothstep(0.0,32.0,x)*(1.0-smoothstep(params.z-40.0,params.z,x));
        if params.w < 1.5 {
            light += fade*cyan*exp(-abs(y)*0.42)*(0.6+0.4*sin(x*0.12-t*14.0));
        } else {
            let wave = sin(x*0.042-t*18.0)*16.0;
            let a = abs(y);
            let filament = exp(-abs(a-abs(wave))*0.32);
            let f = fract(x*0.008-t*2.6);
            let ripple = exp(-abs(f-0.5)*24.0);
            light += fade*(blue*exp(-a/46.0)+cyan*(filament + exp(-a/17.0))
                    + white*(1.6*exp(-a/6.0)+ripple*exp(-a/30.0)));
        }
    }
    if params.w < 2.5 {
        let r = length(delta);
        light += cyan*exp(-abs(r-40.0-4.0*sin(t*21.0))/6.0)*0.85 + blue*exp(-r/55.0);
    }
    if ice.w >= -1.0 && ice.w < 0.5 {
        let q = p-ice.xy;
        let r = length(q);
        let theta = atan2(q.y,q.x+0.00001);
        let k = theta*0.95492966;
        if ice.w < 0.0 {
            // Six facets with a bright rim, splintering as the pilot fires.
            let rad = r*cos((fract(k)-0.5)*1.047198);
            let rim = exp(-abs(rad-61.0)/4.0);
            let facet = abs(fract(k)-0.5);
            let spike = 1.0-smoothstep(0.0,0.16,facet);
            let shard = exp(-abs(r-62.0-21.0*spike)/3.0);
            let seam = abs(fract(k*2.0+0.1*sin(r*0.31)+0.05*sin(r*0.8))-0.5);
            let crack = exp(-seam*22.0)*smoothstep(0.0,6.0,rad-60.0*(1.0-ice.z));
            let mask = 1.0-smoothstep(59.0,62.0,rad);
            light += white*(rim+crack*mask) + cyan*shard +
                (blue+cyan*facet)*mask*(0.06+0.67*rad/62.0) + blue*exp(-abs(r-66.0)/17.0);
        } else {
            let u = ice.w*2.0;
            let ring = 60.0+200.0*u;
            let ray = floor(k*8.0);
            let speed = hash(vec2<f32>(ray,2.0));
            let chip = abs(fract(k*8.0)-0.5)*r;
            let trail = abs(r-52.0-u*(70.0+speed*240.0));
            light += (1.0-u)*(cyan*exp(-abs(r-ring)/7.0) +
                white*exp(-chip*0.12-trail/19.0)*2.5 + blue*exp(-r/100.0)*2.0);
        }
    }
    let alpha = clamp(max(light.r,max(light.g,light.b)),0.0,1.0);
    return vec4<f32>(light/max(0.001,alpha),alpha);
}
