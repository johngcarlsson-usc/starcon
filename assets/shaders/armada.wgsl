// Eight articulated origami wings around the existing cruiser sprite.
// Blade-local coordinates become world units as the hinges lock open.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> hub: vec4<f32>;
@group(2) @binding(1) var<uniform> mark: vec4<f32>;
@group(2) @binding(2) var<uniform> ports: vec4<f32>;
const step8=0.7853981634;
const dark=vec3<f32>(0.009,0.016,0.036);
const steel=vec3<f32>(0.37,0.54,0.68);
const copper=vec3<f32>(0.93,0.36,0.097);
const flame=vec3<f32>(1.,0.51,0.055);
const ice=vec3<f32>(0.06,0.87,1.);
const pearl=vec3<f32>(0.84,0.98,1.);
fn glow(d:f32,w:f32)->f32{return w*w/(d*d+w*w);}
fn edge(d:f32)->f32{return 1.-smoothstep(-0.65,0.65,d);}
fn spin(p:vec2<f32>,a:f32)->vec2<f32>{
    return p*cos(a)+vec2<f32>(-p.y,p.x)*sin(a);
}
fn crosshair(p:vec2<f32>,t:f32,lock:f32)->vec3<f32>{
    let d=length(p);
    let r=86.-31.*lock+1.7*sin(t*11.);
    let q=abs(spin(p,0.5*t+1.-lock));
    let large=min(q.x,q.y);
    let arc=glow(d-r,1.55)*(1.-smoothstep(21.,24.,large));
    let tick=glow(large,1.)*(smoothstep(r-14.,r-12.,d)-smoothstep(r+17.,r+18.,d));
    let dash=glow(d-r-7.,0.7)*smoothstep(0.3,0.5,cos(32.*atan2(q.y+0.001,q.x)));
    let c=mix(ice,vec3<f32>(1.,0.07,0.026),lock);
    return c*(arc+tick+dash*0.5+glow(d-r,7.)*0.22)+pearl*0.63*tick;
}

@fragment
fn fragment(in:VertexOutput)->@location(0) vec4<f32>{
    let p=in.world_position.xy-hub.xy;
    let r=length(p);
    let n=hub.z;
    let t=(n+64.)/64.;
    let fold=smoothstep(-63.,-4.,n)*(1.-smoothstep(hub.w-33.,hub.w,n));
    let power=smoothstep(-64.,-51.,n)*(1.-smoothstep(hub.w-17.,hub.w,n));
    let a=atan2(p.y+0.001,p.x);
    let wind=1.52*(1.-fold);
    let wing=floor((a-wind)/step8+0.5);
    let hinge=smoothstep(0.04+0.14*abs(sin(wing*1.57)),0.94,fold);
    let axis=wing*step8+wind;
    let q=spin(p,-axis);
    let facing=0.65+0.35*cos(axis-2.2);
    let b=abs(q.y);
    let v=select(-1.,1.,q.y>0.);
    let x=(q.x-40.)/max(0.05,hinge);
    let y=b/max(0.24,sqrt(hinge));
    // Turbine and iris rings extend first. Three active synchronization
    // bands behind the wings show the staggered launch sequence.
    let rim=53.+fold*96.;
    let gear=cos(48.*a-t*2.);
    let iris=abs(r-46.)-12.;
    var col=dark+steel*(0.41+0.21*gear)*facing;
    col+=ice*(0.6*glow(r-54.,1.)+0.37*glow(r-38.,1.));
    col+=copper*glow(r-44.,2.);
    var alpha=edge(iris);
    col*=alpha;
    let track=glow(r-rim,1.)+glow(r-rim-6.,0.8)*smoothstep(0.17,0.6,gear);
    let sweep=glow(r-rim+16.,1.5)*pow(0.5+0.5*cos(8.*a-6.*t),4.);
    col+=ice*fold*(0.35*track+sweep+0.15*glow(r-rim,11.));
    // Chamfered wings with contrasting triangular folds and polished edges.
    let width=min(15.+x*0.29,0.53*(135.-x));
    let shell=max(max(y-width,x-135.),-x);
    let solid=edge(shell)*smoothstep(0.,0.08,hinge);
    let seam=y-abs(0.36*(x-64.));
    let cut=y-(0.16*x+3.);
    let lit=0.36+0.32*v*sin(axis-0.9)+0.20*sin(hinge*3.14);
    let facet=select(0.23,1.,seam<0.);
    var plate=dark+steel*facing*lit*(0.23+facet*0.49);
    plate=mix(plate,copper*(0.36+0.32*v*cos(axis)+0.22*facet),smoothstep(0.,1.,cut));
    plate*=1.-0.58*glow(seam,1.);
    plate+=pearl*glow(seam-1.2,0.52)*0.34;
    plate+=flame*glow(shell+1.,1.2)*0.7;
    plate+=ice*glow(shell+4.8,0.72)*smoothstep(0.,14.,x);
    plate+=steel*glow(cut,1.1);
    plate+=pearl*glow(x+0.7*y-144.*hinge,4.5)*0.55;
    let seams=abs(fract((x+0.4*y)/9.)-0.5);
    plate+=ice*0.66*glow(y-0.18*x-9.,0.85)*smoothstep(0.13,0.24,seams);
    // Recessed ports open sequentially at radii 86, 110 and 134.
    for(var i=0;i<3;i++){
        let port=vec2<f32>(x-46.-f32(i)*24.,y);
        let d=length(port);
        let age=ports[i];
        let fired=step(0.,age);
        let charge=smoothstep(-34.,0.,n-f32(i)*18.);
        let aperture=6.+charge*2.;
        let lamp=mix(ice,flame,charge);
        let door=dark*0.4+steel*glow(d-9.4,1.1)+lamp*(0.7*glow(d-aperture,0.8)
            +glow(d,3.5)*(1.-fired))*hinge;
        plate=mix(plate,door,edge(d-11.));
        plate+=flame*fired*glow(age-2.,2.4)*glow(d,13.)*2.;
    }
    col=mix(col,plate,solid);
    alpha=max(alpha,solid);
    let pin=length(vec2<f32>(q.x-49.,b));
    col=mix(col,dark+ice*glow(pin-5.,1.1)+pearl*glow(pin,1.8),edge(pin-8.));
    alpha=max(alpha,edge(pin-8.));
    // A slim targeting line and a rotating crosshair vanish on loss of sight.
    let front=mark.xy-hub.xy;
    let f=clamp(dot(p,front)/max(0.1,dot(front,front)),0.,1.);
    let line=length(p-front*f);
    let sight=(1.-mark.w)*(1.-smoothstep(36.,45.,n));
    col+=sight*(crosshair(p-front,t,mark.z)+flame*glow(line,0.78)*0.48*
        smoothstep(170.,187.,r)*smoothstep(55.,69.,length(p-front))*smoothstep(0.2,0.46,fract(f*16.-t*4.)));
    let coverage=max(alpha,min(1.,max(col.r,max(col.g,col.b))));
    return vec4<f32>(col/max(0.001,coverage),coverage*power);
}
