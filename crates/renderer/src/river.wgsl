// The colour/depth pair contains only opaque surfaces and distant sky.
@group(0) @binding(22) var river_scene:texture_2d<f32>;
@group(0) @binding(23) var river_depth:texture_depth_2d;
struct RiverBack{
    @location(0) color:vec4f,
    @builtin(frag_depth) z:f32,
}
fn river_z(z:f32)->f32{
    return metre/max(1e-7,frame.inv_vp[3].w+z*frame.inv_vp[2].w);
}
fn ray_depth(uv:vec2f)->f32{
    return river_z(textureLoad(river_depth,clamp(vec2i(uv*frame.screen.xy),vec2i(0),vec2i(frame.screen.xy)-1),0));
}
fn outside_screen(p:vec2f)->bool{return any(abs(p-0.5)>vec2f(0.4998));}
fn in_water(c:vec3f,d:f32,dye:f32,illuminance:f32)->vec3f{
    let transmission=exp(-max(0.,d)*(vec3f(0.764,0.314,0.256)+vec3f(2.42,3.8,4.84)*dye));
    let suspension=mix(vec3f(0.007,0.049,0.044),vec3f(0.28,0.182,0.067),dye*0.72);
    return mix(suspension*illuminance*day(),c,transmission);
}
@fragment fn river_background(@builtin(position)pix:vec4f)->RiverBack {
    let ij=vec2i(pix.xy);
    let z=textureLoad(river_depth,ij,0);
    var c=textureLoad(river_scene,ij,0);
    if region.sky.y>0. {
        c=vec4f(in_water(c.rgb,min(50.,river_z(z)),0.,0.74),1.);
    }
    return RiverBack(c,z);
}
// Analytic gradient of band-limited value noise for short capillary ripples.
fn ripples(p:vec2f)->vec2f{
    let i=floor(p);let f=fract(p);
    let u=f*f*(3.-2.*f);
    let a=hash(i);let b=hash(i+vec2f(1.,0.));
    let c=hash(i+vec2f(0.,1.));let d=hash(i+1.);
    let k=a-b-c+d;
    return (6.*f*(1.-f))*(vec2f(b-a,c-a)+k*u.yx);
}
fn river_reflect(p:vec3f,r:vec3f,far_color:vec3f,dist:f32)->vec3f{
    // March in eye depth, refining the first crossing of a visible surface.
    // Rays leaving the image use a hemisphere occluded by distant trees.
    let z=dot(p-frame.eye.xyz*metre,region.forward.xyz);
    var start=0.052+dist*0.004;
    var step=0.073+dist*0.005;
    let clip=frame.vp*vec4f(p/metre,1.);
    let velocity=frame.vp*vec4f(r/metre,0.);
    let rate=dot(r,region.forward.xyz);
    for(var i=0;i<24;i++){
        let finish_t=start+step;
        let c=clip+velocity*finish_t;
        let uv=projected(c);
        if outside_screen(uv)||c.w<0.01{break;}
        let sampled=ray_depth(uv);
        let diff=z+finish_t*rate-sampled;
        if diff>0. && diff<0.25+step*1.53 && sampled>z-0.06 {
            var a=start;
            var b=finish_t;
            for(var k=0;k<4;k++){
                let half_t=0.5*(a+b);
                let coord=projected(clip+velocity*half_t);
                if z+half_t*rate>ray_depth(coord){b=half_t;}else{a=half_t;}
            }
            let at=projected(clip+velocity*b);
            let edge=min(at,1.-at);
            // Reject a jump onto an unrelated foreground silhouette after
            // the refinement, even if the coarse step spanned both depths.
            let error=abs(z+b*rate-ray_depth(at));
            let tolerance=0.045+0.006*z+0.08*step;
            let confidence=(1.-smoothstep(tolerance,3.*tolerance,error))*
                smoothstep(0.,0.071,min(edge.x,edge.y))*smoothstep(0.04,0.27,b);
            let color=textureSampleLevel(river_scene,lin,at,0.).rgb;
            return mix(far_color,color,confidence);
        }
        start=finish_t;
        step*=1.229;
    }
    return far_color;
}

@fragment fn river_color(i:View)->@location(0) vec4f {
    let p=i.pos;
    let exact=i.tint.z>0.5;
    let xy=p.xy;
    let edge=margin(xy);
    let foot=max(length(dpdx(p)),length(dpdy(p)));
    if !exact && region.shore.w>0.5 && edge> -15.1 {discard;}
    let coarse=heights(xy);
    let regional=travelling(xy);
    var depth=coarse.y-coarse.x;
    if depth>0. {depth+=regional.field.x;}
    var foam=regional.field.w;
    var sediment=0.;
    let ocean=1.-smoothstep(0.02,0.36,coarse.y);
    var velocity=vec2f(-0.88,0.)*(1.-ocean)+regional.field.yz;
    var slope=regional.slope;
    let t=region.size.w;
    let v=frame.eye.xyz*metre-p;
    let dist=length(v);
    let view=v/max(dist,0.001);
    if exact {
        let water=zone(xy,flow_offset);
        let flow=zone(xy,speed_offset);
        let side=max(0.,abs(bank(xy).x)-half_shore.x);
        let influence=smoothstep(-16.5,0.,edge)*mix(smoothstep(-1.54,0.,edge),1.-smoothstep(0.,6.,side),ocean);
        depth=mix(p.z-coarse.x,water.y,smoothstep(-0.54,0.,edge));
        foam=mix(foam,water.z,influence);
        sediment=clamp(water.w*13.,0.,1.);
        velocity=mix(velocity,flow.xy,influence);
        let d=vec2f(0.08,0.);
        let hx=zone(xy-d,flow_offset).x-zone(xy+d,flow_offset).x;
        let hy=zone(xy-d.yx,flow_offset).x-zone(xy+d.yx,flow_offset).x;
        slope=mix(slope,clamp(vec2f(hx,hy)/0.16,vec2f(-0.79),vec2f(0.79)),influence);
    }
    if depth<0.0014 {discard;}
    let uv=i.clip.xy/frame.screen.xy;
    let speed=length(velocity);
    let flow=velocity*(0.175+0.12*noise(xy*0.41));
    let q=xy+vec2f(0.07*noise(xy*1.25+t*0.09),0.04*noise(xy*2.7-t*0.18));
    let capillary=ripples(q*vec2f(3.9,1.52)-t*vec2f(-1.07,0.246)-flow*0.48)
        +ripples(q.yx*vec2f(3.4,6.2)+t*vec2f(0.91,1.4)-flow.yx).yx*0.71
        +ripples(xy*vec2f(14.1,8.1)+t*vec2f(2.27,-1.2)-flow*1.51)*0.43
        +ripples(xy*vec2f(34.1,27.1)+t*vec2f(1.,-2.1))*0.17;
    let breeze=length(region.weather.xy);
    let rain=region.climate.y;
    slope+=capillary*(0.016+min(2.4,speed)*0.016+0.004*breeze)*(1.-smoothstep(20.,127.,dist)*0.79);
    if ocean>0.01{
        let d=vec2f(0.061,0.);
        let h=offshore_waves(xy,t);
        let swell=(h-vec2f(offshore_waves(xy+d,t),offshore_waves(xy+d.yx,t)))/d.x;
        let deep=smoothstep(0.05,1.,depth);
        let distance_fade=exp(-0.009*dist);
        slope+=ocean*deep*(swell*0.76+ripples(xy*0.574-t*0.4)*0.046)*distance_fade;
        slope+=ripples(xy*vec2f(1.58,0.57)+noise(xy*0.22)-t*0.54)*0.074*deep*exp(-0.0031*dist);
    }
    if rain>0. {slope+=ripples(xy*43.+t*13.)*rain*0.056;}
    slope*=mix(1.,0.06,smoothstep(0.13,3.8,foot));
    let n=normalize(vec3f(slope,1.));
    let ray=reflect(-view,n);
    let incidence=clamp(dot(n,view),0.,1.);
    let shade=forest_light(p,vec3f(0.,0.,1.),1.);
    let z=max(0.01,dot(-v,region.forward.xyz));
    let offset=slope*vec2f(0.127,-0.152)+vec2f(0.,0.028);
    var sample_uv=uv+offset*min(1.05,depth)*min(1.,7.4/z);
    if outside_screen(sample_uv) || ray_depth(sample_uv)<z+0.003 {sample_uv=uv;}
    let bed=textureSampleLevel(river_scene,lin,sample_uv,0.).rgb;
    let path=clamp((ray_depth(sample_uv)-z)*dist/max(z,0.1),0.001,depth*2.25+0.08);
    let light=0.32+0.95*shade;
    var transmitted=in_water(bed,path,sediment,light);
    let cover0=textureSampleLevel(cover,lin,map_uv(xy+ray.xy*7.7),0.).r;
    let cover1=textureSampleLevel(cover,lin,map_uv(xy+ray.xy*15.3),0.).r;
    let cover2=textureSampleLevel(cover,lin,map_uv(xy+ray.xy*25.4),0.).r;
    let shaded=max(max(cover0,cover1),cover2);
    let forest=smoothstep(0.048,0.78,shaded+noise((xy+ray.xy*15.3)*2.1)*0.28)*(1.-ocean);
    let vault=mix(air(ray)*vec3f(0.44,0.59,0.75),vec3f(0.031,0.068,0.023)*day(),forest);
    let reflection=river_reflect(p+vec3f(0.,0.,0.022),ray,vault,dist);
    let fresnel=0.021+0.938*pow(1.-incidence,5.);
    let glint=clamp(dot(ray,frame.sun.xyz),0.,1.);
    let spec=pow(glint,670.)*1.03+pow(glint,3684.)*6.6;
    var color=mix(transmitted,reflection,fresnel)+spec*direct_sun(p)*shade;
    if region.sky.y>0. {
        let total=1.-smoothstep(0.604,0.71,-dot(view,n));
        color=in_water(mix(air(-view),bed,total),dist,0.,0.84);
    }
    if foam>0.001 {
        let steep=smoothstep(0.045,0.54,1.-n.z);
        let line=1.-smoothstep(0.003,0.065,depth);
        let power=min(1.,foam*(0.913+0.12*line)+0.4*steep*foam);
        let phase=fract(t*0.82);
        let stretch=velocity*(0.43/(1.+0.66*speed));
        let base=xy+vec2f(0.56,0.23)*p.z+0.015*capillary+0.063*ripples(vec2f(p.z*6.8,xy.y*3.+t*1.52));
        let a=foam_cells(base-stretch*(phase-0.5),power,foot);
        let b=foam_cells(base-stretch*(fract(phase+0.5)-0.5),power,foot);
        let bubbles=mix(a,b,abs(phase*2.-1.));
        let suds=vec3f(0.154,0.202,0.24)*day()+direct_sun(p)*shade*(0.051+0.378*max(0.,dot(n,frame.sun.xyz)));
        let milky=vec3f(0.116,0.239,0.252)*day()*light;
        color=mix(mix(color,milky,power*0.43),suds,bubbles*0.91);
    }
    if exact && depth<0.043 {
        let toe=noise(xy*21.+capillary*0.35);
        let alpha=smoothstep(0.0015,0.009+0.015*toe,min(depth,max(0.,ray_depth(uv)-z)));
        color=mix(textureSampleLevel(river_scene,lin,uv,0.).rgb,color,alpha);
    }
    let final_color=atmosphere_at(p,color);
    return vec4f(select(final_color,0.5+0.5*n,frame.flags.x==2u),1.);
}

@vertex fn wild_packet_quad(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{
    let a=shore_data[grain_offset+j*2u];
    let b=shore_data[grain_offset+j*2u+1u];
    let st=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(-1.,1.),vec2f(-1.,1.),vec2f(1.,-1.),vec2f(1.,1.))[i];
    let up=cross(region.right.xyz,region.forward.xyz);
    let p=a.xyz+(region.right.xyz*st.x+up*st.y)*a.w;
    return View(frame.vp*vec4f(p/metre,1.),p,-region.forward.xyz,st,b);
}
@fragment fn packet_color(i:View)->Lit{
    let up=cross(region.right.xyz,region.forward.xyz);
    let st=i.uv;
    let h=dot(st,st);
    let a=sample_ground(16,st*0.061+i.tint.y);
    if h>0.921+0.12*a.h{discard;}
    let n=normalize(region.right.xyz*st.x+up*st.y+i.n*sqrt(max(0.001,1.-h))+vec3f(a.normal*0.18,0.));
    let sun=forest_light(i.pos,n,1.);
    if i.tint.w>1.5 {
        let v=normalize(frame.eye.xyz*metre-i.pos);
        let glint=pow(max(0.,dot(reflect(-v,n),frame.sun.xyz)),61.);
        let foam=vec3f(0.13,0.19,0.23)*day()+direct_sun(i.pos)*sun*vec3f(1.,0.992,0.953)*(0.35+glint*3.1);
        return finish(i.pos,foam*(0.66+i.tint.y*0.71));
    }
    let c=shade_floor(i.pos,n,a.albedo*(1.-0.5*i.tint.x),a.ao,a.r,sun,1.);
    return finish(i.pos,c);
}
