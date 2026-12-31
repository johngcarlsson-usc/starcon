// Lightspeed. World-space lane, dispersed starlight and a bent plasma wake.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> lane:vec4<f32>;
@group(2) @binding(1) var<uniform> head:vec4<f32>;
@group(2) @binding(2) var<uniform> trail:vec4<f32>;
@group(2) @binding(3) var<uniform> shock:vec4<f32>;
@group(2) @binding(4) var<uniform> timing:vec4<f32>;
const cyan=vec3(0.025,0.84,1.);
const rose=vec3(1.,0.036,0.29);
const ice=vec3(0.64,0.94,1.);
const violet=vec3(0.32,0.055,1.);
fn light(d:f32,w:f32)->f32{return w*w/(w*w+d*d);}
fn hash(n:f32)->f32{
    var k=fract(n*0.1031);
    k*=k+33.33;
    return fract(k*(k+k));
}
fn local(v:vec2<f32>,dir:vec2<f32>)->vec2<f32>{
    return vec2(dot(v,dir),dot(v,vec2(-dir.y,dir.x)));
}
fn star(p:vec2<f32>)->vec3<f32>{
    return ice*(light(p.x,1.7)*light(p.y,21.)+light(p.x,51.)*light(p.y,1.3))
        +cyan*light(length(p),8.);
}
// The hot edge separates into bands as the shock front expands.
fn halo(d:f32,s:f32)->vec3<f32>{
    return rose*light(d-s,2.4)+cyan*light(d+s,2.4)+ice*light(d,1.4)
        +violet*light(d,17.)*0.48;
}
fn wake(v:vec2<f32>,delta:vec2<f32>,strength:f32)->vec3<f32>{
    let len=max(0.01,length(delta));
    let p=local(v,delta/len);
    let u=clamp(p.x/len,0.,1.);
    let width=mix(24.,12.,u)*strength;
    let dist=length(p-vec2(u*len,0.));
    let edge=width+sin(u*6.28)*3.;
    let tint=mix(rose,cyan,smoothstep(-8.,8.,p.y));
    let plasma=ice*1.8*light(dist,width*0.47)+tint*light(dist,width)*1.12
        +tint*light(dist-edge,2.2)+violet*light(dist,2.2*width)*0.46;
    return plasma*strength*smoothstep(0.,12.,len);
}
@fragment
fn fragment(input:VertexOutput)->@location(0) vec4<f32>{
    let p=input.world_position.xy;
    let q=local(p-lane.xy,lane.zw);
    let len=length(head.zw-lane.xy);
    let wind=min(1.,timing.x);
    let run=max(0.,timing.y);
    let launch=smoothstep(-0.14,0.055,timing.y);
    let fade=1.-smoothstep(0.6,1.,run);
    let power=smoothstep(0.,0.19,wind)*fade;
    let heat=wind*wind;
    let lead=q.x-len*wind;
    let end=length(q-vec2(clamp(q.x,0.,len),0.));
    let side=mix(rose,cyan,smoothstep(-4.,4.,q.y));
    let w=timing.z;
    let v=p-head.xy;
    let rel=local(v,lane.zw);
    // The narrow rails enclose exactly the swept capsule.
    var col=(1.-launch)*(side*(light(end-w,1.25)+0.28*light(end-w,7.))
        +ice*light(end,1.1)*(0.22+heat*0.7)+violet*light(end,29.)*0.29
        +star(vec2(lead,abs(q.y)-w)));
    col+=star(rel)*heat*(1.-launch);
    // Parallax. Streaks accelerate opposite the ship, with separated tips.
    let time=timing.x*0.3+run;
    let band=floor(q.y/8.);
    let seed=hash(band+timing.w*79.);
    let x=fract(q.x/710.+seed+time*(0.35+hash(band+8.)*0.92))-0.5;
    let y=fract(q.y/8.)-0.5;
    let reach=0.004+seed*(0.045*heat+0.137*launch);
    let streak=light(y,0.063)*smoothstep(-0.49,-0.27,-abs(x));
    col+=streak*(cyan*light(x+reach*0.37,reach)+rose*light(x-reach*0.37,reach))
         *(0.05+0.23*heat+launch*0.62)*seed;
    if launch>0. {
        let a=trail.xy;
        let b=trail.zw;
        col+=launch*(wake(v,a,1.)+wake(v-a,b-a,0.75));
        // Mach bow and twin spectral streamers.
        let forward=select(lane.zw,-a/max(length(a),0.01),length(a)>0.01);
        let h=local(v,forward);
        let tail=max(0.,-h.x);
        let bow=h.x-31.+h.y*h.y*0.021;
        col+=launch*(halo(bow,5.)*light(h.y,56.)+star(h)*1.6
             +cyan*light(length(h),28.)+violet*light(length(h),64.)*0.44);
        let line=abs(h.y)-19.-sqrt(tail)*2.8;
        col+=mix(rose,cyan,step(0.,h.y))*light(line,2.)*exp(-tail/190.)*smoothstep(0.,55.,tail);
        let d=length(q);
        col+=halo(d-run*480.,7.)*(1.-smoothstep(0.,0.48,run));
    }
    if shock.w>0. {
        let hit=local(p-shock.xy,lane.zw);
        let age=clamp(shock.z,0.,1.);
        let radius=length(hit);
        let front=radius-318.*age*(2.-age);
        let theta=atan2(hit.y,hit.x);
        let rays=pow(max(0.,cos(19.*theta+sin(7.*theta)*3.)),12.);
        col+=(halo(front,3.+10.*age)+0.47*halo(front+age*68.,4.)
           +ice*light(radius,45.)*2.+star(hit)*1.6
           +mix(rose,cyan,0.5+0.5*sin(theta*3.))*rays*light(front+22.,46.))
           *(1.-smoothstep(0.1,1.,age));
    }
    let alpha=clamp(0.31+max(col.r,max(col.g,col.b)),0.,1.);
    return vec4((col+vec3(0.003,0.002,0.016))/alpha,alpha*power);
}
