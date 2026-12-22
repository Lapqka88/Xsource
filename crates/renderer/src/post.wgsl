@group(0) @binding(1) var hdr:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;
@group(0) @binding(3) var lin:sampler;
@group(0) @binding(4) var sky_tex:texture_2d_array<f32>;

@vertex fn quad(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
    return vec4f(f32((id<<1u)&2u)*2.-1.,f32(id&2u)*2.-1.,0.,1.);
}
fn fetch(p:vec2i)->vec4f{
    return textureLoad(hdr,clamp(p,vec2i(0),vec2i(frame.screen.xy)-1),0);
}
fn zbuf(p:vec2i)->f32{
    let z=textureLoad(depth,clamp(p,vec2i(0),vec2i(frame.screen.xy)-1),0);
    return 0.8/(1.-z*(1.-0.8/65000.));
}
fn occlusion(p:vec2i,z:f32)->f32{
    let rad=clamp(16.*frame.screen.y/z,3.,46.);
    var sum=0.;
    let rotation=hash(vec2f(p))*6.283;
    for (var i=0;i<12;i++){
        let a=rotation+f32(i)*2.40;
        let t=0.09+0.91*f32(i)/12.;
        let offset=vec2i(round(vec2f(cos(a),sin(a))*rad*t));
        let diff=z-zbuf(p+offset);
        let reverse=z-zbuf(p-offset);
        let bias=0.02+t*0.45;
        let v=max(0.,diff-bias);
        let r=max(0.,reverse-bias);
        let pair=select(0.12,1.,diff+reverse>bias&&min(diff,reverse)>-8.);
        sum+=pair*(v/(v+1.)*(1.-smoothstep(4.,42.,v))+r/(r+1.)*(1.-smoothstep(4.,42.,r)));
    }
    return 1.-min(0.55,sum/19.);
}
fn luminance(c:vec3f)->f32{return dot(c,vec3f(0.299,0.587,0.114));}
fn tone(c:vec3f)->vec3f{
    let x=max(c*frame.screen.w*0.81,vec3f(0.));
    return clamp(x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14),vec3f(0.),vec3f(1.));
}
@fragment fn resolve(@builtin(position) position:vec4f)->@location(0) vec4f{
    let p=vec2i(position.xy);
    let uv=position.xy/frame.screen.xy;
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
        if frame.flags.z!=0u&&frame.flags.x==0u{c*=occlusion(p,zbuf(p));}
        if sel {c=mix(c,vec3f(1.,0.47,0.12),0.08);}
    }
    if frame.flags.x==0u||frame.flags.x==3u{
        c+=bloom_halo(hdr,lin,uv);
        let vignette=1.-0.19*dot(uv-0.5,uv-0.5);
        c=tone(c*vignette);
    }
    c=pow(max(c,vec3f(0.)),vec3f(1./2.2));
    if edge{c=vec3f(1.,0.64,0.17);}
    return vec4f(c+(hash(position.xy)-0.5)/255.,1.);
}
