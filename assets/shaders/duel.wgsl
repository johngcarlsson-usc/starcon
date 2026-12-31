// Duel. A fine gold perimeter and a swept, tapered blade in world space.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> ring: vec4<f32>;
@group(2) @binding(1) var<uniform> blade: vec4<f32>;
@group(2) @binding(2) var<uniform> path: vec4<f32>;
@group(2) @binding(3) var<uniform> timing: vec4<f32>;

const honey=vec3<f32>(1.,0.38,0.028);
const gold=vec3<f32>(1.,0.72,0.18);
const pearl=vec3<f32>(1.,0.97,0.76);
fn glow(d:f32,w:f32)->f32 {return w*w/(w*w+d*d);}
fn glint(p:vec2<f32>)->vec3<f32>{
    return pearl*(glow(p.x,1.)*glow(p.y,11.)+glow(p.y,1.)*glow(p.x,13.))
        +honey*glow(length(p),6.)*0.7;
}
@fragment
fn fragment(input:VertexOutput)->@location(0) vec4<f32>{
    let p=input.world_position.xy;
    // Keep the perimeter in frame as the melee camera zooms in.
    let size=abs(vec2(dpdx(p.x),dpdy(p.y))/vec2(dpdx(input.uv.x),dpdy(input.uv.y)));
    let view=(input.uv-vec2(0.5))*vec2(size.x,-size.y);
    let limit=0.456*min(size.x,size.y);
    let center=clamp(p-ring.xy-view,vec2(-0.025*limit),vec2(0.025*limit));
    let radial=view+center;
    let boundary=min(ring.z,limit);
    let r=length(radial);
    let power=smoothstep(0.,9.,ring.w)*smoothstep(0.,10.,timing.w);
    let edge=r-boundary;
    let a=atan2(radial.y,radial.x);
    let ripple=cos(a*3.-ring.w*0.041);
    var col=(gold*glow(edge,1.25)+honey*glow(edge,7.)*0.27)*(0.74+0.26*ripple);
    // Three short inlaid arcs follow the perimeter, one per pass.
    col+=gold*glow(edge+7.,0.72)*smoothstep(0.55,0.98,ripple);
    let theta=ring.w*0.041/3.;
    col+=glint(radial-boundary*vec2(cos(theta),sin(theta)));
    let v=p-blade.xy;
    let dir=blade.zw;
    let side=select(1.,-1.,path.w==1.);
    let q=vec2(dot(v,dir),side*dot(v,vec2(-dir.y,dir.x)));
    let wind=clamp(timing.x,0.,1.);
    let run=clamp(timing.y,0.,1.);
    let live=smoothstep(-0.16,0.08,timing.y)*(1.-smoothstep(1.,1.5,timing.y));
    let warn=wind*(1.-smoothstep(-0.06,0.06,timing.y));
    let reach=path.z;
    let end=path.y-path.x;
    let lane=length(q-vec2(clamp(q.x,0.,end),0.));
    let pulse=q.x-wind*path.y;
    col+=warn*(gold*glow(lane-reach,1.1)*0.37+honey*glow(lane,57.)*0.055
        +gold*glow(q.y,1.4)*smoothstep(0.,46.,q.x)*smoothstep(0.,40.,end-q.x)
        *(0.31+glow(pulse,56.))+glint(q-vec2(pulse,0.)));
    // The two faces of the gold crescent converge to sharp curved tips.
    let radius=length(q);
    let arc=atan2(q.y,q.x);
    let sweep=mix(-1.36,1.36,run);
    let taper=1.-smoothstep(0.3,1.78,abs(arc));
    let ridge=radius-reach;
    let width=1.+taper*(10.+14.*glow(arc-sweep,0.64));
    let face=smoothstep(-width-1.,-width+1.,ridge)*(1.-smoothstep(-1.,1.,ridge));
    var steel=honey*(glow(ridge,19.)*0.75+glow(ridge+width,6.)*0.44)
        +gold*face*(0.24+0.65*glow(ridge,width*0.45))+pearl*glow(ridge,2.9)*1.55;
    steel+=gold*glow(ridge+width+7.,1.2)*0.78+pearl*glow(ridge+width+16.,0.89)*0.52;
    steel*=taper*(0.73+0.66*glow(arc-sweep,0.68));
    let tip=vec2(cos(sweep),sin(sweep))*reach;
    steel+=glint(q-tip)*2.1;
    // Thin curved trails cling to the committed course of the lunge.
    let behind=-q.x;
    let trail=smoothstep(-10.,33.,behind)*smoothstep(-4.,126.,path.x-behind-0.011*q.y*q.y)*exp(-max(behind,0.)/181.);
    let y=q.y-12.*sin(behind*0.019);
    steel+=trail*(honey*glow(y,29.)*0.49+gold*glow(y,2.8)+gold*glow(abs(y)-19.,1.4)*0.59);
    let cell=floor((q.y+160.)/13.);
    let seed=fract(sin(cell*43.86)*1456.4);
    let dust=vec2(behind-fract(seed+run*1.25)*268.,q.y+160.-13.*cell-10.*seed);
    steel+=gold*glow(dust.x,9.)*glow(dust.y,1.25)*smoothstep(0.,96.,path.x-behind-0.004*q.y*q.y)
        *(1.-smoothstep(94.,147.,abs(q.y)));
    col+=live*steel;
    let shade=0.36+0.39*smoothstep(-70.,104.,edge);
    let alpha=max(shade,min(1.,max(col.r,max(col.g,col.b))));
    return vec4(col/alpha,alpha*power);
}
