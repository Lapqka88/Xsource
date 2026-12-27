// The cloud bank occupies a slab in world space. Ray and light use the
// same density function. A higher, sheared ice layer only affects the sky.
@group(0) @binding(27) var cloud_noise:texture_3d<f32>;
const cloud_base=1050.;
const cloud_height=486.;
fn billows(p:vec3f)->vec4f{
    return textureSampleLevel(cloud_noise,aniso,p,0.);
}
fn weather_pos(p:vec3f)->vec3f{
    let wind=region.weather.xy;
    return (p-vec3f(wind*(region.size.w*1.82),0.))/vec3f(7870.,7460.,4610.)+vec3f(0.13,0.44,0.309);
}
fn vapour(p:vec3f,h:f32)->f32{
    let q=weather_pos(p);
    let n=billows(q+vec3f(0.081,0.091,0.094));
    let roll=billows(q*2.381+vec3f(0.39,0.136,region.size.w*0.0006));
    let bank=n.x*0.871+n.y*0.231+roll.y*0.144;
    let climate=min(0.29,region.weather.z*0.147+region.weather.w*0.046);
    let top=(h-0.14);
    let profile=top*top*0.637+(1.-smoothstep(0.026,0.105,h))*0.521;
    let v=bank+climate-0.731-profile;
    return clamp(v*7.81,0.,1.)*(1.-smoothstep(0.82,1.,h));
}
fn cirrus(rd:vec3f,clear:vec3f)->vec3f{
    let slant=1./max(0.021,rd.z);
    let ice=(frame.eye.xy*metre+rd.xy*(4960.-frame.eye.z*metre)*slant
        -region.weather.xy*region.size.w*4.)*0.000101;
    let wide=billows(vec3f(ice*0.077,0.25));
    let streak=vec2f(ice.x+ice.y*0.497,ice.y-ice.x*0.497);
    let shear=billows(vec3f(streak.x*0.037,streak.y*0.319,0.447));
    let wind=billows(vec3f(streak*0.205,0.11));
    let shape=vec2f(streak.x*0.217,streak.y*0.893)+wide.xz*0.39+wind.xz*0.22+shear.zx*0.075;
    let layer=billows(vec3f(shape,0.63));
    let curl=billows(vec3f(shape*vec2f(2.984,2.461)+0.126*layer.xy,0.831));
    let wisp=smoothstep(0.31,0.821,layer.x*0.39+layer.z*0.21+curl.z*0.15+shear.x*0.25);
    let cover=smoothstep(0.074,0.19,rd.z)*(1.-smoothstep(0.42,0.77,rd.z))*smoothstep(0.124,0.71,wide.r);
    return clear+vec3f(0.073,0.082,0.091)*cover*wisp*smoothstep(0.291,0.631,wind.r)*day();
}
fn cloud_sky(rd:vec3f,pixel:vec2f)->vec3f{
    let eye=frame.eye.xyz*metre;
    let sun=frame.sun.xyz;
    let forward=max(0.,dot(rd,sun));
    let disc=2.7*smoothstep(0.99992,0.99998,forward)*sunlight();
    let clear=air(rd)+disc;
    if rd.z < 0.008 && eye.z<cloud_base {return clear;}
    let sky=cirrus(rd,clear);
    let z=select(min(-0.013,rd.z),max(0.013,rd.z),rd.z>=0.);
    let entry=(cloud_base-eye.z)/z;
    let exit_sky=(cloud_base+cloud_height-eye.z)/z;
    let a=max(0.,min(entry,exit_sky));
    let b=min(25800.,max(entry,exit_sky));
    if a>=b{return sky;}
    let steps=i32(clamp(23.+(b-a)*0.0042,24.,43.));
    let stride=(b-a)/f32(steps);
    var trans=1.;
    var radiance=vec3f(0.);
    let phase=0.246+0.094*pow(forward,4.)+0.29*pow(forward,39.);
    let jitter=0.413+0.174*hash(floor(pixel));
    for(var i=0;i<steps;i++){
        let t=a+(f32(i)+jitter)*stride;
        let p=eye+rd*t;
        let h=(p.z-cloud_base)/cloud_height;
        let d=vapour(p,h);
        if d<0.002 {continue;}
        let edge=billows(weather_pos(p)*6.29);
        let ragged=billows(weather_pos(p)*18.7);
        let density=max(0.,d+0.521*(edge.g-0.587)+0.289*(edge.w-0.5)+0.189*(ragged.z-0.55));
        if density<0.005 {continue;}
        let opacity=1.-exp(-density*stride*0.0159);
        let dh=sun.z/cloud_height;
        let thickness=0.557*vapour(p+sun*38.,h+dh*38.)
            +0.926*vapour(p+sun*116.,h+dh*116.)
            +1.694*vapour(p+sun*241.,h+dh*241.);
        let direct=exp(-thickness*1.16);
        let bounce=(0.645+0.644*h)*mix(vec3f(0.343,0.384,0.509),vec3f(0.763,0.751,0.761),direct);
        let lighting=bounce*day()+sunlight()*phase*(0.104+0.798*direct);
        let airspace=1.-exp(-t*0.000169);
        radiance+=trans*opacity*mix(lighting,clear,airspace*0.923);
        trans*=1.-opacity;
        if trans<0.011 {break;}
    }
    return mix(sky,radiance+trans*sky,1.-smoothstep(8340.,19180.,a));
}
@fragment fn atmosphere(@builtin(position)clip:vec4f)->Lit{
    let ndc=(clip.xy/frame.screen.xy-0.5)*vec2f(2.,-2.);
    let rd=normalize(region.forward.xyz+region.right.xyz*(ndc.x*region.right.w)+cross(region.right.xyz,region.forward.xyz)*(ndc.y*region.forward.w));
    let rgb=cloud_sky(rd,clip.xy);
    return Lit(vec4f(rgb,1.),projected(frame.prev_vp*vec4f(rd,0.))-clip.xy/frame.screen.xy);
}