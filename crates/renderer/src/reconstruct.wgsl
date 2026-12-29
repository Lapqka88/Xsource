// Resolve the sky and screen-space occlusion before reconstruction.
// Depth is an ordinary R32F image. Motion is previous UV minus current UV.
@group(0) @binding(1) var source:texture_2d<f32>;
@group(0) @binding(2) var scene_depth:texture_depth_2d;
@group(0) @binding(3) var movement:texture_2d<f32>;
@group(0) @binding(4) var sky_array:texture_2d_array<f32>;
@group(0) @binding(5) var linear_s:sampler;
@group(0) @binding(6) var gear_depth:texture_depth_2d;
@group(0) @binding(7) var full:texture_2d<f32>;
@vertex fn quad(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
    return vec4f(f32((id<<1u)&2u)*2.-1.,f32(id&2u)*2.-1.,0.,1.);
}
struct Prepared {
    @location(0) color:vec4f,
    @location(1) depth:f32,
    @location(2) velocity:vec2f,
}
@fragment fn prepare(@builtin(position) p:vec4f)->Prepared{
    let uv=p.xy/frame.screen.xy;
    let q=vec2i(p.xy);
    let sample=textureLoad(source,q,0);
    var motion=textureLoad(movement,q,0).xy;
    var c=sample.rgb;
    let held=equipment_pixel(sample.a);
    var z=textureLoad(scene_depth,q,0);
    if held {z=textureLoad(gear_depth,q,0);}
    if sample.a<1. || z>=0.9999999 {
        let stable_uv=uv-frame.output_jitter.zw/frame.screen.xy;
        let r=frame.inv_vp*vec4f(stable_uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.95,1.);
        let dir=normalize(r.xyz/r.w-frame.eye.xyz);
        if sample.a<1. {c+=sky(dir,sky_array,linear_s)*(1.-sample.a);}
        let prev=frame.prev_vp*vec4f(dir,0.);
        let old_uv=prev.xy/max(1e-6,prev.w)*vec2f(0.5,-0.5)+0.5;
        motion=select(vec2f(0.),old_uv-stable_uv,prev.w>0.00001);
    }else if frame.flags.z!=0u && frame.flags.x==0u {
        if held {c*=contact_occlusion(gear_depth,q,vec2i(frame.screen.xy)-1,true);}
        else {c*=contact_occlusion(scene_depth,q,vec2i(frame.screen.xy)-1,false);}
    }
    return Prepared(vec4f(clamp(c,vec3f(0.),vec3f(512.)),1.),z,clamp(motion,vec2f(-2.),vec2f(2.)));
}
fn pick(p:vec2i)->bool{
    return textureLoad(source,clamp(p,vec2i(0),vec2i(frame.screen.xy)-1),0).a>1.5;
}
fn tap(p:vec2i)->vec3f{
    return textureLoad(full,clamp(p,vec2i(0),vec2i(frame.output_jitter.xy)-1),0).rgb;
}
@fragment fn develop(@builtin(position) p:vec4f)->@location(0) vec4f{
    let uv=p.xy/frame.output_jitter.xy;
    let i=vec2i(uv*frame.screen.xy);
    let j=vec2i(p.xy);
    let ex=vec2i(1,0);let ey=vec2i(0,1);
    let on=pick(i);
    let edge=on!=pick(i+ex)||on!=pick(i-ex)||on!=pick(i+ey)||on!=pick(i-ey);
    var c=acutance(tap(j),0.25*(tap(j-ex)+tap(j+ex)+tap(j-ey)+tap(j+ey)));
    if on {c=mix(c,vec3f(1.,0.47,0.12),0.08);}
    if frame.flags.x==0u||frame.flags.x==3u{c+=bloom_halo(full,linear_s,uv);}
    return display_rgb(c,uv,edge,p.xy);
}
