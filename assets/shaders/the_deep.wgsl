// The Deep. Sunbeams and plankton live in the water column (screen space).
// The warning ring uses the simulation's world-space radius. The animal is
// drawn between the two layers (leviathan.wgsl).
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> ring: vec4<f32>;
@group(2) @binding(1) var<uniform> timing: vec4<f32>;

const aqua = vec3<f32>(0.04,0.95,1.0);
const bone = vec3<f32>(0.88,1.0,0.97);
const blue = vec3<f32>(0.015,0.29,0.87);
const lilac = vec3<f32>(0.59,0.22,1.0);
const amber = vec3<f32>(1.0,0.38,0.065);
const tau = 6.2831853;

fn hash(p:vec2<f32>) -> f32 {
    let v = fract(p*vec2<f32>(0.1031,0.11369));
    let b = v+dot(v,v.yx+19.19);
    return fract(b.x*b.y*17.0);
}
fn halo(d:f32,w:f32) -> f32 {
    return exp(-abs(d)/w);
}
fn bead(q:vec2<f32>,r:f32) -> vec3<f32> {
    let p = q/r;
    let d = length(p);
    let rim = halo(d-0.91,0.11);
    let spot = halo(length(p-vec2<f32>(-0.38,0.51)),0.20);
    return aqua*rim*(0.4+0.45*abs(p.y))+bone*spot*2.1+blue*halo(d,0.74)*0.47;
}

// Two layers of rising motes, moving at different speeds for depth.
fn drift(uv:vec2<f32>,t:f32,scale:f32) -> vec3<f32> {
    let g = uv*vec2<f32>(1.55,1.0)*scale+vec2<f32>(0.12*sin(uv.y*9.+t),-t);
    let id = floor(g);
    let seed = hash(id);
    let p = fract(g)-0.5+0.61*(vec2<f32>(seed,hash(id+3.0))-0.5);
    if seed>0.77 && scale<20. {
        return bead(p,0.04+0.051*hash(id+6.0))*0.54;
    }
    return aqua*halo(length(p),0.026)*seed*seed;
}

// Pulsing bells and fine, independently trailing tentacles.
fn medusa(q:vec2<f32>,t:f32) -> vec3<f32> {
    if abs(q.x)>1.6 || abs(q.y)>2.95 {return vec3<f32>(0.0);}
    let pulse = sin(t*3.9);
    let p = vec2<f32>(q.x*(1.+pulse*0.11),q.y*(1.-pulse*0.13));
    let dome = length(vec2<f32>(p.x,p.y*1.38));
    let skirt = p.y+0.05*cos(16.*p.x+t);
    let edge = max(dome-0.94,-skirt);
    let rib = abs(cos(11.*p.x/max(0.3,1.11-p.y*0.52)));
    var col = (aqua*0.50+lilac)*halo(edge,0.058)
        + (lilac*(0.15+0.3*rib)+aqua*0.21)*(1.-smoothstep(-0.1,0.0,edge));
    if p.y<0. {
        let h = -p.y;
        let x = p.x+0.13*sin(h*3.4-t*3.)*h;
        let strand = x/(1.+0.12*h)*6.0;
        let j = floor(strand+0.5);
        let d = strand-j+0.25*sin(6.*h-t*4.+j);
        let len = 1.1+0.9*hash(vec2<f32>(j,9.))-abs(j)*0.13;
        col += mix(lilac,aqua,h*0.48)*halo(d,0.125)
            * (1.-smoothstep(0.05,len,h))*(1.-smoothstep(3.0,5.0,abs(j)));
    }
    return col+blue*halo(dome,0.64)*0.32;
}

@fragment
fn fragment(in:VertexOutput) -> @location(0) vec4<f32> {
    let t = timing.x;
    let left = ring.w;
    let snap = max(0.,-left);
    let wet = smoothstep(0.,0.32,t)*(1.-smoothstep(0.18,timing.z,snap));
    let uv = vec2<f32>(in.uv.x,1.-in.uv.y);
    let depth = 1.-uv.y;
    // Refracted light shafts converge just above the surface.
    let u = (uv.x-0.32)/(0.60+depth);
    let rays = 0.5+0.5*sin(23.*u+t*1.2+sin(35.*u-t*1.3));
    let fine = 0.5+0.5*cos(89.*u+t*2.7+sin(57.*u-t));
    let sun = exp(-depth*3.35)*(0.45+0.45*rays*rays+0.21*fine);
    let s = vec2<f32>(uv.x*21.,depth*8./(0.11+depth));
    let swell = sin(s.x+cos(s.y*3.+t)+t)+cos(3.2*s.y+sin(s.x*2.3-t));
    let caustic = halo(swell,0.12)*exp(-depth*10.);
    var col = mix(vec3<f32>(0.003,0.007,0.038),vec3<f32>(0.003,0.073,0.14),uv.y);
    col += vec3<f32>(0.015,0.44,0.52)*sun + aqua*caustic*0.62;
    col += drift(uv,t*1.27,13.)+drift(uv,t*1.83,32.)*0.56;
    let water = uv*vec2<f32>(1.55,1.);
    col += medusa((water-vec2<f32>(0.17+0.04*sin(t),0.45+t*0.046))/0.058,t)*0.75;
    col += medusa((water-vec2<f32>(1.34-0.04*t,0.28+t*0.07))/0.043,t+2.)*0.85;
    col += medusa((water-vec2<f32>(1.42-0.02*t,0.47+t*0.06))/0.024,t+4.)*0.63;
    var alpha = 0.32+0.12*depth;

    let p = (in.world_position.xy-ring.xy)/ring.z;
    let r = length(p);
    let a = atan2(p.y,p.x+0.00001);
    let warning = 1.-smoothstep(0.,0.92,left);
    let flash = halo(snap,0.125)*select(0.,1.,left<=0.);
    // Drawn twice: the sea behind the ships (0), the ring and froth in
    // front of them and of the animal (1).
    let front = timing.w>0.5;
    if front {
        col = vec3<f32>(0.);
        alpha = 0.;
    }
    if front && r<2.65 {
        let folds = sin(22.*a+3.*sin(r*8.+t));
        let ringFade = 1.-smoothstep(0.,0.30,snap);
        let tone = mix(aqua,amber,warning);
        let rim = abs(r-1.);
        let along = fract(a/tau+1.);
        let remaining = select(0.17,1.0,along<left/timing.y);
        var glow = tone*(halo(rim,0.011)*1.1+halo(rim,0.073)*0.23);
        glow += bone*halo(r-1.073,0.009)*remaining;
        // Individual bubble highlights along the exact safe boundary.
        let k = along*42.+0.8*t;
        let size = 0.019+0.032*hash(vec2<f32>(floor(k),5.));
        let dotpos = vec2<f32>((fract(k)-0.5)*tau/42.,r-1.+0.026*sin(5.*t+floor(k)));
        glow += bead(dotpos,size);
        col += glow*ringFade;
        // The closing jaws kick up a ring of froth and radial shafts.
        let foam = r-0.22-2.67*snap-0.035*folds;
        let burst = pow(abs(sin(27.*a+sin(12.*a))),9.);
        col += flash*(aqua*(0.16+burst*0.4)+bone*halo(p.y,0.05)*0.6)*halo(r,1.2)*smoothstep(2.6,1.3,r);
        col += (aqua*halo(foam,0.037)+blue*halo(foam,0.15))*smoothstep(0.,0.07,snap);
    }
    let opacity = max(max(alpha,0.001),min(1.,0.91*max(col.x,max(col.y,col.z))));
    return vec4<f32>(col/opacity,opacity*wet);
}
