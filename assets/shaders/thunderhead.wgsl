// Thunderhead. A rolling anvil cloud, ionized missile noses and return
// strokes. Distances are in world units so the glow follows camera zoom.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> ends: vec4<f32>;
@group(2) @binding(1) var<uniform> params: vec4<f32>;

const ice = vec3<f32>(0.35,0.87,1.0);
const blue = vec3<f32>(0.055,0.22,1.0);
const lilac = vec3<f32>(0.58,0.19,1.0);
const gold = vec3<f32>(1.0,0.46,0.055);

fn hash(p: vec2<f32>) -> f32 {
    let v = fract(p * vec2<f32>(0.1031,0.11369));
    let b = v + dot(v,v.yx+19.19);
    return fract(b.x*b.y*17.0);
}
fn fog(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f*f*(3.0-2.0*f);
    return mix(mix(hash(i),hash(i+vec2<f32>(1,0)),u.x),
               mix(hash(i+vec2<f32>(0,1)),hash(i+1.0),u.x),u.y);
}
fn billow(p: vec2<f32>) -> f32 {
    let turn = mat2x2<f32>(1.68,1.35,-1.35,1.68);
    var q = p;
    var v = 0.0;
    var w = 0.52;
    for(var i=0;i<5;i++){
        v += w*abs(2.0*fog(q)-1.0);
        q = turn*q+7.2;
        w *= 0.52;
    }
    return v;
}
fn glow(d:f32,w:f32) -> f32 {
    return exp(-abs(d)/w);
}
// Blend a luminous contribution over a translucent cloud.
fn emit(light:vec3<f32>,opacity:f32) -> vec4<f32> {
    let a = min(1.0,max(opacity,max(max(light.x,light.y),light.z)*0.79));
    return vec4<f32>(light/max(a,0.001),a);
}
fn kink(x:f32, seed:f32) -> f32 {
    let a = hash(vec2<f32>(floor(x),seed));
    let b = hash(vec2<f32>(floor(x)+1.0,seed));
    return mix(a,b,fract(x))-0.5;
}
fn fork(x:f32, seed:f32) -> f32 {
    return kink(x*0.037,seed)*39.0+kink(x*0.12,seed+5.0)*15.0+kink(x*0.38,seed+1.0)*6.0;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = params.y;
    let p = in.world_position.xy-ends.xy;
    let r = length(p);
    let a = atan2(p.y,p.x+0.0001);
    let life = params.z;
    if params.x < 0.5 {
        let collapse = ends.w;
        let gain = life * (1.0-collapse);
        let wave = min(1.0,params.w);
        let flutter = 0.55+0.2*sin(t*9.0)+0.25*sin(t*17.0);
        let uv = in.uv-0.5;
        let edge = smoothstep(0.26,0.70,length(uv));
        let rain = vec2<f32>(p.x*0.26+p.y*0.061,p.y*0.011+t*10.0);
        let streak = pow(hash(floor(rain)),22.0)*(1.0-abs(fract(rain.x)*2.0-1.0))
            *sin(fract(rain.y)*3.14159);
        var light = (blue*0.036+ice*streak*0.31)*(edge+0.14);
        var opacity = 0.10+0.48*edge;
        let extent = mix(0.49,1.0,smoothstep(0.0,0.5,t));
        let d = length(p/vec2<f32>(246.0,102.0))/extent;
        if d<1.7 {
            // Curl three banks of cloud around a bright, hollow eye.
            let q = p*vec2<f32>(0.010,0.016);
            let drift = vec2<f32>(t*0.38,t*0.12);
            let curl = fog(q-drift);
            let body = billow(q+drift+curl*1.6);
            let vapor = billow(q*1.58-drift+body);
            let density = d+0.88*(body-0.37)+0.28*(vapor-0.4);
            let clouds = 1.0-smoothstep(0.68,1.17,density);
            let rim = glow(density-0.96,0.085);
            let lit = glow(r,106.0)*(0.56+wave*0.92+flutter*0.48);
            light += clouds*(vec3<f32>(0.028,0.016,0.092)
                + lilac*body*body*0.69 + blue*lit*(0.23+vapor)
                + ice*lit*pow(vapor,2.55)*2.7) + rim*(lilac+ice*lit)*0.26;
            opacity = max(opacity,clouds*0.79);
            let w = abs(p.y-12.0*sin(p.x*0.041+t*3.0)-fork(p.x,floor(t*7.0)));
            light += (ice*glow(w,0.86)+blue*glow(w,6.0))*clouds*(0.35+flutter+wave);
        }
        let spin = a+t*2.1;
        let radius = 24.0+2.0*sin(spin*5.0)+1.4*sin(a*9.0-t*9.0);
        let plasma = glow(r-radius,1.4)+0.52*glow(r-radius,7.0);
        let arc = fract(spin*0.477465+3.0);
        let segment = floor(fract(spin*0.159155)*3.0);
        let pip = select(0.0,1.0,segment<ends.z && arc>0.06 && arc<0.94);
        // Clear a dark collar around the core to keep its three HP arcs legible.
        let collar = 1.0-smoothstep(37.0,53.0,r);
        light *= 1.0-0.97*collar;
        opacity = max(opacity,collar);
        light += vec3<f32>(1.0,0.31,0.02)*(glow(r,15.0)*1.85+plasma)
            + gold*glow(r-35.0,1.38)*pip*1.42
            + vec3<f32>(1.0,0.78,0.28)*glow(r,7.5);
        light += ice*glow(r-260.0*collapse,5.0)*collapse*4.0;
        return emit(light*gain,opacity*gain);
    }
    if params.x<1.5 {
        let ring = 8.0+life*19.0+0.65*sin(a*7.0-t*16.0);
        let charge = mix(ice,gold,life);
        return emit((glow(r-ring,1.2)*charge+glow(r,10.0)*blue*0.87
            +glow(r,4.5)*charge)*(1.0-smoothstep(43.0,58.0,r)),0.0);
    }

    let delta = ends.zw-ends.xy;
    let span = max(1.0,length(delta));
    let axis = delta/span;
    let x = dot(p,axis);
    let y = dot(p,vec2<f32>(-axis.y,axis.x));
    let u = clamp(x/span,0.0,1.0);
    let seed = floor(life*5.0)+params.w*9.0;
    let path = fork(x,seed)+kink(x*0.012,seed+3.0)*42.0;
    let dist = abs(y-path*min(1.0,min(u,1.0-u)*9.0));
    let power = (1.0-life)*(0.8+0.2*cos(life*27.0));
    let gate = smoothstep(-3.0,2.0,x)*(1.0-smoothstep(span,span+3.0,x));
    var light = (vec3<f32>(1.55)*glow(dist,2.1)+ice*glow(dist,6.0)
        +blue*glow(dist,24.0)+lilac*0.27*glow(dist,42.0))*gate;
    for(var i=0;i<5;i++){
        let k = f32(i);
        let root = (0.14+0.15*k)*span;
        let along = x-root;
        let side = select(-1.0,1.0,i%2==0);
        let base = fork(root,seed)+kink(root*0.012,seed+3.0)*42.0;
        let branch = base+side*along*0.78+fork(along,seed+k+17.0)*smoothstep(0.0,16.0,along);
        let taper = smoothstep(0.0,3.0,along)*(1.0-smoothstep(20.0,102.0,along));
        light += (ice*glow(y-branch,1.2)+blue*glow(y-branch,5.2))*taper;
    }
    let impact = p-delta;
    let reach = length(impact);
    let theta = atan2(impact.y,impact.x+0.0001);
    let ray = pow(abs(cos(theta*13.0+sin(theta*8.0))),12.0);
    light += (ice*glow(reach-112.0*sqrt(life),2.5)+gold*glow(reach,33.0)
        +vec3<f32>(1.0)*glow(reach,13.0)*2.2+ice*ray*glow(reach,49.0))
        *(1.0-smoothstep(132.0,165.0,reach));
    return emit(light*power,0.0);
}
