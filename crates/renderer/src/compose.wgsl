// Resolve animated camera transitions in linear light after each view's
// exposure and anti-aliasing. Only the primary view owns temporal history.
@group(0) @binding(1) var primary: texture_2d<f32>;
@group(0) @binding(2) var secondary: texture_2d<f32>;
@group(0) @binding(3) var mask: texture_2d<f32>;
@group(0) @binding(4) var lin: sampler;

@vertex fn quad(@builtin(vertex_index) id:u32)->@builtin(position) vec4f {
    return vec4f(f32((id<<1u)&2u)*2.-1.,f32(id&2u)*2.-1.,0.,1.);
}

// Approximate the authored mix modes. Foreground actors are identified in
// the HDR alpha channel independently of their skin, clothing and lighting.
fn layer(mode: u32, a: vec3f, b: vec3f, actor: f32) -> vec3f {
    switch mode {
        case 1u: { return a; }
        case 2u: { return a + b*(1.-a); }
        case 3u: { return mix(b*0.92,a,0.74*actor); }
        case 4u: { return mix(a,b,0.5); }
        case 5u: { return b; }
        case 6u: { return mix(b*0.48,a,actor); }
        default: { return a; }
    }
}

@fragment fn compose(@builtin(position) position:vec4f)->@location(0) vec4f {
    let uv = position.xy / frame.output_jitter.xy;
    let a = pow(textureLoad(primary,vec2i(position.xy),0).rgb,vec3f(2.2));
    let b = pow(textureSampleLevel(secondary,lin,uv,0.).rgb,vec3f(2.2));
    let tag = textureSampleLevel(mask,lin,uv,0.).a;
    let actor = smoothstep(1.002,1.24,tag);
    let color = mix(layer(frame.shading.y,a,b,actor), layer(frame.shading.z,a,b,actor),
                    bitcast<f32>(frame.shading.w));
    return vec4f(pow(max(color,vec3f(0.)),vec3f(1./2.2)),1.);
}
