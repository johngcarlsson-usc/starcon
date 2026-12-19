// Hellmouth. World-space molten stone, interlocking fangs and two
// spectral hands. Palms use the very same positions as the hit tests.
#import bevy_sprite::mesh2d_vertex_output::VertexOutput
@group(2) @binding(0) var<uniform> gate: vec4<f32>;
@group(2) @binding(1) var<uniform> hands: vec4<f32>;
@group(2) @binding(2) var<uniform> timing: vec4<f32>;

const coal=vec3<f32>(0.028,0.002,0.011);
const red=vec3<f32>(1.,0.035,0.003);
const orange=vec3<f32>(1.,0.27,0.017);
const hot=vec3<f32>(1.,0.84,0.34);
const mint=vec3<f32>(0.22,1.,0.83);
fn hash(v:vec2<f32>)->f32{
    var s=fract(v.xyx*0.1031);
    s+=dot(s,s.yzx+33.33);
    return fract((s.x+s.y)*s.z);
}
fn noise(p:vec2<f32>)->f32{
    let i=floor(p);
    let v=fract(p);
    let u=v*v*(3.-2.*v);
    return mix(mix(hash(i),hash(i+vec2<f32>(1.,0.)),u.x),
        mix(hash(i+vec2<f32>(0.,1.)),hash(i+vec2<f32>(1.)),u.x),u.y);
}
fn smoke(p:vec2<f32>)->f32{
    let rot=mat2x2<f32>(1.69,1.26,-1.26,1.69);
    let q=rot*p;
    return noise(p)*0.52+noise(q)*0.27+noise(rot*q)*0.14+noise(rot*rot*q)*0.07;
}
fn glow(x:f32,w:f32)->f32{return w*w/(w*w+x*x);}
fn mask(d:f32)->f32{return 1.-smoothstep(-0.8,0.8,d);}
fn segment(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>,r:f32,s:f32)->f32{
    let u=clamp(dot(p-a,b-a)/max(0.01,dot(b-a,b-a)),0.,1.);
    return length(p-mix(a,b,u))-mix(r,s,u);
}
fn fire(k:f32)->vec3<f32>{
    return red*k*0.79+orange*smoothstep(0.41,0.95,k)+hot*smoothstep(0.87,1.24,k);
}
// Tapered enamel with a curved tip and a root receding into the gum.
fn teeth(p:vec2<f32>,jaw:f32,upper:f32)->vec4<f32>{
    let x=abs(p.x);
    let u=x/29.+upper*0.5;
    let i=floor(u);
    let k=max(0.,i+0.5-upper*0.5);
    let arch=1.-0.56*pow(x/174.,2.);
    let depth=jaw*arch-p.y;
    let fang=1.-smoothstep(0.,0.89,abs(k-3.));
    let h=(42.+sin(i*17.+upper)*8.+fang*36.)*clamp(jaw/70.,0.56,1.);
    let a=clamp(depth/h,0.,1.);
    let dx=(fract(u)-0.5)*29.+a*a*(3.+fang*6.);
    let d=max(abs(dx)-(14.*(1.-a*a)+0.4),max(depth-h,-depth-4.));
    let root=smoothstep(0.,0.52,a);
    let ridge=glow(dx+4.-3.*a,3.);
    var c=mix(vec3<f32>(0.20,0.013,0.026),vec3<f32>(1.,0.68,0.31),root);
    c*=0.46+0.55*ridge+0.34*a;
    c+=vec3<f32>(1.,0.85,0.58)*(0.57*ridge+0.52*pow(a,4.));
    return vec4<f32>(c,mask(d)*(1.-smoothstep(150.,158.,x)));
}
fn claw(p:vec2<f32>,side:f32,palm:vec2<f32>,t:f32,alive:f32)->vec4<f32>{
    let q=vec2<f32>(side,1.)*(p-palm);
    let arm=vec2<f32>(side,1.)*p;
    let origin=vec2<f32>(155.,-57.);
    let end=palm*vec2<f32>(side,1.);
    let mid=(origin+end)*0.5+vec2<f32>(68.,-58.+12.*sin(7.*t));
    var tendon=1000.;
    var prev=origin;
    var knuckle=1000.;
    for(var i=1;i<=7;i++){
        let u=f32(i)/7.;
        let cur=mix(mix(origin,mid,u),mix(mid,end,u),u);
        let width=9.+3.*sin(u*12.+t*5.);
        tendon=min(tendon,segment(arm,prev,cur,width+3.,width));
        knuckle=min(knuckle,length(arm-cur)-width*0.75);
        prev=cur;
    }
    var d=length(q*vec2<f32>(0.91,1.))-25.;
    for(var i=0;i<4;i++){
        let k=f32(i);
        let a=vec2<f32>(k*10.-12.,10.);
        let b=a+vec2<f32>(k*5.-6.,24.+5.*sin(7.*t+k));
        let c=b+vec2<f32>(-7.+k*2.,12.+6.*sin(k));
        let tip=c+vec2<f32>(-7.,-4.);
        d=min(d,min(segment(q,a,b,6.,4.),min(segment(q,b,c,4.,2.6),segment(q,c,tip,2.6,0.2))));
    }
    d=min(d,segment(q,vec2<f32>(-13.,-6.),vec2<f32>(-29.,14.),8.,1.));
    let r=length(q);
    let light=glow(d,2.)+0.25*glow(d,10.);
    let vein=glow(tendon+9.+4.*sin(0.07*arm.x+t*8.+0.05*arm.y),2.);
    let pulse=glow(r-12.-2.*sin(10.*t),1.5)+glow(r,6.);
    let col=mint*(0.9*light+0.40*glow(tendon,3.)+0.35*vein+0.25*mask(d)+0.22*glow(knuckle,2.))
        +vec3<f32>(0.82,1.,1.)*(pulse+glow(r,3.));
    let alpha=max(0.83*mask(d),max(0.49*glow(tendon,10.),min(1.,light)));
    return vec4<f32>(col,alpha)*alive;
}

@fragment
fn fragment(in:VertexOutput)->@location(0) vec4<f32>{
    let v=in.world_position.xy-gate.xy;
    let axis=gate.zw;
    let across=vec2<f32>(axis.y,-axis.x);
    let p=vec2<f32>(dot(v,across),dot(v,axis));
    let snap=timing.y;
    let t=timing.x+snap*2.5;
    let close=snap*smoothstep(0.,0.12,timing.x);
    let open=smoothstep(0.,0.33,t)*(1.-close);
    let fade=smoothstep(0.,0.17,t)*(1.-snap*smoothstep(0.21,0.62,timing.x));
    let jaw=28.+open*(105.+6.*sin(t*6.));
    let r=length(p);
    let a=atan2(p.y+0.001,p.x);
    let side=vec2<f32>(abs(p.x),p.y);
    let warp=vec2<f32>(cos(a*3.-t*4.),sin(a*2.+t*5.));
    let cloud=smoke(p/81.+warp*0.39-vec2<f32>(0.,t));
    let flames=smoke(p/vec2<f32>(30.,52.)+vec2<f32>(cloud*4.,-t*3.1));
    let ring=length(p*vec2<f32>(1.,1.09))+(0.52-cloud)*97.;
    let inferno=(flames*1.27+cloud*0.72)*glow(ring-194.,41.);
    var col=fire(inferno)+red*0.21*glow(r-176.,83.);
    let head=length(side*vec2<f32>(1.,0.96))-188.+cloud*9.;
    // Ridged horns above each temple.
    let hy=clamp((side.y-95.)/175.,0.,1.);
    let horn=max(abs(side.x-134.-70.*sin(hy*2.15))-42.*(1.-hy),max(95.-side.y,side.y-269.));
    let stone=min(head,horn);
    let vein=glow(cloud+0.2*flames-0.72,0.014);
    let basalt=coal+red*(0.085*flames+0.3*vein+0.2*glow(stone,11.))
        +orange*(glow(stone,2.)*0.72+0.08*glow(horn,9.)*(1.+sin(p.y*0.55)));
    col=mix(col,basalt,mask(stone));
    let arch=1.-0.56*pow(side.x/174.,2.);
    let mouth=max(abs(p.y)-jaw*arch,side.x-153.);
    let swirl=sin(6.*a+r*0.068+t*6.+cloud*4.);
    let throat=coal*0.44+fire((0.12+0.41*cloud+0.18*swirl)*smoothstep(10.,115.,r))*open;
    col=mix(col,throat,mask(mouth));
    col+=red*(glow(mouth,8.)*0.55+glow(mouth-8.,2.)*0.44);
    let top=teeth(p,jaw,1.);
    let bottom=teeth(vec2<f32>(p.x,-p.y),jaw,0.);
    col=mix(mix(col,bottom.rgb,bottom.a),top.rgb,top.a);
    let eye=side-vec2<f32>(91.,jaw*0.62+62.);
    let socket=length(vec2<f32>(eye.x*0.38,eye.y-eye.x*0.38))-13.;
    col=mix(col,coal,mask(socket-6.))+red*glow(socket,13.);
    col+=hot*(mask(socket)+0.53*glow(socket,3.))*(1.-0.96*glow(eye.x,2.5));
    // Hot cinders rising from the inferno.
    let cell=(p+vec2<f32>(17.*sin(t*4.+p.y*0.025),-126.*t+48.*sin(0.03*p.x)))/28.;
    let seed=hash(floor(cell));
    let spark=vec2<f32>(0.16+seed*0.68,0.2+hash(floor(cell)+22.)*0.6);
    let ember=length((fract(cell)-spark)*vec2<f32>(34.,20.));
    col+=mix(orange,hot,seed)*glow(ember,0.95)*smoothstep(0.34,1.,seed)*glow(r-212.,64.);
    // A pilot drawn over the maw needs contrast against the teeth.
    let victim=(hands.xy+hands.zw)*0.5+axis*62.;
    col*=1.-0.83*glow(length(v-victim),32.);
    var alpha=max(mask(stone),min(1.,max(col.r,col.g)));
    let grip=(1.-snap*smoothstep(0.,0.22,timing.x))*smoothstep(0.,0.12,t);
    for(var i=0;i<2;i++){
        let hand=select(hands.xy,hands.zw,i==1);
        let h=claw(p,select(1.,-1.,i==1),vec2<f32>(dot(hand,across),dot(hand,axis)),t,grip);
        col=col*(1.-h.a)+h.rgb;
        alpha=max(alpha,h.a);
    }
    let flash=snap*glow(r-520.*timing.x,12.)*(1.-smoothstep(0.17,0.58,timing.x));
    col+=mix(orange,mint,timing.z)*flash+hot*timing.w*glow(timing.x-0.1,0.056)*glow(p.y,16.);
    let power=max(alpha,min(1.,max(col.g,col.r)));
    return vec4<f32>(col/max(power,0.001),power*fade);
}
