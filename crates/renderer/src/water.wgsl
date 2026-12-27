struct Wave {
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) foam:vec3f,
}
struct Behind {
    @location(0) color:vec4f,
    @builtin(frag_depth) z:f32,
}
@vertex fn sea_quad(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
    return vec4f(f32((id<<1u)&2u)*2.-1.,f32(id&2u)*2.-1.,0.,1.);
}

fn through(c:vec3f,t:f32,dye:f32)->vec3f{
    let distance_m=max(t,0.);
    let absorb=vec3f(0.728,0.285,0.224)+vec3f(1.18,1.35,1.87)*dye;
    let transmission=exp(-absorb*distance_m);
    let deep=mix(vec3f(0.009,0.046,0.048),vec3f(0.003,0.174,0.193),noon())*(0.053+0.947*daytime());
    return mix(mix(deep,vec3f(0.31,0.184,0.092),0.66*dye),c,transmission);
}
fn linear_depth(uv:vec2f,z:f32)->vec3f {
    let a=frame.inv_vp*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),z,1.);
    return a.xyz/a.w*meter;
}
fn raw_z(uv:vec2f)->f32{
    return textureLoad(scene_depth,clamp(vec2i(uv*frame.screen.xy),vec2i(0),vec2i(frame.screen.xy)-1),0);
}
fn under_eye()->f32{
    let eye=frame.eye.xyz*meter;
    let w=sea(eye.xy);
    return select(-1.,w.x-eye.z,w.y>0.0001);
}
@fragment fn behind(@builtin(position) pix:vec4f)->Behind{
    let uv=pix.xy/frame.screen.xy;
    let z=raw_z(uv);
    let src=textureLoad(backdrop,vec2i(pix.xy),0);
    let p=linear_depth(uv,z);
    let ray=p-frame.eye.xyz*meter;
    let dir=normalize(ray);
    var c=src.rgb;
    if z>=1. {c=dome(dir);}
    if under_eye()>0. {
        c=through(c,length(ray),0.);
    }
    return Behind(vec4f(c,max(1.,src.a)),z);
}

fn swell(x:vec2f,t:f32)->f32{
    return sin(x.y*1.72+x.x*0.49+t*2.7)*0.043+sin(dot(x,vec2f(-0.88,2.1))+t*1.47)*0.029+
        sin(x.y*5.2+x.x*3.2+t*3.98)*0.012+sin(x.y*7.9-x.x*1.9+t*5.4)*0.008;
}
fn scale_ring(v:f32,n:f32)->f32 {
    let a=max(abs(v)-n,0.);
    return v+sign(v)*a*a*(0.12+0.0048*a*a);
}
@vertex fn wave_vertex(@builtin(vertex_index) id:u32)->Wave {
    let g=vec2f(f32(id%353u)-176.,f32(id/353u)-156.);
    let p=vec2f(scale_ring(g.x,128.),scale_ring(g.y,112.))*0.08;
    let w=sea(p);
    let edge=max(0.,max(abs(p.x)-half_size.x,abs(p.y)-half_size.y));
    let local=1.-smoothstep(0.,3.8,edge);
    let amount=smoothstep(0.006,0.94,w.y+edge*0.65);
    let offshore=swell(p,frame.eye.w);
    let ripples=offshore*amount*(1.-local*0.47);
    let z=mix(0.,w.x,local)+ripples;
    let world=vec3f(p,z);
    return Wave(frame.vp*vec4f(world/meter,1.),world,vec3f(w.z*local,w.w*local,w.y+edge));
}

fn fine_wave(x:vec2f,t:f32)->f32 {
    let st=x*vec2f(0.81,1.28);
    let chop=noise(st*2.4+vec2f(t*0.23,t*0.59));
    let b=noise(st*7.8+vec2f(-t*0.68,t*0.91)+chop);
    let c=noise(st*19.+vec2f(t*1.63,t*0.85)+b*0.44);
    let d=noise(st.yx*37.+vec2f(t*2.5,-t*1.91));
    return chop*0.037+b*0.011+c*0.004+d*0.0014;
}

fn reflected(p:vec3f,dir:vec3f,base:vec3f)->vec3f {
    var result=base;
    var dist=0.052;
    for(var i=0;i<17;i++) {
        let q=p+dist*dir;
        let clip=frame.vp*vec4f(q/meter,1.);
        let uv=coast_uv(clip);
        if any(uv<vec2f(0.005)) || any(uv>vec2f(0.995)) || clip.w<=0. {break;}
        let z=raw_z(uv);
        if z<clip.z/clip.w {
            let hit=linear_depth(uv,z);
            if distance(q,hit)<0.048+dist*0.26 && hit.z>=p.z-0.017 {
                let fade=1.-smoothstep(0.37,0.5,max(abs(uv.x-0.5),abs(uv.y-0.5)));
                result=mix(base,textureSampleLevel(backdrop,filtering,uv,0.).rgb,fade);
                break;
            }
        }
        dist=dist*1.28+0.047;
    }
    return result;
}
@fragment fn wave_fragment(i:Wave)->@location(0) vec4f {
    let p=i.pos;
    let uv=i.clip.xy/frame.screen.xy;
    let eye=frame.eye.xyz*meter;
    let v=normalize(eye-p);
    let d=distance(eye,p);
    let grid=sea(p.xy);
    let in_area=inland(p.xy);
    let dx=dpdx(p);
    let dy=dpdy(p);
    let geo=normalize(cross(dy,dx));
    if in_area>0.5 && (grid.y<0.00017 || p.z<sand(p.xy).x-0.0004) {discard;}
    if p.y< -4. && in_area<0.01 {discard;}
    let surface_data=flow_field(p.xy);
    let oil=smoothstep(0.004,0.76,surface_data.w)*in_area;
    let current=surface_data.xy*in_area;
    let t=frame.eye.w;
    let x=p.xy-current*0.031;
    let e=vec2f(0.007+0.021*smoothstep(3.,21.,d),0.);
    let h=fine_wave(x,t);
    let slope=vec2f(h-fine_wave(x+e,t),h-fine_wave(x+e.yx,t))/e.x;
    let ke=vec2f(0.056,0.); let dn=normalize(vec3f(sea(p.xy-ke).x-sea(p.xy+ke).x,sea(p.xy-ke.yx).x-sea(p.xy+ke.yx).x,0.112)); let large=mix(select(-geo,geo,geo.z>0.),dn,in_area*0.90);
    let depth=max(0.,i.foam.z);
    let shallow=smoothstep(0.,0.15,depth);
    let distance_fade=exp(-0.006*d);
    let far_slope=vec2f(0.36,0.59)*slope*(1.-0.81*oil);
    let g=normalize(mix(large,vec3f(0.,0.,1.),1.-0.74*distance_fade)+vec3f(far_slope*(0.24+0.92*shallow)*(0.34+0.66*distance_fade),0.));
    let under=under_eye()>0.;
    let n=select(g,-g,under);
    let nv=clamp(dot(n,v),0.,1.);
    let l=frame.sun.xyz;
    let shade=sun_shadow(p,g);
    let behind_p=linear_depth(uv,raw_z(uv));
    let path=length(p-behind_p);
    let offset=(g.xy+vec2f(g.z-1.,0.))*vec2f(0.088,-0.109)*min(path,1.4);
    var st=clamp(uv+offset,vec2f(0.002),vec2f(0.998));
    if raw_z(st)<i.clip.z {st=uv;}
    let floor_pos=linear_depth(st,raw_z(st));
    let fog=clamp(i.foam.y*37.,0.,1.);
    let source=textureSampleLevel(backdrop,filtering,st,0.).rgb;
    var transmission=through(source,distance(p,floor_pos),fog);
    let r=reflect(-v,n);
    let halfway=normalize(l+v);
    let nh=max(0.,dot(n,halfway));
    let sparkle=pow(nh,5400.)*8.2+pow(nh,435.)*0.18;
    let sun=solar()*shade*max(0.,dot(g,l))*sparkle*2.;
    let fres=0.021+0.978*pow(1.-nv,5.);
    let refl=reflected(p,r,skylight(r)*vec3f(0.54,0.624,0.64));
    var color=mix(transmission,refl,0.92*fres)+sun;
    if oil>0.001 {
        let path_delay=17.6*surface_data.w*sqrt(max(0.,0.53+0.47*nv*nv))+0.55*noise(x*28.);
        let tint=vec3f(0.641,0.482,0.265)+0.124*cos(vec3f(0.899,1.055,1.277)*path_delay);
        let slick=mix(transmission*tint,refl*(0.93+0.43*tint),0.19+0.75*fres);
        color=mix(color,slick+sun,oil);
    }
    let foot=max(length(dx),length(dy));
    let steep=smoothstep(0.051,0.49,1.-dn.z)*in_area;
    let churn=smoothstep(0.21,1.52,length(current));
    let line=(1.-smoothstep(0.001,0.052,depth))*in_area;
    let foam=i.foam.x;
    let coverage=foam*(0.928+line*0.118)+steep*(0.207+0.274*churn)*smoothstep(0.006,0.10,foam);
    // Two staggered material coordinates advected by the solver. Each
    // resets only when its weight is zero. No drift on still water.
    let phase=fract(t*0.89);
    let st2=p.xy+vec2f(0.17,0.62)*p.z;
    let stretch=current*(0.39/(1.+0.68*length(current)));
    let a=foam_cells(st2-stretch*(phase-0.5),coverage,foot);
    let b=foam_cells(st2-stretch*(fract(phase+0.5)-0.5),coverage,foot);
    let bubbles=mix(a,b,abs(phase*2.-1.));
    let froth=vec3f(0.176,0.243,0.298)*daytime()+solar()*shade*(0.039+0.346*max(0.,dot(g,l)));
    let scatter=vec3f(0.067,0.184,0.197)*daytime();
    color=mix(color,scatter,min(0.41,coverage*0.34));
    color=mix(color,froth,bubbles*0.89);
    if under {
        let escape=refract(-v,n,1.333);
        let below=vec3f(0.004,0.147,0.152)*daytime();
        let top=select(below,dome(escape),dot(escape,escape)>0.);
        color=through(mix(top,below,fres),d,fog)+bubbles*0.42;
    } else {
        color=mix(color,min(dome(-v),vec3f(1.)),0.16*(1.-exp(-0.004*d)));
    }
    return vec4f(color,1.);
}
