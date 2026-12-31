// Optical copies of the live sprites are supplied by the renderer. Fold
// the light field into eight sectors around the same world-space centre.
// Gold is reserved for the one real, vulnerable hull.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> circle: vec4<f32>;
@group(2) @binding(1) var<uniform> target_time: vec4<f32>;
@group(2) @binding(2) var<uniform> phase: vec4<f32>;

const ice = vec3<f32>(0.09,0.92,1.0);
const cobalt = vec3<f32>(0.052,0.21,0.96);
const orchid = vec3<f32>(0.57,0.13,1.0);
const rose = vec3<f32>(1.0,0.04,0.52);
const pearl = vec3<f32>(0.93,1.0,1.0);
const gold = vec3<f32>(1.0,0.54,0.03);
const step8 = 0.7853981634;
fn rot(p:vec2<f32>, a:f32) -> vec2<f32> {
    let c=cos(a); let s=sin(a);
    return vec2<f32>(c*p.x-s*p.y,s*p.x+c*p.y);
}
fn glow(d:f32,w:f32) -> f32 {return exp(-abs(d)/w);}
fn line(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>) -> f32 {
    let v=b-a;
    let u=clamp(dot(p-a,v)/max(dot(v,v),0.001),0.,1.);
    return length(p-a-u*v);
}
fn rand(n:f32) -> f32 {return fract(sin(n*71.17+8.56)*4238.15);}
fn star(p:vec2<f32>,w:f32) -> f32 {
    let q=abs(p)/w;
    return exp(-q.x*0.78-q.y*19.)+exp(-q.y*0.95-q.x*19.);
}

@fragment
fn fragment(in:VertexOutput) -> @location(0) vec4<f32> {
    let p=in.world_position.xy-circle.xy;
    let real=circle.zw;
    let size=max(length(real),1.);
    let aim=target_time.xy;
    let t=target_time.z;
    let cycle=target_time.w;
    let broken=phase.z;
    let split=phase.y;
    let running=1.-broken;
    let appear=mix(smoothstep(0.,0.24,t),1.,broken);
    let power=appear*(1.-smoothstep(0.40,1.,split));
    let charge=clamp(cycle/phase.x,0.,1.);
    let since=cycle-phase.x;
    let pulse=select(0.,exp(-since*12.),since>=0.)*running;
    let r=length(p)/size;
    let az=atan2(p.y,p.x+0.00001)-atan2(real.y,real.x+0.00001);
    let sweep=az+0.24*sin(t*2.2)+t*0.39;
    let wedge=(fract(sweep/step8+0.5)-0.5)*step8;
    let spread=abs(wedge);
    let q=vec2<f32>(cos(spread),sin(spread))*r;
    let edge=smoothstep(0.16,0.68,length(in.uv-0.5));
    let hue=0.5+0.5*cos(8.*sweep+5.*r-2.3*t);
    let tint=mix(ice,orchid,hue);
    // Sweeping glass flutes, each with two interference fringes and
    // an inward reflection. The space inside the ring stays dark.
    let lens=length((q-vec2<f32>(1.07,0.02))*vec2<f32>(0.66,1.23));
    let petal=length((q-vec2<f32>(0.74,0.41))*vec2<f32>(0.51,1.));
    let offset=0.035*sin(t*3.);
    let band=0.5+0.5*cos(13.*lens-4.*t);
    let ripple=cos(8.*az-2.*t+4.0*r);
    let caustic=abs(sin(lens*9.+offset*6.)*cos(petal*7.-t*1.9));
    let waves=0.032+0.055*band+0.12*glow(caustic,0.095);
    let periphery=smoothstep(0.28,1.42,r);
    var light=(mix(cobalt,orchid,band)*waves+0.11*tint*glow(spread,0.047))*periphery;
    light+=tint*glow(lens-0.46-offset,0.007)*0.24;
    light+=rose*glow(lens-0.48-offset,0.004)*0.20;
    light+=ice*glow(petal-0.372+offset,0.005)*0.23*smoothstep(0.38,1.,r);
    light+=cobalt*0.18*edge*glow(caustic,0.21);
    // A rotating crown with prismatic spectral edges.
    let arc=r-1.24-0.10*ripple;
    light+=tint*(glow(arc,0.006)*0.42+glow(arc,0.058)*0.145);
    light+=rose*glow(arc-0.026,0.006)*0.33;
    light+=cobalt*(glow(r-1.,0.11)+glow(r-0.95,0.025))*0.27;
    let fade=1.-smoothstep(0.0,0.97,split);
    // One ship halo and eight symmetric echoes. Fold the polar angle
    // to find the nearest hull without bleaching the sprites.
    let local=(fract(az/step8+0.5)-0.5)*step8;
    let near=vec2<f32>(cos(local)*r-1.,sin(local)*r)*size;
    let rim=clamp(size*0.205,35.,65.);
    let gap=length(near)-rim;
    let spark=0.5+0.5*sin(t*8.+local*28.);
    let cool=mix(ice,orchid,0.33+0.30*sin(az*3.+t*4.));
    light*=0.32+0.68*smoothstep(0.05,0.48,abs(gap/rim+1.));
    light+=fade*(cool*(glow(gap,1.7)*0.64+0.24*glow(gap,12.))
        +pearl*glow(gap-6.,0.85)*spark*0.57);
    // Visible warning traces match the actual eight segment tests.
    // One simultaneous flash, even when all eight beams overlap.
    let rayWidth=clamp(size/315.,0.75,2.);
    var distanceToRay=1e6;
    var rayColor=ice;
    for(var i=0;i<8;i++){
        let beam=rot(real,f32(i)*step8);
        let dist=line(p,beam,aim)/rayWidth;
        if dist<distanceToRay {
            distanceToRay=dist;
            rayColor=mix(ice,rose,f32(i%2));
        }
    }
    let d=distanceToRay;
    let hub=length(p-aim);
    let trace=(0.15+0.54*charge*charge)*select(0.,1.,since<0.);
    light+=running*trace*(rayColor*glow(d,1.6)+cobalt*glow(d,8.)*0.47);
    light+=pulse*(pearl*glow(d,3.6)*2.1+rayColor*glow(d,12.)+cobalt*glow(d,27.)*0.56);
    light+=trace*running*rose*glow(hub-(38.+(1.-charge)*35.),1.35);
    light+=pulse*(pearl*glow(hub,27.)+ice*glow(hub-150.*sqrt(max(since,0.)),3.));
    // The real Hunter's gold glint stays legible through a volley.
    let g=p-real;
    let glint=0.58+0.42*pow(0.5+0.5*cos(11.*t),4.);
    let tip=g-rot(vec2<f32>(rim,0.),0.75+1.7*t);
    let ring=length(g)-rim;
    light*=1.-0.86*glow(ring,10.)*running;
    light+=running*(gold*(glow(ring,2.5)*1.65+glow(ring,15.)*0.62)
        +gold*glint*star(tip,51.)+pearl*star(tip,15.)+gold*glow(length(tip),11.));
    // Scatter the reflections into curved, spinning slivers of light.
    if broken>0.5 {
        let cell=floor(az*11.);
        let seed=rand(cell);
        let x=fract(az*11.)-0.5;
        let y=r-0.58-seed*0.48-split*(0.30+seed*1.25);
        let shard=length(vec2<f32>((x+2.*y*y)*4.,y*6.));
        let bloom=mix(ice,rose,seed);
        light+=bloom*glow(shard-0.66,0.15)*0.83;
        light+=mix(ice,gold,phase.w)*glow(r-0.96-split,0.17)*(1.-split);
    }
    let opacity=min(1.,max(0.10+edge*0.42,max(light.x,max(light.y,light.z))*0.88));
    return vec4<f32>(light/opacity,opacity*power);
}
