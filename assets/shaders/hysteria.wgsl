// Eclipse. The ordinary song ring and the pod sprites draw on top.
// sun.xy = caster, z = age, w = seconds from the supernova.
// pulse = live pod mask, wavefront radius, wave and vortex durations.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> sun: vec4<f32>;
@group(2) @binding(1) var<uniform> pulse: vec4<f32>;
struct Choir { stars: array<vec4<f32>,8>, }
@group(2) @binding(2) var<uniform> choir: Choir;

const violet=vec3<f32>(0.28,0.032,1.);
const iris=vec3<f32>(0.13,0.25,1.);
const pink=vec3<f32>(1.,0.06,0.54);
const gold=vec3<f32>(1.,0.56,0.18);
const white=vec3<f32>(1.,0.89,1.);
const tau=6.2831853;
fn glow(x:f32,w:f32)->f32{return w*w/(x*x+w*w);}
fn hash(v:vec2<f32>)->f32{
    var u=fract(v.xyx*0.1031);
    u+=dot(u,u.yzx+33.33);
    return fract((u.x+u.y)*u.z);
}
fn noise(p:vec2<f32>)->f32{
    let i=floor(p);
    let d=fract(p);
    let v=d*d*(3.-2.*d);
    return mix(mix(hash(i),hash(i+vec2<f32>(1.,0.)),v.x),
        mix(hash(i+vec2<f32>(0.,1.)),hash(i+1.),v.x),v.y);
}
fn rotate(p:vec2<f32>,a:f32)->vec2<f32>{
    return p*cos(a)+vec2<f32>(-p.y,p.x)*sin(a);
}
fn diamond(p:vec2<f32>)->f32{
    return glow(p.x,1.)*glow(p.y,18.)+glow(p.y,1.)*glow(p.x,18.);
}
fn streaks(a:f32,r:f32,age:f32,bands:f32)->f32{
    let s=a/tau*bands;
    let k=hash(vec2<f32>(floor(s),bands));
    let ray=(fract(s)-0.5)*r/bands*tau;
    let tip=age*(190.+k*740.);
    return glow(ray,0.74)*glow(r-tip,12.+age*64.)*smoothstep(0.03,0.15,age);
}
@fragment
fn fragment(in:VertexOutput)->@location(0) vec4<f32>{
    let p=in.world_position.xy-sun.xy;
    let t=sun.z;
    let launch=sun.w;
    let r=length(p);
    let a=atan2(p.y+0.001,p.x);
    let dir=p/max(0.01,r);
    let start=smoothstep(0.,0.32,t);
    let charge=smoothstep(-pulse.w,0.,launch);
    let crush=smoothstep(-0.24,0.,launch);
    let decay=1.-smoothstep(0.,0.23,launch);
    let disk=(57.+8.*charge-40.*crush)*start;
    let h=r-disk;
    let fade=1.-smoothstep(1.28,2.,launch);
    let winding=a+0.008*r-1.1*t;
    let stream=vec2<f32>(cos(winding),sin(winding));
    // Advect loops of plasma round the limb with finer radial streamers.
    let knot=noise(stream*4.+vec2<f32>(t*1.8,h*0.018));
    let flare=noise(rotate(dir,t*0.28)*17.+knot*3.+vec2<f32>(-h*0.016,t*1.2));
    let threads=noise(dir*61.+vec2<f32>(t*2.,h*0.02)+knot*3.);
    let folds=0.51+0.49*sin(8.*winding+3.2*knot+0.029*r);
    let strength=0.45+charge*0.64+crush;
    let corona=glow(h,15.+(32.*flare+24.*folds)*knot);
    var light=mix(violet,pink,0.33*knot)*corona*(0.33+1.3*flare*threads+0.8*knot*folds);
    light+=iris*glow(h,92.)*(0.14+0.28*folds)*threads;
    light+=mix(pink,white,flare)*(glow(h,1.7)*2.1+0.73*glow(h,7.));
    light+=white*diamond(rotate(p,t*2.)-vec2<f32>(disk,0.))*1.7;
    let occult=1.-smoothstep(-1.8,1.1,h);
    light*=strength*decay*(1.-0.998*occult);
    // A tilted accretion disc. The far half vanishes behind the sun.
    let q=rotate(p,0.21+0.085*sin(t*2.));
    let ring=length(q*vec2<f32>(1.,4.));
    let arc=ring-136.-9.*sin(4.*a-t*6.);
    let ribbon=glow(arc,3.)+0.44*glow(arc+13.,1.9)+0.24*glow(arc-12.,5.);
    let tilt=select(1.,1.-occult,q.y>0.);
    light+=mix(pink,violet,0.45+0.4*sin(a*2.-t*4.))*ribbon*tilt*charge*decay;
    // Echo the pink song wave as it passes the dark sun.
    let front=r-pulse.y;
    light+=(violet*glow(front+42.,5.)+pink*glow(front+17.,1.6))*(1.-smoothstep(0.,0.3,t-pulse.z));
    // Shock front, diffraction spikes and two layers of radial ejecta.
    let age=max(0.,launch);
    let nova=smoothstep(-0.055,0.045,launch)*(1.-smoothstep(0.12,1.03,age));
    let blast=r-620.*age;
    light+=nova*(white*glow(blast,4.)+pink*glow(blast,19.)+iris*glow(blast+32.,34.));
    light+=nova*(gold*streaks(a,r,age,111.)+white*streaks(a+1.,r,age,182.));
    let flash=glow(launch,0.085);
    light+=flash*(white*glow(r,60.)*2.+violet*glow(r,145.)+pink*glow(q.y,3.5)*glow(q.x,340.)*2.);
    // The returning points of light are indexed by actual living pods.
    // Trail direction switches from orbital tangent to homing velocity.
    for(var i=0u;i<8u;i++){
        if (u32(pulse.x)&(1u<<i))!=0u {
            let star=choir.stars[i];
            let d=p-star.xy;
            let dist=length(d);
            let tangent=star.zw;
            let tail=-dot(d,tangent);
            let inner=select(0.0054,0.,launch>=0.);
            let side=dot(d,vec2<f32>(tangent.y,-tangent.x))+tail*tail*inner;
            let len=select(46.,85.,launch>=0.);
            let trail=glow(side,2.7)*smoothstep(0.,6.,tail)*(1.-smoothstep(5.,len,tail));
            let color=mix(pink,iris,0.48+0.45*sin(f32(i)*2.4+t*2.));
            let starburst=diamond(rotate(d,0.34*t+f32(i)*0.8));
            let visible=mix(0.18,1.,smoothstep(0.,0.62,t-pulse.z));
            light+=visible*(color*(0.79*glow(dist,13.)+trail)+white*(glow(dist,5.)+0.87*starburst));
        }
    }
    // Suppress stray light from the orbiting stars inside the silhouette
    // until the release. Let the returning pods cross freely afterwards.
    let shadow=occult*(1.-smoothstep(-0.12,-0.02,launch));
    light*=1.-0.992*shadow;
    let cover=max(occult*decay,min(1.,max(light.r,max(light.g,light.b))));
    return vec4<f32>(light/max(cover,0.001),cover*start*fade);
}
