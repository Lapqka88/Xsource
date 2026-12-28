
// Stable cascades. Vertex deformation, UV and alpha masks are identical to the
// main pass. Light-space coordinates are in metres, independent of the FOV.
@group(0) @binding(20) var cascade_depth:texture_depth_2d_array;
@group(0) @binding(21) var cascade_test:sampler_comparison;
struct Caster{
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) layer:u32,
    @location(2) @interpolate(flat) transition:f32,
}
fn casting(i:u32,j:u32,k:u32)->Caster{
    let v=vegetation_vertex(i,j);
    let clip=region.cascade[k]*vec4f(v.pos,1.);
    let fading=v.tint.y>=1.&&v.tint.y<4.;
    return Caster(clip,v.uv,u32(v.tint.x),select(0.,placement[j].state.w,fading));
}
@vertex fn wild_shadow_near(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->Caster{return casting(i,j,0u);}
@vertex fn wild_shadow_far(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->Caster{return casting(i,j,1u);}
@fragment fn shadow_alpha(i:Caster){
    let id=i32(i.layer&4095u);
    if reject_level(i.transition,i.clip.xy) {discard;}
    let dx=dpdx(i.uv);let dy=dpdy(i.uv);
    if (i.layer&4096u)!=0u{
        var a=1.;
        let leaf=leaf_photo(id);
        if leaf>=0 {
            let st=leaf_coords(id,i.uv);
            a=textureSampleGrad(flora_color,lin,st.xy,leaf,dx*st.z,dy*st.z).a;
        }
        else if id>=3072 && id<3104 {a=blade_mask(i.uv);}
        else if id>=1024 {a=textureSampleGrad(sprigs,lin,i.uv,select(id-1024,id%4,id>=2048),dx,dy).a;}
        else if id<19 && textureDimensions(paint).x>1u{a=textureSampleGrad(paint,lin,i.uv,id,dx,dy).a;}
        else if id>=19 && id<43 && textureDimensions(large_color).x>1u{a=textureSampleGrad(large_color,lin,i.uv,id-19,dx,dy).a;}
        else if id>=43 && textureDimensions(small_color).x>1u{a=textureSampleGrad(small_color,lin,i.uv,id-43,dx,dy).a;}
        // Resolved leaf gaps transmit direct sun. A partially covered
        // texel in a minified spray represents porous leaf clusters.
        let footprint=max(length(dx),length(dy));
        let thin=smoothstep(0.009,0.046,footprint);
        let coverage=select(0.422,0.586+0.122*thin,id>=1024 && leaf<0);
        if a<coverage {discard;}
    }
}
@vertex fn wild_shadow_earth0(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return region.cascade[0]*vec4f(ground_vertex(i,j,false).pos,1.);
}
@vertex fn wild_shadow_earth1(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return region.cascade[1]*vec4f(ground_vertex(i,j,false).pos,1.);
}
fn solar_crown(i:u32,j:u32,k:u32)->View{
    let v=crown_face(i,j,frame.sun.xyz);
    return View(region.cascade[k]*vec4f(v.pos,1.),v.pos,vec3f(f32(k),0.,0.),v.uv,v.tint);
}
@vertex fn wild_shadow_woodland_shadow(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return solar_crown(i,j,2u);}
@vertex fn wild_shadow_mountain_shadow(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return solar_crown(i,j,3u);}
@fragment fn crown_mask(i:View)->@builtin(frag_depth) f32{
    let layer=i32(round(i.tint.x));
    let q=textureSampleGrad(woods,lin,i.uv,profile_layer(layer),
        clamp(dpdx(i.uv),vec2f(-0.041),vec2f(0.041)),
        clamp(dpdy(i.uv),vec2f(-0.041),vec2f(0.041)));
    if q.a<0.39 {discard;}
    let p=i.pos+frame.sun.xyz*crown_offset(i.uv,i.tint,q.r);
    let clip=region.cascade[u32(round(i.n.x))]*vec4f(p,1.);
    return clamp(clip.z/clip.w,0.,1.);
}
fn distant_earth(i:u32,j:u32,k:u32)->vec4f{
    let t=instances[j].pos;
    let side=u32(t.z)+3u;
    let a=vec2f(f32(i%side),f32(i/side))-1.;
    let st=clamp(a,vec2f(0.),vec2f(t.z));
    let xy=t.xy+(t.w/t.z)*st;
    let h=heights(xy).x-select(0.,t.w/t.z,any(st!=a));
    return region.cascade[k]*vec4f(xy,h,1.);
}
@vertex fn wild_shadow_woodland_earth(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return distant_earth(i,j,2u);
}
@vertex fn wild_shadow_mountain_earth(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return distant_earth(i,j,3u);
}
fn sample_shadow(p:vec3f,k:i32)->f32{
    let c=region.cascade[k]*vec4f(p,1.);
    let uv=c.xy*vec2f(0.5,-0.5)+0.5;
    let d=c.z-array<f32,4>(0.000033,0.000117,0.000263,0.000413)[k];
    if k>=2{return textureSampleCompareLevel(cascade_depth,cascade_test,uv,k,d);}
    let step=0.674/2048.;
    let shadow=textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(-step,0.46*step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(0.46*step,step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(step,-0.46*step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(-0.46*step,-step),k,d);
    return 0.25*shadow;
}
fn landscape_light(p:vec3f,distant:f32)->f32{
    if frame.flags.y==0u{return 1.;}
    if region.sky.x<0.5{return distant;}
    let c=abs((region.cascade[2]*vec4f(p,1.)).xyz-vec3f(0.,0.,0.5));
    let u=max(max(c.x,c.y),2.*c.z);
    if u<0.876{return sample_shadow(p,2);}
    let d=abs((region.cascade[3]*vec4f(p,1.)).xyz-vec3f(0.,0.,0.5));
    let v=max(max(d.x,d.y),2.*d.z);
    if v>=0.997{return distant;}
    let far=mix(sample_shadow(p,3),distant,smoothstep(0.84,0.997,v));
    if u>=0.997{return far;}
    return mix(sample_shadow(p,2),far,smoothstep(0.876,0.997,u));
}
fn forest_light(p:vec3f,n:vec3f,distant:f32)->f32{
    if frame.flags.y==0u{return 1.;}
    if region.sky.x<0.5{return distant;}
    let v=p-frame.eye.xyz*metre;
    let z=length(v);
    let q0=abs((region.cascade[0]*vec4f(p,1.)).xy);
    let q1=abs((region.cascade[1]*vec4f(p,1.)).xy);
    let uv0=max(q0.x,q0.y);let uv1=max(q1.x,q1.y);
    let edge=max(uv1,z/99.);
    if edge>0.996{return landscape_light(p+n*0.214,distant);}
    let nl=max(0.,dot(n,frame.sun.xyz));
    let offset=n*(0.6+0.6*(1.-nl));
    let border=max(uv0,z/23.);
    if border<0.82{return sample_shadow(p+offset*0.017,0);}
    var far=sample_shadow(p+offset*0.064,1);
    if border<0.99{far=mix(sample_shadow(p+offset*0.017,0),far,smoothstep(0.82,0.99,border));}
    if edge<0.74{return far;}
    return mix(far,landscape_light(p+n*0.214,distant),smoothstep(0.74,0.993,edge));
}
