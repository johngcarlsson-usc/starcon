// Liquid Metal. Coordinates are world units relative to the locked target.
// Project the fragment onto the same rounded segments used by the sim.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> frame: vec4<f32>;
@group(2) @binding(1) var<uniform> source: vec4<f32>;
struct Stream { lines: array<vec4<f32>,32>, }
@group(2) @binding(2) var<uniform> stream: Stream;

fn hash(i:f32)->f32 {return fract(sin(i*41.79+1.4)*1597.3);}
fn bell(d:f32)->f32 {return exp(-d*d);}
fn along(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>)->vec2<f32>{
    let v=b-a;
    return p-a-v*clamp(dot(p-a,v)/max(0.0001,dot(v,v)),0.,1.);
}

// A reflected blue sky, black horizon, warm low sun and two long softboxes.
// The ribbons of light bend with the normal, rather than being painted on.
fn silver(n:vec3<f32>,t:f32)->vec3<f32>{
    let r=reflect(vec3<f32>(0.,0.,-1.),n);
    let y=r.y+0.19*r.x+0.14*sin(3.*r.x+t+2.*r.z);
    let white=vec3<f32>(1.,1.,1.);
    let ice=vec3<f32>(0.40,0.84,1.);
    var c=mix(vec3<f32>(0.018,0.028,0.072),vec3<f32>(0.32,0.53,0.83),smoothstep(0.,0.68,y));
    c+=vec3<f32>(0.67,0.62,0.57)*smoothstep(0.15,0.95,-y);
    c+=vec3<f32>(0.94,0.63,0.33)*bell((y+0.39)*13.)*(0.42+0.42*r.x);
    c+=white*(0.97*bell((y-0.21)*8.)+0.76*bell((y+0.77)*15.));
    c+=ice*(0.8*bell((y+0.12)*31.)+0.43*bell((y-0.7)*6.));
    let strip=r.x-0.38*r.y+0.21*cos(1.9*t+r.z*5.);
    c+=white*(1.28*bell((strip+0.57)*14.)+0.64*bell((strip-0.78)*25.));
    c+=ice*pow(1.-n.z,3.)*1.6;
    return c;
}

@fragment
fn fragment(in:VertexOutput)->@location(0) vec4<f32>{
    let p=in.world_position.xy-frame.xy;
    let t=frame.z+frame.w*0.5;
    let burst=frame.w;
    let size=source.z;
    let fade=(1.-smoothstep(0.44,1.,burst))*smoothstep(0.,0.095,t);
    var q=vec2<f32>(100000.);
    var best=1e12;
    var sum=vec2<f32>(0.);
    var weight=0.;
    for(var i=0;i<32;i++){
        let s=stream.lines[i];
        let v=along(p,s.xy,s.zw);
        let d=dot(v,v);
        // Blend the light normals of neighbouring capsules without
        // inflating their silhouette. Distant or cut segments weigh zero.
        let b=max(0.,1.-d/1444.);
        let f=b*b*b*b;
        sum+=v*f;
        weight+=f;
        if d<best { q=v;best=d; }
    }
    if weight>0.0001 {
        q=mix(q,sum/weight,0.86);
        q*=sqrt(best/max(0.0001,dot(q,q)));
    }
    // Advect folds downstream. Width waves lag the faster surface ripples.
    let a=atan2(p.y+0.001,p.x);
    let u=a*7.-t*11.+0.026*length(p);
    let w=sin(u+0.7*sin(3.*a+4.*t));
    let z=sin(13.*a-17.*t+0.046*length(p)+w);
    let fillet=smoothstep(0.,0.19,t)*(1.-smoothstep(0.,0.66,burst));
    var radius=max(0.01,size*(1.+0.19*w+0.095*z)*fillet);
    var dist=length(q)-radius;
    // A short-lived filament pulls away from the molten hull.
    let jet=along(p,source.xy,stream.lines[16].xy);
    let feed=1.-smoothstep(0.11,0.42,t);
    if feed>0. && stream.lines[16].x<99999. && length(jet)-feed*11.<dist {
        q=jet;radius=feed*11.;dist=length(q)-radius;
    }
    let hull=p-source.xy;
    let core=(35.+3.*sin(t*17.+3.*atan2(hull.y+0.001,hull.x)))*(1.-smoothstep(0.16,0.95,burst));
    if length(hull)-core<dist {q=hull;radius=core;dist=length(q)-core;}
    // Two trains of satellite droplets. Each samples a neighbouring
    // segment and follows it as the spiral contracts or bursts apart.
    let bodyGlow=0.27*exp(-abs(dist)*0.061);
    var beadGlow=0.;
    let base=fract((a+3.141593)/6.2831853)*44.;
    for(var j=-1;j<=1;j++){
        let id=(floor(base)+f32(j)+44.)%44.;
        let seed=hash(id);
        let phase=fract(t*0.94+seed*3.);
        let theta=(id+0.5+0.31*sin(t*4.+id))*0.1427997-3.141593;
        let dir=vec2<f32>(cos(theta),sin(theta));
        let arm=atan2(source.y+0.001,source.x);
        let delta=atan2(sin(theta-arm),cos(theta-arm));
        let span=max(0.001,min(1.,frame.z*64./44.));
        let k=clamp((delta/(span*5.05)+0.5)*32.,0.,31.999);
        let segment=stream.lines[i32(k)];
        if abs(delta)<span*2.525 && segment.x<99999.{
            let side=select(-1.,1.,hash(id+61.)>0.38);
            let drift=side*(15.+phase*(29.+39.*seed));
            let offset=length(mix(segment.xy,segment.zw,fract(k)))+drift+burst*(72.+seed*177.);
            let drop=p-dir*offset;
            let r=min(abs(offset)*0.10,(3.+9.*hash(id+28.))*(1.-phase*phase)*(1.-burst));
            let bead=length(drop)-r;
            // Fade small highlights out before the angular lookup boundary.
            let extent=abs(offset)*0.105;
            beadGlow=max(beadGlow,0.24*bell(max(0.,bead)/6.)*smoothstep(0.,5.,r)*
                (1.-smoothstep(extent,extent+1.,length(drop))));
            if length(drop)-r<dist{dist=length(drop)-r;q=drop;radius=r;}
        }
    }
    let rim=vec3<f32>(0.19,0.69,1.);
    let flash=bell((length(p)-burst*204.)/9.)*burst*(1.-burst)*source.w;
    let haze=bodyGlow+beadGlow+flash;
    let wet=1.-smoothstep(-0.94,0.94,dist);
    var color=rim*haze;
    if wet>0. {
        let v=q/max(0.01,radius);
        let h=sqrt(max(0.001,1.-dot(v,v)));
        let wave=0.14*vec2<f32>(sin(p.y*0.073+t*6.+w),cos(p.x*0.088-t*5.+z));
        let normal=normalize(vec3<f32>(v+wave*h,h));
        color=mix(color,silver(normal,t),wet);
    }
    let opacity=max(wet,haze);
    return vec4<f32>(color/max(0.001,opacity),opacity*fade);
}
