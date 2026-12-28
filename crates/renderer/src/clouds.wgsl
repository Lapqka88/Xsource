// A world-space cloud field. Four optical-depth intervals along each
// sunlight ray are shared between the cloud march and receivers on land.
@group(0) @binding(27) var cloud_noise:texture_3d<f32>;
@group(0) @binding(32) var daylight_map:texture_2d<f32>;
const light_span=14336.;
fn cloud_base()->f32{return 988.-416.*region.climate.w;}
fn cloud_height()->f32{return 504.+716.*region.climate.w;}
fn billows(p:vec3f)->vec4f{
    return textureSampleLevel(cloud_noise,aniso,p,0.);
}
fn wind_shear(p:vec3f,h:f32)->vec3f{
    let t=region.size.w;
    let offset=region.windfield.xy*2.08;
    let lean=vec2f(127.,54.)*h*h;
    let seed=region.windfield.z;
    let q=vec3f(p.xy-offset-lean,p.z-t*0.84);
    return q/vec3f(4660.,3980.,3540.)+vec3f(0.13,0.44,0.309)+seed*vec3f(0.833,0.432,0.131);
}
// A regional envelope, convective cells, smaller lobes advected upward,
// and a flat condensation level with rounded tops of varying height.
fn vapour(q:vec3f,h:f32)->f32{
    let front=billows(vec3f(q.xy*0.381,0.125)).r;
    let column=billows(q+vec3f(0.081,0.091,0.094));
    let roll=billows(q*2.49+vec3f(0.39,0.136,-region.size.w*0.00059));
    let bank=column.x*0.912+column.y*0.27+roll.y*0.187+front*0.251;
    let wet=region.climate.w;
    let skirt=h+(column.b-0.5)*(0.054+wet*0.126)+(roll.a-0.5)*0.043;
    let head=max(0.,h-0.193-0.092*wet);
    let shape=head*head*(1.235-0.808*wet)+(1.-smoothstep(0.026,0.129,skirt))*0.592;
    let density=bank-0.957+wet*0.48-shape;
    return clamp(density*4.33,0.,1.142)*smoothstep(0.,0.046,h)*(1.-smoothstep(0.891,1.,h));
}
fn breaks(q:vec3f,d:f32)->f32{
    let rip=billows(q*6.43+vec3f(0.1,0.,-region.size.w*0.00189));
    let curl=billows(q*17.64+rip.rbg*0.053);
    let edges=0.56*(rip.y-0.55)+0.255*(rip.x-0.58)+0.229*(curl.y-0.562)+0.104*(curl.b-0.579);
    return max(0.,d+edges*min(1.,d*3.9));
}
fn sun_slope()->vec2f{return frame.sun.xy/max(0.134,frame.sun.z);}
fn cloud_uv(p:vec3f)->vec2f{return (p.xy-p.z*sun_slope())/light_span+0.5;}
@fragment fn weather_light(@builtin(position)clip:vec4f)->@location(0) vec4f{
    let ground=(clip.xy/region.weather.w-0.5)*light_span;
    var layers=vec4f(0.);
    for(var i=0u;i<16u;i++){
        let h=(f32(i)+0.5)/16.;
        let z=cloud_base()+h*cloud_height();
        let p=vec3f(ground+z*sun_slope(),z);
        layers[i/4u]+=max(0.,vapour(wind_shear(p,h),h)-0.055)*0.25;
    }
    return layers;
}
fn sun_thickness(uv:vec2f,h:f32)->f32{
    let path=textureSampleLevel(daylight_map,lin,uv,0.);
    let above=clamp(vec4f(1.,2.,3.,4.)-h*4.,vec4f(0.),vec4f(1.));
    return dot(path,above)*0.25*cloud_height()/max(0.134,frame.sun.z);
}
fn direct_sun(p:vec3f)->vec3f{
    let uv=cloud_uv(p);
    let h=(p.z-cloud_base())/cloud_height();
    let optical=sun_thickness(uv,h);
    let t=max(abs(uv.x-0.5),abs(uv.y-0.5));
    let shadow=mix(exp(-0.0134*optical),0.73*(1.-region.climate.w),smoothstep(0.476,0.499,t));
    let daylight_at=mix(0.282-0.21*region.climate.w,1.,shadow)*(1.-0.33*region.climate.x);
    return sunlight()*mix(1.,daylight_at,f32(frame.flags.y));
}
// Wind-stretched ice crystals above the low clouds. The distortion varies
// more slowly along the prevailing wind, preserving long feathered wisps.
fn cirrus(rd:vec3f,clear:vec3f)->vec3f{
    if rd.z<=0.024 {return clear;}
    let eye=frame.eye.xyz*metre;
    // Intersect a curved high layer so wisps near the horizon do not
    // converge into radial bands. Coordinates remain anchored to the sky.
    let vertical=sqrt(rd.z*rd.z+0.095);
    let plane=(eye.xy+rd.xy*(5150.-eye.z)/vertical-region.windfield.xy*4.51)*0.00011;
    let streak=vec2f(plane.x+plane.y*0.523,plane.y-plane.x*0.523);
    let wide=billows(vec3f(streak*0.106,0.25));
    let shear=billows(vec3f(streak*vec2f(0.087,0.316),0.447));
    let shape=streak*vec2f(0.231,0.812)+wide.xz*0.243+shear.zx*0.137;
    let layer=billows(vec3f(shape,0.63));
    let curl=billows(vec3f(shape*vec2f(3.124,2.369)+0.121*layer.xy,0.831));
    let wisp=smoothstep(0.348,0.741,layer.x*0.51+layer.z*0.12+curl.z*0.19+shear.x*0.18);
    let coverage=smoothstep(0.038,0.157,rd.z)*(1.-smoothstep(0.51,0.88,rd.z))*smoothstep(0.184,0.763,wide.r);
    return mix(clear,vec3f(0.76,0.811,0.917)*daylight(),0.132*coverage*wisp*(1.-region.climate.w));
}
fn cloud_light(p:vec3f,h:f32)->f32{
    let uv=cloud_uv(p);
    let t=max(abs(uv.x-0.5),abs(uv.y-0.5));
    var optical=sun_thickness(uv,h);
    if t>0.467 {
        // Continue beyond the shadow field, where distant cells project
        // down to only a few pixels. Do not extend its edge texels.
        let sun=frame.sun.xyz;
        var fallback=0.;
        for(var i=0;i<4;i++){
            let u=f32(i);
            let d=39.+u*(51.+u*37.);
            let v=h+sun.z*d/cloud_height();
            fallback+=vapour(wind_shear(p+sun*d,v),v)*(69.+u*68.);
        }
        optical=mix(optical,fallback,smoothstep(0.467,0.496,t));
    }
    return optical;
}
fn cloud_sky(rd:vec3f,pixel:vec2f)->vec3f{
    let eye=frame.eye.xyz*metre;
    let sun=frame.sun.xyz;
    let forward=max(0.,dot(rd,sun));
    let disc=3.91*smoothstep(0.999908,0.999989,forward)*sunlight();
    let atmosphere_color=air(rd);
    let clear=atmosphere_color+disc;
    let base=cloud_base();
    if rd.z <= 0.006 && eye.z<base {return clear;}
    let height=cloud_height();
    let sky=cirrus(rd,clear);
    let z=select(min(-0.0001,rd.z),max(0.0001,rd.z),rd.z>=0.);
    let entry=(base-eye.z)/z;
    let exit_sky=(base+height-eye.z)/z;
    let a=max(0.,min(entry,exit_sky));
    let b=min(27900.,max(entry,exit_sky));
    if a>=b{return sky;}
    let steps=i32(clamp(38.+(b-a)*0.0071,40.,76.));
    let stride=(b-a)/f32(steps);
    var trans=1.;
    var radiance=vec3f(0.);
    let wet=region.climate.w;
    let storm=region.climate.z;
    let phase=0.254+0.135*pow(forward,4.)+0.388*pow(forward,31.)+1.14*pow(forward,191.);
    let jitter=0.327+0.345*fract(52.982*fract(dot(floor(pixel),vec2f(0.06711056,0.00583715))));
    for(var i=0;i<steps;i++){
        let t=a+(f32(i)+jitter)*stride;
        let p=eye+rd*t;
        let h=(p.z-base)/height;
        let q=wind_shear(p,h);
        let d=vapour(q,h);
        if d<0.003 {continue;}
        let density=breaks(q,d);
        if density<0.004 {continue;}
        let opacity=1.-exp(-density*stride*0.0146);
        let thickness=cloud_light(p,h);
        let direct=exp(-0.024*thickness);
        let scatter=exp(-0.00431*thickness);
        let bounce=mix(vec3f(0.073,0.104,0.178),vec3f(0.51,0.576,0.671),h+0.27*scatter);
        let powder=1.-exp(-3.74*density);
        let inner=bounce*daylight()*(0.917+0.248*scatter)*(1.-0.392*storm);
        let lateral=(0.056*scatter+phase*direct*0.796)*(0.819+0.435*powder);
        let flash=region.windfield.w*(0.51+3.1*exp(-length(p.xy-region.bolt.xy)*0.0021));
        let lighting=inner+sunlight()*lateral+vec3f(0.697,0.766,1.)*flash;
        let airspace=1.-exp(-t*(0.000111+wet*0.00013));
        radiance+=trans*opacity*mix(lighting,atmosphere_color,airspace*0.924);
        trans*=1.-opacity;
        if trans<0.009 {break;}
    }
    let bg=radiance+trans*sky;
    // Keep the horizon independent of the sun disc at very low angles.
    return mix(sky,bg,1.-smoothstep(9720.,21800.,a));
}
@fragment fn atmosphere(@builtin(position)clip:vec4f)->Lit{
    let ndc=(clip.xy/frame.screen.xy-0.5)*vec2f(2.,-2.);
    let rd=normalize(region.forward.xyz+region.right.xyz*(ndc.x*region.right.w)+cross(region.right.xyz,region.forward.xyz)*(ndc.y*region.forward.w));
    let rgb=cloud_sky(rd,clip.xy);
    return Lit(vec4f(rgb,1.),projected(frame.prev_vp*vec4f(rd,0.))-clip.xy/frame.screen.xy);
}
