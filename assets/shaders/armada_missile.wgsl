// A missile and three curved exhaust segments sampled from its flight.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> trail: vec4<f32>;
@group(2) @binding(1) var<uniform> plume: vec4<f32>;
@group(2) @binding(2) var<uniform> burst: vec4<f32>;
fn glow(d:f32,w:f32)->f32{return w*w/(d*d+w*w);}
fn flame(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>,offset:f32)->vec3<f32>{
    let v=b-a;
    let f=clamp(dot(p-a,v)/max(0.0001,dot(v,v)),0.,1.);
    let d=length(p-a-v*f);
    let k=(offset+f)/3.;
    let tint=mix(vec3<f32>(1.,0.18,0.012),vec3<f32>(0.02,0.72,1.),step(0.5,plume.w)*step(plume.w,1.5));
    return (1.-k)*(tint*(glow(d,2.)+glow(d,7.)*0.31)+vec3<f32>(1.,0.92,0.68)*glow(d,0.76)*(1.-k));
}
@fragment
fn fragment(in:VertexOutput)->@location(0) vec4<f32>{
    let p=(in.uv-0.5)*vec2<f32>(2.,-2.)*plume.z;
    let r=length(p);
    var col=max(flame(p,vec2<f32>(0.),trail.xy,0.),max(flame(p,trail.xy,trail.zw,1.),flame(p,trail.zw,plume.xy,2.)));
    let d=-trail.xy/max(0.001,length(trail.xy));
    let u=dot(p,d);
    let w=abs(dot(p,vec2<f32>(d.y,-d.x)));
    let hull=length(vec2<f32>(u-4.,3.3*w));
    col+=vec3<f32>(0.78,0.89,1.)*(1.-smoothstep(6.,7.,hull));
    col+=vec3<f32>(1.,0.83,0.35)*glow(r,5.);
    let t=burst.x;
    let c=mix(vec3<f32>(1.,0.24,0.018),vec3<f32>(0.18,0.93,1.),burst.z);
    let a=atan2(p.y+0.001,p.x);
    let petals=cos(a*10.+plume.w*2.)*cos(a*7.-t*3.);
    let shell=glow(r-62.*sqrt(t),2.);
    let flash=glow(r,14.+9.*petals)*(1.-t)+0.42*shell;
    col=mix(col,c*flash+vec3<f32>(1.,0.91,0.65)*glow(r,6.)*(1.-t),burst.y);
    let alpha=min(1.,max(col.x,max(col.y,col.z)));
    // Eight overlapping detonations must leave the pilot visible.
    // Keep a hot expanding rim while the central flash turns translucent.
    let opacity=mix(1.,0.14+0.40*shell,burst.y);
    let fade=(1.-smoothstep(0.06,1.,t))*opacity;
    return vec4<f32>(col/max(0.001,alpha),alpha*fade*(1.-smoothstep(plume.z-21.,plume.z,r)));
}
