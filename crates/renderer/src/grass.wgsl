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
    let tilt=select(0.227+0.745*rnd.w,0.93+0.28*rnd.x,broad);
    let tilt2=select(tilt,0.19+0.27*rnd.w,kind==2);
    let rib=select(vec2f(cos(angle),sin(angle)),axis,broad);
    let width=select(select(0.0048,0.009,kind==2),h*0.179,broad);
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
            let radius=0.015+0.011*rnd.w+0.0061*t.state.z;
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
        pigment=mix(center,mix(vec3f(0.932,0.413,0.036),vec3f(0.987,0.81,0.356),smoothstep(0.38,0.84,pigment_mix)),smoothstep(0.061,0.43,u));
    }
    if !twig && !leafy {
        let x=abs(i.uv.x);
        let rib=1.-smoothstep(0.061,0.22,x);
        let fibre=sin(21.*x+0.29*sin(12.*u));
        pigment*=(0.69+0.27*u+0.14*rib+0.083*fibre)*vec3f(0.926,0.991,1.114);
    }
    let self_ao=select(0.108+0.963*u,1.,twig);
    let cover_here=textureSampleLevel(cover,lin,map_uv(i.pos.xy),0.).r;
    let n=normalize(i.n+vec3f(0.,0.,0.42));
    let shade=forest_light(i.pos,n,1.-0.84*cover_here);
    let l=frame.sun.xyz;
    let h=normalize(l+view);
    let through=pow(max(0.,dot(-view,l)),5.);
    let wrap=0.111+0.361*max(0.,dot(n,l))+0.083*abs(dot(n,l))+0.269*through;
    let gloss=pow(max(0.,dot(n,h)),41.)*select(0.041,0.086,leafy);
    let direct=shade*direct_sun(i.pos)*(pigment*wrap+gloss);
    let ambient=pigment*vec3f(0.298,0.379,0.386)*day()*(1.-cover_here*0.47);
    let color=(direct+ambient)*self_ao*(1.-region.weather.z*0.24);
    return finish(i.pos,select(color,n*0.5+0.5,frame.flags.x==2u));
}

// The same deflected shape goes to the colour and light cameras.
// Bases follow the terrain. No normal or vertex depends on the view yaw.
fn sward_point(i:u32,j:u32)->View{
    let t=grass[j];
    let card=f32(i/9u);
    let at=i%9u;
    let u=f32(at%3u)*0.5;
    let w=u*2.-1.;
    let v=f32(at/3u)*0.5;
    let root=t.origin.xyz;
    let layer=i32(t.shape.w);
    let broad=layer>=48;
    let seed=t.shape.x;
    let change=fract(seed*37.29+card*0.8993);
    let angle=seed*6.283185+card*select(1.63,2.39996,broad)+0.294*change;
    let axis=vec2f(cos(angle),sin(angle));
    let side=vec2f(-axis.y,axis.x);
    let wind=region.weather.xy;
    let pulse=sin(dot(root.xy,vec2f(1.731,0.77))-region.size.w*2.83);
    let push=wind*(0.047+0.038*pulse)+t.state.xy;
    let calm=1.-min(0.87,0.431*dot(push,push));
    let h=t.origin.w;
    var q=root;
    var n=vec3f(0.,0.,1.);
    var id=layer;
    if broad {
        // A petiole and a shallow folded blade with a turning tip. Use
        // narrow blades for dandelions, low round leaves on the forest floor.
        let tilt=0.311+0.837*fract(card*0.178+seed*3.54);
        let length=h*(0.77+change*0.48);
        let width=select(0.183,0.092,layer>=56 && layer<60);
        let margin=length*w*width;
        let droop=0.17+0.21*change;
        let rise=length*v*(sin(tilt)-droop*v*v)*calm;
        let reach=axis*v*length*(0.21+0.67*cos(tilt))+side*margin;
        q+=vec3f(reach+push*length*v*v,rise+0.363*abs(margin)+0.037);
        n=normalize(vec3f(axis*(droop*2.43*v*v-sin(tilt))-side*w*0.35-push*0.47,0.84));
        id=(layer/4)*4+(layer+i32(card))%4;
    }else{
        let width=t.state.z;
        let foot=root.xy+side*w*width*0.5;
        let ground=heights(foot).x;
        let far=smoothstep(16.,62.,t.state.w);
        let bend=axis*(0.093+change*0.143);
        let lean=push*(0.117+0.883*v)+bend*v;
        let lift=v*h*(0.813+0.188*change)*calm;
        let planted=mix(root.z,ground-0.037,smoothstep(0.062,0.18,length(foot-root.xy)));
        q=vec3f(foot+lean*v*h,planted+lift);
        n=normalize(vec3f(axis*(0.76-0.32*far)+side*w*0.49-push*0.55,0.58+0.74*v));
    }
    return View(frame.vp*vec4f(q/metre,1.),q,n,vec2f(u,1.-v),
        vec4f(f32(id),t.shape.y*(0.849+0.229*change),t.shape.z,t.state.w));
}
@vertex fn wild_sward(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{
    return sward_point(i,j);
}
@vertex fn wild_shadow_sward(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->Caster{
    let t=sward_point(i,j);
    return Caster(region.cascade[0]*vec4f(t.pos,1.),t.uv,u32(t.tint.x),0.);
}
@fragment fn sward_alpha(i:Caster){
    if textureSample(flora_color,lin,i.uv,i32(i.layer)).a < 0.428 {discard;}
}
@fragment fn sward_lit(i:View)->Lit{
    let id=i32(round(i.tint.x));
    let broad=id>=48;
    let eye=frame.eye.xyz*metre;
    let delta=eye-i.pos;
    let v=normalize(delta);
    let far=smoothstep(18.,83.,i.tint.w);
    let dx=dpdx(i.uv);
    let dy=dpdy(i.uv);
    let c=textureSampleGrad(flora_color,lin,i.uv,id,dx*0.685,dy*0.685);
    let xy=textureSampleGrad(flora_normal,lin,i.uv,id,dx,dy).rg*2.-1.;
    let bump=tangent_normal(normalize(i.n),i.pos,dx,dy,xy*select(0.49,0.83,broad));
    let variance=hash(floor(i.pos.xy*14.73)+floor(i.uv*73.));
    let threshold=select(mix(0.42,0.304+variance*0.391,far),0.491,broad);
    // Break up the last broad silhouette of a tussock before it
    // becomes a few pixels. Preserve coverage on the close leaves.
    let thin=smoothstep(30.,93.,i.tint.w)*select(0.79,0.,broad);
    if c.a<threshold || variance<thin {discard;}
    let n=normalize(mix(normalize(i.n),bump,1.-far*0.72));
    let canopy=textureSampleLevel(cover,lin,map_uv(i.pos.xy),0.).r;
    let shade=forest_light(i.pos,n,1.-0.87*canopy);
    let light=frame.sun.xyz;
    let u=1.-i.uv.y;
    let fresh=clamp(i.tint.y,0.,1.);
    let tint=mix(vec3f(0.526,0.61,0.58),vec3f(1.328,1.213,0.967),fresh);
    let flowers=id>=44 && id<48 && c.r>c.g*1.03;
    let base=c.rgb*select(tint,vec3f(1.12,1.,1.),flowers)*(1.-region.weather.z*0.216);
    let occlusion=select(0.16+u*0.92,0.59+u*0.411,broad);
    let nl=dot(n,light);
    let forward=max(0.,dot(-v,light));
    let back=0.16*max(0.,-nl)+0.349*pow(forward,5.)+0.088;
    let diffuse=base*(0.532*max(0.,nl)+back);
    let gloss=pow(max(0.,dot(n,normalize(light+v))),28.)*select(0.031,0.058,broad);
    let sun=direct_sun(i.pos)*(diffuse+gloss)*shade;
    let sky=base*vec3f(0.31,0.387,0.43)*day()*(1.-canopy*0.39);
    let soft=(0.747+0.491*fresh)*vec3f(0.044,0.077,0.013)
        *(direct_sun(i.pos)*shade*0.481+vec3f(0.352,0.419,0.454)*day());
    let col=mix((sun+sky)*occlusion,soft,far*0.818);
    return finish(i.pos,select(col,n*0.5+0.5,frame.flags.x==2u));
}
