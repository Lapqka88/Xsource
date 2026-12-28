// Three vec4 records per instance. Billboards bound individual gas volumes,
// rays stop at opaque geometry, including the terrain and moving water.
struct Parcel { pos:vec4f, speed:vec4f, clock:vec4f }
@group(0) @binding(1) var<storage,read> parcels:array<Parcel>;
@group(0) @binding(2) var field_depth:texture_depth_2d;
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
        if kind==1 {extent.y*=1.31;}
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
    if kind>=9 {
        across=f.clock.xyz;
        along=cross(f.speed.xyz,across);
    }
    let p=center+across*uv.x*extent.x+along*uv.y*extent.y;
    return Burst(frame.vp*vec4f(p/0.0254,1.),uv,p,center,extent,id);
}
fn vapour(q:vec3f,phase:f32)->f32{
    let st=q.xy+q.z*vec2f(0.46,-0.73);
    let n=noise(st*2.7+phase);
    let curl=vec2f(n,-n)*1.13;
    return n*0.51+noise(st*5.9+curl-phase)*0.26+noise(st*15.+curl)*0.15+noise(st*33.-phase)*0.08;
}
@fragment fn burst_fragment(i:Burst)->@location(0) vec4f{
    let d2=dot(i.uv,i.uv);
    if d2>=1. {discard;}
    let f=parcels[i.id];
    let kind=i32(f.speed.w);
    let scene_z=ao_depth(field_depth,vec2i(i.clip.xy),vec2i(textureDimensions(field_depth))-1);
    let gap=(scene_z-1./i.clip.w)*0.0254;
    if kind>=9 {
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
    if kind<4 {
        let span=sqrt(1.-d2);
        let reach=clamp(gap/i.extent.x,-span,span);
        if reach<=-span {discard;}
        // Integrate three slices through the turbulent cloud chord.
        var density=0.;
        let flow=vec2f(phase,phase*0.69-f.clock.x*0.35);
        for(var k=0;k<3;k++){
            let z=mix(-span,reach,(f32(k)+0.5)/3.);
            let coord=vec3f(i.uv+flow,z+phase*0.447);
            let turbulent=vapour(coord,f.clock.x*0.41);
            density+=max(0.,turbulent*1.52-0.18-(d2+z*z)*0.57);
        }
        let optical=density*(span+reach)*0.49*smoothstep(0.,0.26,1.-d2);
        let facing=clamp(dot(normalize(i.plane-i.center+vec3f(0.0001)),frame.sun.xyz),-1.,1.);
        let sky=0.36+0.64*max(0.,frame.sun.z);
        let scatter=(0.91+0.53*facing)*(1.-0.5*min(1.,optical))*sky;
        let fire=kind==1;
        a=1.-exp(-optical*fade*select(1.47,3.8,fire));
        tint=vec3f(0.122,0.103,0.088)*scatter;
        if kind==0 {
            tint+=vec3f(1.13,0.244,0.032)*exp(-f.clock.x*5.)*optical;
            tint+=vec3f(0.056,0.068,0.09)*age;
        }
        if kind==2 {tint=vec3f(0.47,0.326,0.19)*scatter;a*=0.73;}
        if kind==3 {
            tint=vec3f(0.71,0.877,1.)*(0.78+0.34*facing+0.51*noise(i.uv*16.+phase));
            a*=0.39+0.43*noise(i.uv*67.+phase);
        }
        if fire {
            let heat=clamp(0.79*optical+0.51*fade-0.43*age,0.,1.);
            tint=mix(vec3f(0.61,0.052,0.005),vec3f(5.41,1.23,0.073),heat);
            tint+=vec3f(5.,3.6,1.72)*pow(heat,5.);
        }
    }else{
        if gap<0. {discard;}
        a=smoothstep(0.,0.33,1.-d2)*smoothstep(0.,0.33,fade);
        if kind==4 || kind==7 {
            a*=pow(1.-d2,2.)*smoothstep(-1.,0.42,i.uv.y);
            a*=smoothstep(0.45,1.4,distance(i.center,frame.eye.xyz*0.0254));
            tint=vec3f(7.8,2.11,0.14)+vec3f(7.,4.,1.)*(1.-d2);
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
            a=(0.32*ring+exp(-d2*4.3)*0.43)*fade*fade;
            tint=mix(vec3f(1.09,0.91,0.76),vec3f(14.,6.,2.),pow(fade,5.));
        }
    }
    return vec4f(tint*a,a);
}
