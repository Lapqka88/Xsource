// Three vec4 records per instance. Billboards bound individual gas volumes,
// rays stop at opaque geometry, including the terrain and moving water.
struct Parcel { pos:vec4f, speed:vec4f, clock:vec4f }
@group(0) @binding(1) var<storage,read> parcels:array<Parcel>;
@group(0) @binding(2) var field_depth:texture_depth_2d;
@group(0) @binding(3) var density_field:texture_3d<f32>;
@group(0) @binding(4) var repeat_linear:sampler;
@group(0) @binding(5) var scene_color:texture_2d<f32>;
struct Burst {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) plane:vec3f,
    @location(2) center:vec3f,
    @location(3) extent:vec2f,
    @location(4) @interpolate(flat) id:u32,
}
@vertex fn burst_vertex(@builtin(vertex_index) v:u32,@builtin(instance_index) id:u32)->Burst{
    let f=parcels[id];
    let kind=i32(f.speed.w);
    let uv=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(-1.,1.),vec2f(-1.,1.),vec2f(1.,-1.),vec2f(1.,1.))[v];
    let eye=frame.eye.xyz*0.0254;
    let look=normalize(f.pos.xyz-eye+vec3f(0.00001));
    var across=normalize(cross(look,select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),abs(look.z)>0.99)));
    var along=cross(across,look);
    var center=f.pos.xyz;
    let age=f.clock.y;
    var extent=vec2f(f.pos.w);
    if kind==4 || kind==7 {extent*=mix(0.14,1.,smoothstep(0.4,4.,distance(center,eye)));}
    if kind<4 {
        extent*=0.69+sqrt(age)*select(2.42,0.87,kind==1);
        if kind==1 {
            let tongue=1.-smoothstep(0.18,0.54,f.pos.w);
            extent.y*=1.19+tongue*(0.59+f.clock.z*0.62);
            center.z+=extent.y*0.38*tongue;
        }
        if kind==3 {extent.y*=1.68;}
    }
    if kind==8 {extent*=0.12+age*7.;}
    if kind==4 || kind==6 || kind==7{
        let streak=f.speed.xyz*select(0.009,1.,kind==7);
        let lateral=streak-dot(streak,look)*look;
        if length(lateral)>0.0001 {
            along=normalize(lateral);
            across=cross(look,along);
            extent.y+=length(lateral)*0.51;
            center-=0.5*streak;
        }
    }
    if kind>=9 && kind<=12 {
        across=f.clock.xyz;
        along=cross(f.speed.xyz,across);
    }
    if kind<4 {
        // Tangent cone around a sphere enclosing the world-space ellipsoid.
        let r=max(extent.x,extent.y);
        let d=distance(eye,center);
        if d<r*1.18+0.09 {
            return Burst(vec4f(uv,0.5,1.),uv,center,center,extent,id);
        }
        let reach=r*d/sqrt(max(0.00001,d*d-r*r));
        let pt=center+reach*(across*uv.x+along*uv.y);
        return Burst(frame.vp*vec4f(pt/0.0254,1.),uv,pt,center,extent,id);
    }
    let p=center+across*uv.x*extent.x+along*uv.y*extent.y;
    return Burst(frame.vp*vec4f(p/0.0254,1.),uv,p,center,extent,id);
}
fn field(p:vec3f)->f32{
    return textureSampleLevel(density_field,repeat_linear,p,0.).x;
}
// Refract the opaque HDR scene, rejecting samples across a foreground edge.
fn deflect(pixel:vec2f, shift:vec2f, depth:f32)->vec3f{
    let dims=vec2i(textureDimensions(field_depth))-1;
    let q=clamp(pixel+shift*frame.effects.y,vec2f(0.5),vec2f(dims)+0.5);
    if ao_depth(field_depth,vec2i(q),dims)<depth {return vec3f(0.);}
    let source=textureLoad(scene_color,vec2i(pixel),0).rgb;
    return textureSampleLevel(scene_color,repeat_linear,q/frame.screen.xy,0.).rgb-source;
}

fn volume(i:Burst,f:Parcel,kind:i32,z_scene:f32)->vec4f{
    let ndc=(i.clip.xy-frame.output_jitter.zw)/frame.screen.xy*vec2f(2.,-2.)+vec2f(-1.,1.);
    let world=frame.inv_vp*vec4f(ndc,1.,1.);
    let eye=frame.eye.xyz*0.0254;
    let ray=normalize(world.xyz-world.w*frame.eye.xyz);
    let forward=dot(ray,vec3f(frame.vp[0].w,frame.vp[1].w,frame.vp[2].w));
    let size=max(i.extent.xxy,vec3f(0.0001));
    let origin=(eye-i.center)/size;
    let dir=ray/size;
    let aa=dot(dir,dir);
    let bb=dot(origin,dir);
    let disc=bb*bb-aa*(dot(origin,origin)-1.);
    if disc<=0. {discard;}
    let half_chord=sqrt(disc)/aa;
    let enter=max(0.,-bb/aa-half_chord);
    let exit=min(z_scene*0.0254/max(forward,0.01),-bb/aa+half_chord);
    if exit<=enter {discard;}
    let age=f.clock.y;
    let fade=1.-age;
    let seed=f.clock.z*vec3f(12.83,23.07,9.47);
    let fire=kind==1;
    let steam=kind==3;
    let rain_dust=kind==2;
    let phase=f.clock.x*select(0.32,0.85,fire);
    let drift=seed-vec3f(0.11,0.08,0.31)*phase;
    let light=frame.sun.xyz;
    let mu=dot(ray,light);
    let scattering=0.72+0.36*mu*mu+0.41*max(mu,0.);
    let daylight=0.39+0.61*max(light.z,0.);
    // Limit sample spacing in normalized volume coordinates. At the rim
    // and against geometry the ray often travels only a fraction of a diameter.
    let chord=(exit-enter)*sqrt(aa);
    let budget=frame.effects.x;
    let steps=clamp(i32(ceil(0.5*chord*budget)),4,i32(budget));
    let ds=(exit-enter)/f32(steps);
    let stride=chord/f32(steps);
    var trans=1.;
    var color=vec3f(0.);
    var hot=0.;
    var warp=vec2f(0.);
    for(var k=0;k<steps;k++){
        let t=enter+(f32(k)+0.5)*ds;
        let p=origin+t*dir;
        let st=p*vec3f(0.65,0.65,select(0.65,0.42,fire))+drift;
        let n=field(st);
        let rolls=field(st*2.72+vec3f(n*0.43,-n*0.51,phase*0.22));
        let plume=0.66*n+0.34*rolls;
        var rim=dot(p,p);
        if fire {
            let tongue=1.-smoothstep(0.17,0.45,f.pos.w);
            let sway=clamp(f.speed.xy*0.16,vec2f(-0.39),vec2f(0.39))*tongue;
            let bend=(vec2f(n-0.49,rolls-0.51)*(0.96+0.71*tongue)-sway)*(p.z+0.88);
            let wick=(p.xy+bend)*(1.+0.64*max(p.z+0.31,0.));
            rim=max(rim*0.81,dot(wick,wick)+p.z*p.z);
        }
        let turbulence=plume-0.48;
        let voids=smoothstep(0.21,0.53,plume);
        let rho=max(0.,0.74-rim+1.85*turbulence)*voids*(1.-smoothstep(0.66,1.,rim));
        if rho<0.002 {continue;}
        let blocking=field(st+light*0.21);
        let shadow=exp(-max(0.,blocking-0.25)*(1.04-dot(light,p))*3.5);
        let scatter=(0.35+0.91*shadow)*scattering*daylight;
        var albedo=vec3f(0.122,0.118,0.112)*scatter;
        var extinction=2.32;
        if kind==0 {
            albedo+=vec3f(1.31,0.28,0.039)*(exp(-f.clock.x*6.1)+f.clock.w*0.68)*rho;
            albedo+=vec3f(0.063,0.077,0.096)*age;
        }else if rain_dust {
            albedo=vec3f(0.51,0.375,0.242)*scatter;
            extinction=0.97;
        }else if steam {
            albedo=vec3f(0.68,0.84,0.98)*(0.57+scatter);
            extinction=1.4;
        }else{
            let temp=clamp(0.46*rho+0.59*fade+0.12*f.clock.w+1.31*turbulence-0.18*p.z-0.26*age,0.,1.);
            albedo=mix(vec3f(0.12,0.026,0.007),vec3f(4.49,0.75,0.055),temp*temp);
            albedo+=vec3f(5.8,3.22,0.96)*pow(temp,6.);
            extinction=3.64;
            hot+=rho*stride*temp;
            warp+=vec2f(n-0.5,rolls-0.5)*rho*stride;
        }
        let opacity=1.-exp(-extinction*rho*stride*fade);
        color+=albedo*(trans*opacity);
        trans*=1.-opacity;
        if trans<0.018 {break;}
    }
    if fire && hot>0.004 && frame.effects.y>0. {
        color+=trans*deflect(i.clip.xy,clamp(warp*18.,vec2f(-5.),vec2f(5.)),enter*forward/0.0254);
    }
    return vec4f(color,1.-trans);
}

@fragment fn burst_fragment(i:Burst)->@location(0) vec4f{
    let d2=dot(i.uv,i.uv);

    let f=parcels[i.id];
    let kind=i32(f.speed.w);
    let scene_z=ao_depth(field_depth,vec2i(i.clip.xy),vec2i(textureDimensions(field_depth))-1);
    if kind<4 {return volume(i,f,kind,scene_z);}
    if d2>=1. {discard;}
    let gap=(scene_z-1./i.clip.w)*0.0254;
    if kind>=9 && kind<=12 {
        // Reject foreground silhouettes, sky and fragments in front of holes.
        let view=normalize(frame.eye.xyz*0.0254-i.plane);
        let cosine=dot(view,f.speed.xyz);
        let limit=select(0.0035,0.021,kind==9)+0.09*f.pos.w;
        if cosine<=0.035 || abs(gap)*max(0.21,cosine)>limit {discard;}
        let uv=i.uv;
        let grain=noise(uv*19.7+f.clock.xy*33.);
        let lobes=noise(uv*4.2+f.clock.yz*19.);
        let dist=length(uv)+0.18*(grain-0.5)+0.31*(lobes-0.5);
        let lip=smoothstep(0.18,0.36,dist)*(1.-smoothstep(0.38,0.71,dist));
        var stain=vec3f(0.018,0.011,0.006)+vec3f(0.24,0.13,0.064)*lip*grain;
        var coverage=1.-smoothstep(0.27,0.92,dist);
        if kind==10 {
            let fibre=noise(vec2f(uv.x*2.1,uv.y*42.));
            let splinter=length(uv*vec2f(0.93,2.1))-0.32*fibre-0.11*grain;
            coverage=max(coverage,1.-smoothstep(0.25,0.49,splinter));
            stain=mix(vec3f(0.011,0.004,0.001),vec3f(0.59,0.32,0.133)*fibre,smoothstep(0.12,0.36,dist));
        }
        if kind==11 {stain=vec3f(0.011,0.012,0.014)+vec3f(0.32,0.34,0.36)*lip*grain;}
        if kind==12 {stain=vec3f(0.018,0.010,0.007)*(grain+0.17);coverage=1.-smoothstep(0.08,0.93,dist);}
        let opacity=coverage*f.clock.w*smoothstep(0.,0.17,cosine);
        return vec4f(stain*opacity,opacity);
    }
    let age=f.clock.y;
    let phase=f.clock.z*129.3;
    let fade=1.-age;
    var tint=vec3f(0.);
    var a=0.;
    var shift=vec2f(0.);
    {
        if gap<0. {discard;}
        a=smoothstep(0.,0.33,1.-d2)*smoothstep(0.,0.33,fade);
        if kind==4 || kind==7 {
            a*=pow(1.-d2,2.)*smoothstep(-1.,0.42,i.uv.y);
            a*=smoothstep(0.45,1.4,distance(i.center,frame.eye.xyz*0.0254));
            tint=vec3f(7.8,2.11,0.14)+vec3f(7.,4.,1.)*(1.-d2);
        }
        if kind==13 {
            let chip=noise(i.uv*3.8+phase);
            let heat=fade*fade*(0.76+0.24*sin(phase+f.clock.x*16.));
            a*=1.-smoothstep(0.2,0.53,d2+0.53*(chip-0.51));
            tint=vec3f(0.026,0.018,0.012)+vec3f(7.8,1.37,0.047)*heat*(0.28+chip);
        }
        if kind==5 {
            let dirt=noise(i.uv*4.+phase+f.clock.x*0.77);
            a*=1.-smoothstep(0.18,0.31,d2-0.64*dirt);
            tint=vec3f(0.092,0.053,0.029)*(0.72+0.62*i.uv.y+dirt*0.77);
        }
        if kind==6 {
            tint=vec3f(0.77,0.92,1.1)*(0.63+0.36*i.uv.y+1.6*pow(max(0.,1.-d2),6.));
            a*=0.72*(1.-d2);
        }
        if kind==8 {
            let ring=exp(-abs(sqrt(d2)-0.886)*41.);
            shift=i.uv*ring*fade*6.;
            a=(0.083*ring+exp(-d2*4.3)*0.39)*fade*fade;
            tint=mix(vec3f(1.09,0.91,0.76),vec3f(14.,6.,2.),pow(fade,5.));
        }
    }
    if kind==7 {shift=vec2f(i.uv.x,-i.uv.y)*fade*(1.-d2)*4.;}
    if dot(shift,shift)>0.01 && frame.effects.y>0. {
        return vec4f(tint*a+(1.-a)*deflect(i.clip.xy,shift,1./i.clip.w),a);
    }
    return vec4f(tint*a,a);
}
