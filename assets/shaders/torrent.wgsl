// Eye of the Storm. Advect the cloud texture in world space so it follows
// the same current as the ships, independently of camera motion.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> eye:vec4<f32>;
@group(2) @binding(1) var<uniform> phase:vec4<f32>;
@group(2) @binding(2) var<uniform> bolt:vec4<f32>;

fn hash(p:vec2<f32>)->f32 {
    var q=fract(p.xyx*vec3(0.1031,0.1030,0.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn noise(p:vec2<f32>)->f32 {
    let a=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    return mix(mix(hash(a),hash(a+vec2(1.,0.)),u.x),
               mix(hash(a+vec2(0.,1.)),hash(a+1.),u.x),u.y);
}
fn spin(p:vec2<f32>,a:f32)->vec2<f32>{
    return p*cos(a)+vec2(-p.y,p.x)*sin(a);
}
fn clouds(p:vec2<f32>)->f32{
    var q=p;
    var h=0.;
    var weight=0.51;
    for(var i=0;i<6;i++){
        h+=weight*noise(q);
        q=vec2(1.66*q.x-1.28*q.y,1.28*q.x+1.66*q.y)+vec2(9.2,14.1);
        weight*=0.53;
    }
    return h;
}
fn light(d:f32,w:f32)->f32{return w*w/(w*w+d*d);}
fn crack(p:vec2<f32>,ray:vec2<f32>,seed:f32)->f32{
    let len=max(length(ray),1.);
    let axis=ray/len;
    let u=dot(p,axis)/len;
    let s=vec2(u,seed);
    let offset=(noise(s*7.)-0.5)*59.+(noise(s*24.)-0.5)*21.+(noise(s*97.)-0.5)*8.;
    let dist=dot(p,vec2(-axis.y,axis.x))-offset*clamp(7.*min(u,1.-u),0.,1.);
    return (light(dist,1.1)*2.+light(dist,6.)*0.7+light(dist,21.)*0.23)
        *smoothstep(0.,0.05,u)*(1.-smoothstep(0.94,1.,u));
}
@fragment
fn fragment(input:VertexOutput)->@location(0) vec4<f32>{
    let p=input.world_position.xy-eye.xy;
    let r=length(p);
    let t=phase.x;
    let rise=smoothstep(0.,0.21,phase.y);
    let fade=1.-smoothstep(0.32,1.,phase.w);
    let u=r/eye.w;
    let envelope=rise*fade*(1.-smoothstep(0.80,1.04,u));
    if envelope<=0.001{return vec4(0.);}
    let flash=phase.z*(1.-smoothstep(0.,0.48,phase.w));
    let charge=phase.y*phase.y;
    let dist=r-eye.z;
    // The winding field is continuous through the polar seam. Use a second
    // offset sample to light the billows from their leading edge.
    let angle=atan2(p.y,p.x)-t*0.58+u*5.1;
    let q=spin(p,-t*0.58+u*5.1)*0.0085;
    let warp=noise(q*1.65+vec2(t*0.23,3.6))-0.5;
    let tex=q*1.9+vec2(warp,-warp)*1.55+vec2(0.1*t,0.);
    let body=clouds(tex);
    let relief=clamp((body-clouds(tex+vec2(0.05,0.09)))*4.,-0.5,0.5);
    let arms=0.5+0.5*cos(angle*5.+warp*3.2+body*2.5);
    let wall=light(r-119.+warp*44.,64.);
    let hole=smoothstep(50.,105.,r+warp*31.);
    let density=clamp((body-0.36)*1.45+arms*0.39+wall*0.56,0.,1.)*hole;
    let bright=smoothstep(0.14,1.12,density+relief*0.7);
    let dark=vec3(0.004,0.009,0.039);
    let aqua=vec3(0.11,0.81,1.);
    let ice=vec3(0.77,0.93,1.);
    let violet=vec3(0.39,0.25,1.);
    var color=mix(dark,vec3(0.02,0.154,0.28),density);
    color+=mix(vec3(0.055,0.34,0.44),vec3(0.34,0.36,0.68),0.5+0.5*sin(angle*2.))*bright*bright;
    color+=ice*wall*bright*bright*0.43;
    // Leave a darker floor behind the HUD prompt and silhouettes.
    color*=vec3(0.48,0.57,0.72)*(0.38+0.62*smoothstep(0.,0.13,1.-input.uv.y));
    // Localised sheet lightning inside the spiral arms.
    let beat=floor(t*4.);
    let spark=spin(vec2(185.+hash(vec2(beat,1.))*190.,0.),beat*2.4);
    let blink=pow(1.-fract(t*4.),4.);
    color+=violet*blink*light(length(p-spark),96.)*(0.4+2.*bright);
    color+=ice*blink*crack(p-spark,-spark*0.64,beat)*0.82;
    // A narrow, stable danger boundary and a shrinking countdown ripple.
    let ring=mix(aqua,vec3(1.,0.46,0.085),smoothstep(0.42,0.93,phase.y));
    color+=ring*(light(dist,1.65)*1.35+light(dist,12.)*0.30)*(0.69+charge);
    color+=ring*light(dist-(1.-phase.y)*192.,1.4)*charge*0.64;
    color+=aqua*light(r-64.-warp*14.,4.)*0.44;
    // Windblown fragments, elongated along their orbits.
    let lane=floor(r/12.);
    let orbit=(atan2(p.y,p.x)-t*(0.5+hash(vec2(lane,1.))))*1.9098593;
    let dust=fract(orbit);
    let cell=vec2(lane,floor(orbit)-12.*floor(orbit/12.));
    let grit=light((dust-0.5)*r,3.7)*light(fract(r/12.)-0.5,0.073);
    color+=ice*grit*hole*0.64*hash(cell);
    let hit=phase.z*bolt.z;
    var electric=0.;
    if hit>0. {
        let seed=17.+floor(phase.w*7.);
        electric=crack(p,bolt.xy,seed);
        // Streamers race from the eyewall to the impact point.
        for(var i=0;i<3;i++){
            let root=spin(vec2(eye.z,0.),f32(i)*2.0944+0.41);
            electric+=crack(p-root,bolt.xy-root,seed+f32(i)+1.)*0.89;
        }
    }
    color+=hit*(ice+violet)*electric*(1.-smoothstep(0.28,0.82,phase.w));
    color+=hit*ice*light(length(p-bolt.xy),27.)*(1.-phase.w);
    color+=flash*(violet+ice*bright)*(1.-smoothstep(-12.,0.,dist))*0.24;
    color+=ice*phase.z*light(dist+eye.z*phase.w,6.)*(1.-phase.w);
    let alpha=clamp(0.34+0.47*density+0.27*light(dist,13.)+flash,0.,1.);
    return vec4(color/alpha,alpha)*vec4(1.,1.,1.,envelope);
}
