
// Stable cascades. Vertex deformation, UV and alpha masks are identical to the
// main pass. Light-space coordinates are in metres, independent of the FOV.
@group(0) @binding(20) var cascade_depth:texture_depth_2d_array;
@group(0) @binding(21) var cascade_test:sampler_comparison;
struct Caster{
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) layer:u32,
}
fn casting(i:u32,j:u32,k:u32)->Caster{
    let v=vegetation_vertex(i,j);
    let clip=region.cascade[k]*vec4f(v.pos,1.);
    return Caster(clip,v.uv,u32(v.tint.x));
}
@vertex fn wild_shadow_near(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->Caster{return casting(i,j,0u);}
@vertex fn wild_shadow_far(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->Caster{return casting(i,j,1u);}
@fragment fn shadow_alpha(i:Caster){
    let id=i32(i.layer&4095u);
    let dx=dpdx(i.uv);let dy=dpdy(i.uv);
    if (i.layer&4096u)!=0u{
        var a=1.;
        if id<19 && textureDimensions(paint).x>1u{a=textureSampleGrad(paint,lin,i.uv,id,dx,dy).a;}
        else if id>=19 && id<43 && textureDimensions(large_color).x>1u{a=textureSampleGrad(large_color,lin,i.uv,id-19,dx,dy).a;}
        else if id>=43 && textureDimensions(small_color).x>1u{a=textureSampleGrad(small_color,lin,i.uv,id-43,dx,dy).a;}
        if a<0.298{discard;}
    }
}
@vertex fn wild_shadow_earth0(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return region.cascade[0]*vec4f(ground_vertex(i,j,false).pos,1.);
}
@vertex fn wild_shadow_earth1(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->@builtin(position) vec4f{
    return region.cascade[1]*vec4f(ground_vertex(i,j,false).pos,1.);
}
fn sample_shadow(p:vec3f,k:i32)->f32{
    let c=region.cascade[k]*vec4f(p,1.);
    let uv=c.xy*vec2f(0.5,-0.5)+0.5;
    let d=c.z-select(0.000033,0.000117,k==1);
    let step=0.674/2048.;
    let shadow=textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(-step,0.46*step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(0.46*step,step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(step,-0.46*step),k,d)+
        textureSampleCompareLevel(cascade_depth,cascade_test,uv+vec2f(-0.46*step,-step),k,d);
    return 0.25*shadow;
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
    if edge>0.996{return distant;}
    let nl=max(0.,dot(n,frame.sun.xyz));
    let offset=n*(0.6+0.6*(1.-nl));
    let border=max(uv0,z/23.);
    if border<0.82{return sample_shadow(p+offset*0.017,0);}
    var far=sample_shadow(p+offset*0.064,1);
    if border<0.99{far=mix(sample_shadow(p+offset*0.017,0),far,smoothstep(0.82,0.99,border));}
    return mix(far,distant,smoothstep(0.74,0.993,edge));
}
