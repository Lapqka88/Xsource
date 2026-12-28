@group(0) @binding(1) var hdr:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;
@group(0) @binding(3) var lin:sampler;
@group(0) @binding(4) var sky_tex:texture_2d_array<f32>;

@group(0) @binding(5) var gear_depth:texture_depth_2d;
@vertex fn quad(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
    return vec4f(f32((id<<1u)&2u)*2.-1.,f32(id&2u)*2.-1.,0.,1.);
}
fn fetch(p:vec2i)->vec4f{
    return textureLoad(hdr,clamp(p,vec2i(0),vec2i(frame.screen.xy)-1),0);
}
fn luminance(c:vec3f)->f32{return dot(c,vec3f(0.299,0.587,0.114));}
@fragment fn resolve(@builtin(position) position:vec4f)->@location(0) vec4f{
    let uv=position.xy/frame.output_jitter.xy;
    let p=vec2i(uv*frame.screen.xy);
    let raw=fetch(p);
    let n=fetch(p+vec2i(0,-1));let s=fetch(p+vec2i(0,1));
    let e=fetch(p+vec2i(1,0));let w=fetch(p+vec2i(-1,0));
    var c=raw.rgb;
    let sel=raw.a>1.5;
    let edge=sel!=(n.a>1.5)||sel!=(s.a>1.5)||sel!=(e.a>1.5)||sel!=(w.a>1.5);
    if raw.a<1. {
        let ray=frame.inv_vp*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.95,1.);
        c+=sky(normalize(ray.xyz/ray.w-frame.eye.xyz), sky_tex, lin)*(1.-raw.a);
    }else{
        if frame.flags.w!=0u&&min(min(n.a,s.a),min(w.a,e.a))>0.{
            let a=luminance(n.rgb);let b=luminance(s.rgb);let d=luminance(w.rgb);let f=luminance(e.rgb);
            let hi=max(max(a,b),max(d,f));let lo=min(min(a,b),min(d,f));
            if hi-lo>max(0.03,hi*0.18){
                let dir=vec2f(b-a,d-f);
                let delta=clamp(dir/(min(abs(dir.x),abs(dir.y))+0.05),vec2f(-3.),vec2f(3.))/frame.screen.xy;
                let filtered=0.5*(textureSampleLevel(hdr,lin,uv+delta*0.36,0.).rgb+textureSampleLevel(hdr,lin,uv-delta*0.36,0.).rgb);
                c=mix(c,filtered,0.57);
            }
        }
        c=acutance(c,0.25*(n.rgb+s.rgb+e.rgb+w.rgb));
        if frame.flags.z!=0u&&frame.flags.x==0u{if equipment_pixel(raw.a) {c*=contact_occlusion(gear_depth,p,vec2i(frame.screen.xy)-1,true);}
            else {c*=contact_occlusion(depth,p,vec2i(frame.screen.xy)-1,false);}}
        if sel {c=mix(c,vec3f(1.,0.47,0.12),0.08);}
    }
    if frame.flags.x==0u||frame.flags.x==3u{
        c+=bloom_halo(hdr,lin,uv);
    }
    return display_rgb(c,uv,edge,position.xy);
}
