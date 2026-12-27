// A tussock consists of curved, tapered ribbons. Each plant has a stable
// root and a persistent deflection supplied by the dynamics, including flow.
struct Stem {
    origin:vec4f,
    shape:vec4f,
    state:vec4f,
}
@group(0) @binding(25) var<storage,read> grass:array<Stem>;
fn tuft_point(i:u32,j:u32)->View{
    let t=grass[j];
    let id=f32(i/9u);
    let at=i%9u;
    let u=f32(at/2u)*0.25;
    let side=select(f32(at%2u)*2.-1.,0.,at==8u);
    let rnd=fract(vec4f(0.1371,0.9347,0.4726,0.3632)*(t.shape.x*76.63+id*13.53));
    let rot=6.283185*t.shape.x+id*2.39996+rnd.x*0.57;
    let outdir=vec2f(cos(rot),sin(rot));
    let axis=vec2f(-outdir.y,outdir.x);
    let angle=rot+0.65+rnd.z*2.32+u*1.95;
    let q=t.origin.xyz;
    let h=t.origin.w;
    let kind=i32(t.shape.w);
    let broad=kind==1;
    let flower=kind==3;
    let grass_wind=region.weather.xy;
    let breeze=normalize(grass_wind+vec2f(0.0001));
    let wave=dot(q.xy,breeze)-region.size.w*(1.59+length(grass_wind)*0.17);
    let gust=sin(wave*1.82+sin(dot(q.xy,vec2f(1.043,0.62))))*0.24+sin(wave*3.13+rnd.x*1.16)*0.14;
    let bend=t.state.xy;
    let force=grass_wind*(0.39+gust)*0.075+bend*1.12;
    let wet=t.state.w;
    let forced=min(0.91,dot(force,force)*0.56+wet*0.3);
    let root=q+vec3f(outdir*(0.017+0.071*rnd.y)*(1.+t.state.z*0.38),0.);
    let height=h*(0.62+0.63*rnd.z);
    let tilt=select(0.14+0.63*rnd.w,0.93+0.28*rnd.x,broad);
    let tilt2=select(tilt,0.19+0.27*rnd.w,kind==2);
    let rib=select(vec2f(cos(angle),sin(angle)),axis,broad);
    let width=select(select(0.0044,0.0105,kind==2),h*0.179,broad);
    let profile=select(1.-0.87*u*u,0.12+sin(2.94*u)*0.97,broad);
    let widen=select(1.,select(2.06,5.35,t.state.z>1.5),t.state.z>0.5);
    let size=width*profile*side*(0.78+0.44*rnd.y)*select(widen,min(widen,1.63),broad);
    let sag=tilt2*select(0.35,0.54,broad);
    let z=height*u*(1.-sag*u*u)*(1.-forced);
    let xy=height*u*(outdir*(0.071+tilt2*u*0.84)+force*(0.38+0.62*u));
    var p=root+vec3f(xy+rib*size,z+size*(rnd.w-0.5)*0.47);
    var n=normalize(vec3f(-outdir,0.24+1.23*u+select(0.,0.4,broad))+vec3f(rib*side*0.46,0.));
    var color=t.shape.y+0.12*(rnd.x-0.5);
    var vein=0.;
    if flower {
        let stalk=q+vec3f(force*h,h*(1.-forced));
        if id<0.5{
            let width0=0.0039*(1.+t.state.z);
            p=mix(q,stalk,u)+vec3f(rib*side*width0,0.);
            p+=vec3f(force*h*u*(u-1.),0.);
        }else{
            let radius=0.034+0.016*rnd.w+0.012*t.state.z;
            p=stalk+radius*vec3f((outdir+rib*0.17)*u+axis*side*select(0.281,0.57,t.state.z>0.5)*(0.65+0.47*u),
                0.21*u+0.29*u*u+outdir.y*u*0.19);
            n=normalize(vec3f(-outdir*0.48,1.));
            vein=u+0.12;
        }
    }
    return View(frame.vp*vec4f(p/metre,1.),p,n,vec2f(side,vein),vec4f(color,t.shape.z,u,t.shape.w));
}
@vertex fn wild_grass(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{
    return tuft_point(i,j);
}
@vertex fn wild_shadow_grass(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return region.cascade[0]*vec4f(tuft_point(i,j).pos,1.);
}
@fragment fn grass_lit(i:View)->Lit{
    let view=normalize(frame.eye.xyz*metre-i.pos);
    let s=i.tint;
    let leafy=s.w>0.5&&s.w<1.5;
    let u=s.z;
    let pigment_mix=clamp(s.x,0.,1.);
    let twig=i.uv.y>0.048;
    var pigment=mix(vec3f(0.025,0.062,0.013),vec3f(0.117,0.172,0.032),smoothstep(0.18,0.93,pigment_mix));
    pigment*=mix(vec3f(1.),vec3f(0.57,0.88,1.14),s.y);
    if leafy {
        let x=abs(i.uv.x);
        let line=1.-smoothstep(0.,0.048,x);
        let vein=smoothstep(0.953,1.,sin((u-x*0.31)*36.));
        pigment=mix(vec3f(0.019,0.058,0.009),vec3f(0.177,0.278,0.034),pigment_mix)*(1.+0.29*line+0.17*vein);
    }
    if twig {
        let center=mix(vec3f(0.22,0.063,0.003),vec3f(0.83,0.397,0.022),u);
        pigment=mix(center,mix(vec3f(0.922,0.654,0.085),vec3f(0.971,0.92,0.65),smoothstep(0.51,0.81,pigment_mix)),smoothstep(0.061,0.43,u));
    }
    let self_ao=select(0.164+0.862*sqrt(u),1.,twig);
    let cover_here=textureSampleLevel(cover,lin,map_uv(i.pos.xy),0.).r;
    let n=normalize(i.n+vec3f(0.,0.,0.42));
    let shade=forest_light(i.pos,n,1.-0.84*cover_here);
    let l=frame.sun.xyz;
    let h=normalize(l+view);
    let through=pow(max(0.,dot(-view,l)),5.);
    let wrap=0.111+0.361*max(0.,dot(n,l))+0.083*abs(dot(n,l))+0.269*through;
    let gloss=pow(max(0.,dot(n,h)),41.)*select(0.027,0.079,leafy);
    let direct=shade*sunlight()*(pigment*wrap+gloss);
    let ambient=pigment*vec3f(0.298,0.379,0.386)*day()*(1.-cover_here*0.47);
    let color=(direct+ambient)*self_ao*(1.-region.weather.z*0.24);
    return finish(i.pos,select(color,n*0.5+0.5,frame.flags.x==2u));
}
