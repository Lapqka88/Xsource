struct Surface {
    color_emission: vec4f,
    physical: vec4f,
    rect: vec4f,
    flags: vec4u,
    normal_rect: vec4f,
    detail: vec4u,
}
@group(0) @binding(1) var<storage, read> surfaces: array<Surface>;
@group(0) @binding(2) var atlas: texture_2d_array<f32>;
@group(0) @binding(3) var lightmap: texture_2d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;
@group(0) @binding(5) var normal_atlas: texture_2d_array<f32>;
@group(0) @binding(6) var shadow_map: texture_depth_2d;
@group(0) @binding(7) var shadow_sampler: sampler_comparison;
@group(0) @binding(8) var sky_tex: texture_2d_array<f32>;
struct AmbientCube { faces: array<vec4f, 6> }
@group(0) @binding(9) var<storage,read> probes: array<AmbientCube>;

fn cube_light(packed: vec4u, n:vec3f) -> vec3f {
    var rgb=vec3f(0.);
    let face=select(vec3u(0u,2u,4u),vec3u(1u,3u,5u),n>vec3f(0.));
    let w=n*n;
    for (var i=0u;i<4u;i++) {
        let weight=f32(packed[i]>>18u)/16383.;
        if weight <= 0. {continue;}
        let cube=packed[i]&0x3ffffu;
        let value=probes[cube].faces[face.x].rgb*w.x + probes[cube].faces[face.y].rgb*w.y + probes[cube].faces[face.z].rgb*w.z;
        rgb+=value*weight;
    }
    return rgb;
}

struct Input {
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) lm: vec2f,
    @location(4) material: u32,
    @location(5) a: vec4f,
    @location(6) b: vec4f,
    @location(7) c: vec4f,
    @location(8) d: vec4f,
    @location(9) tint: vec4f,
    @location(10) identifiers: vec2u,
    @location(11) pa: vec4f,
    @location(12) pb: vec4f,
    @location(13) pc: vec4f,
    @location(14) pd: vec4f,
    @location(15) ambient: vec4u,
}
struct Varyings {
    @builtin(position) clip: vec4f,
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) lm: vec2f,
    @location(4) @interpolate(flat) mat: u32,
    @location(5) @interpolate(flat) tint: vec4f,
    @location(6) coord: vec2f,
    @location(7) curr_clip: vec4f,
    @location(8) prev_clip: vec4f,
    @location(9) @interpolate(flat) ambient: vec4u,
}
struct WorldOut {
    @location(0) color: vec4f,
    @location(1) motion: vec2f,
}
struct ShadowVertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) mat: u32,
}
// In the walk's grass meshes negative, unbaked lightmap coordinates
// encode the bend weight. Roots stay fixed across colour and shadow passes.
fn sway(p:vec4f, lm:vec2f) -> vec4f {
    if lm.x != -2. || lm.y >= -1. || lm.y < -2. { return p; }
    let phase=dot(p.xy,vec2f(0.007,0.012))+frame.eye.w*1.56;
    let bend=(-1.-lm.y)*(sin(phase)+0.43*sin(phase*2.7+frame.eye.w));
    return p+vec4f(4.2,-2.0,-0.5,0.)*bend;
}
@vertex fn vs_shadow(i: Input) -> ShadowVertex {
    let model = mat4x4f(i.a, i.b, i.c, i.d);
    return ShadowVertex(frame.sun_vp * sway(model * vec4f(i.pos, 1.),i.lm), i.uv,
        select(i.material, i.identifiers.x, i.identifiers.x != 0xffffffffu));
}
@fragment fn fs_shadow(i: ShadowVertex) {
    let m = surfaces[i.mat];
    if m.detail.y != 0u { discard; }
    if m.flags.y != 0u && m.flags.w != 0u {
        let uv = vec2i(m.rect.xy + fract(i.uv) * m.rect.zw);
        if textureLoad(atlas, uv, i32(m.flags.z), 0).a < m.physical.z { discard; }
    }
}
@vertex fn vs(i: Input) -> Varyings {
    let model = mat4x4f(i.a, i.b, i.c, i.d);
    let prev_model = mat4x4f(i.pa, i.pb, i.pc, i.pd);
    let world = sway(model * vec4f(i.pos, 1.),i.lm);
    let prev_world = sway(prev_model * vec4f(i.pos, 1.),i.lm);
    let scale = vec3f(length(i.a.xyz), length(i.b.xyz), length(i.c.xyz));
    let normal = normalize((model * vec4f(i.normal / (scale * scale), 0.)).xyz);
    var v: Varyings;
    v.clip = frame.vp * world;
    v.curr_clip = frame.vp_unjittered * world;
    v.prev_clip = frame.prev_vp * prev_world;
    v.ambient = i.ambient;
    v.pos = world.xyz;
    v.normal = normal;
    v.uv = i.uv;
    v.lm = i.lm;
    v.tint = i.tint;
    v.mat = select(i.material, i.identifiers.x, i.identifiers.x != 0xffffffffu);
    let dim = select(select(scale.xz, scale.yz, abs(i.normal.x) > 0.5), scale.xy, abs(i.normal.z) > 0.5);
    v.coord = (i.uv - 0.5) * dim;
    if i.identifiers.y >= 2u {
        v.coord = select(select(world.xz, world.yz, abs(normal.x) > 0.5), world.xy, abs(normal.z) > 0.5);
    }
    return v;
}
fn shadow_map_sample(pos: vec3f, normal: vec3f) -> f32 {
    if frame.flags.y == 0u { return 1.; }
    let q = frame.sun_vp * vec4f(pos + normal * 1.2, 1.);
    let uv = q.xy * vec2f(0.5, -0.5) + 0.5;
    let edge = max(abs(q.x), abs(q.y));
    if edge >= 1. || q.z < 0. || q.z > 1. { return 1.; }
    var oc = 0.;
    for (var i = 0u; i < 4u; i++) {
        let offset = (vec2f(f32(i % 2u), f32(i / 2u)) - 0.5) / 2048.;
        oc += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, q.z - 0.00008);
    }
    return mix(0.25 * oc, 1., smoothstep(0.90, 1., edge));
}
fn seam(p: vec2f, width: f32, f: vec2f) -> f32 {
    let d = abs(fract(p + 0.5) - 0.5);
    let t = smoothstep(vec2f(width), vec2f(width) + f, d);
    return min(t.x, t.y);
}
fn pattern(style: u32, p: vec2f, foot: vec2f) -> vec3f {
    let coarse = noise(p * 0.034);
    let wear = mix(noise(p * 0.51), 0.5, smoothstep(0.3, 4., length(foot)));
    let paint = 0.94 + wear * 0.12;
    switch style {
        case 1u, 9u: {
            let tile = select(vec2f(128.), vec2f(196., 96.), style == 9u);
            let a = p / tile;
            let edge = seam(a, 0.002, foot / tile);
            let shade = 0.84 + hash(floor(a)) * 0.12 + coarse * 0.10 + wear * 0.12;
            let g = abs(fract(a) - 0.5) * tile;
            let bolt = length(g - tile * 0.5 + vec2f(9.));
            let tie = mix(0.38, 1., smoothstep(0.78, 1.65 + foot.x, bolt));
            return vec3f(shade * (0.42 + 0.58 * edge) * tie);
        }
        case 2u: {
            let s = seam(p / 92., 0.002, foot / 92.);
            return vec3f((0.86 + 0.14 * s) * paint * (0.96 + coarse * 0.07));
        }
        case 3u: {
            let a = fract((p.x + p.y * 0.70) / 34.);
            let stripe = smoothstep(0.49, 0.51, a);
            return mix(vec3f(0.022, 0.026, 0.03), vec3f(1., 0.59, 0.045), stripe) * paint;
        }
        case 4u: {
            let a = fract(p.x / 12.);
            let rib = smoothstep(0.05, 0.18, a) * (1. - smoothstep(0.52, 0.72, a));
            let ridge = 0.67 + 0.39 * rib + 0.22 * exp(-pow(abs(a - 0.18) * 30., 2.));
            return vec3f(ridge * paint * (0.91 + 0.13 * coarse));
        }
        case 5u: {
            let s = seam(p / vec2f(44., 52.), 0.021, foot / vec2f(44., 52.));
            return vec3f((0.14 + 0.86 * s) * (0.68 + 0.4 * hash(floor(p / vec2f(44., 52.)))));
        }
        case 6u, 10u: {
            let s = seam(p / vec2f(16., 7.), 0.08, foot / vec2f(16., 7.));
            return vec3f(0.18 + 0.82 * s);
        }
        case 7u: { return vec3f(0.70 + coarse * 0.31 + wear * 0.33); }
        case 8u: { return vec3f(0.74 + 0.4 * noise(p * vec2f(0.01, 0.05) + frame.eye.w * 0.3)); }
        default: { return vec3f(1.); }
    }
}
fn clip_to_uv(c: vec4f) -> vec2f {
    let ndc = c.xy / max(c.w, 0.0001);
    return vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
}
fn basis(n: vec3f) -> mat3x3f {
    let up = select(vec3f(0., 0., 1.), vec3f(1., 0., 0.), abs(n.z) > 0.9);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return mat3x3f(t, b, n);
}
// Build the world-space tangent basis from unwrapped UV gradients. The same
// function accepts the edges of a triangle hit by an inline ray query.
fn perturb(base: vec3f, dx: vec3f, dy: vec3f, ux: vec2f, uy: vec2f, sample_n: vec3f) -> vec3f {
    let det = ux.x*uy.y - ux.y*uy.x;
    let raw_t = dx*uy.y - dy*ux.y;
    let raw_b = dy*ux.x - dx*uy.x;
    let projected = raw_t - base*dot(base,raw_t);
    if abs(det) < 1e-14 || dot(projected,projected) < 1e-20 { return base; }
    let tangent = normalize(projected)*sign(det);
    let ortho = cross(base, tangent);
    let bitangent = ortho*sign(dot(ortho,raw_b)*det);
    // Source VTF maps have a positive green axis toward decreasing V.
    return normalize(tangent*sample_n.x - bitangent*sample_n.y + base*max(0.025,sample_n.z));
}

fn normal_vector(texel: vec3f) -> vec3f {
    return clamp((texel*255.-128.)/127.,vec3f(-1.),vec3f(1.));
}

fn surface_normal(m:Surface,texel:vec3f)->vec3f {
    if m.flags.w==2u {
        let xy=texel.xy*2.-1.;
        return vec3f(xy,sqrt(max(0.001,1.-dot(xy,xy))));
    }
    return normal_vector(texel);
}

// Two free paths in a thin slab. Short-wave blue and red light are
// absorbed faster than green. The micro-normal field broadens the exit lobe.
fn leaf_diffusion(m:Surface, uv:vec2f, du:vec2f, dv:vec2f, n:vec3f, v:vec3f, sun:vec3f, opacity:f32)->vec3f {
    let thickness=m.physical.y * mix(0.58,1.2,opacity);
    let extinction=vec3f(2.5,1.24,3.8);
    let depth=thickness/(0.34+0.66*abs(dot(n,sun)));
    let direct=exp(-extinction*depth);
    let scattered=exp(-extinction*thickness*1.35);
    let radius=vec2f(2.6,0.)/m.normal_rect.zw;
    let slope=(normal_sample(m,uv+radius,du,dv).xy+normal_sample(m,uv-radius,du,dv).xy+
        normal_sample(m,uv+radius.yx,du,dv).xy+normal_sample(m,uv-radius.yx,du,dv).xy)*0.5-1.;
    let wrap=clamp((0.42-dot(n,sun)+0.23*slope.y)/1.42,0.,1.);
    let phase=pow(max(0.,dot(v,-sun)),5.);
    return (0.32*scattered+direct*(0.39+phase*0.72))*wrap;
}

// Packed quadrants have no gutter. Keep the coarser of the two mip
// footprints inside its own tile, including on oblique surfaces.
fn tile_uv(m: Surface, uv: vec2f, ux: vec2f, uy: vec2f) -> vec2f {
    if m.flags.w != 2u { return fract(uv); }
    let footprint = vec2f(max(length(ux), length(uy)));
    let pad = min(vec2f(0.125), max(0.51/m.rect.zw, footprint*1.1));
    return clamp(fract(uv), pad, 1.-pad);
}

fn normal_sample(m: Surface, uv: vec2f, ux: vec2f, uy: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(normal_atlas));
    let scale = m.normal_rect.zw / size;
    let origin = m.normal_rect.xy / size;
    let layer = i32(m.detail.x)-1;
    let p = origin + tile_uv(m,uv,ux,uy)*scale;
    return textureSampleGrad(normal_atlas,linear_sampler,p,layer,ux*scale,uy*scale);
}
fn normal_texel(m: Surface, uv: vec2f, ux: vec2f, uy: vec2f) -> vec3f {
    return normal_vector(normal_sample(m,uv,ux,uy).rgb);
}

// The scalar patch and its three radiosity directions are adjacent. Flat
// normals should preserve the scalar exposure, even after HDR compression.
fn baked_light(lm: vec2f, ts: vec3f) -> vec3f {
    let size = vec2f(textureDimensions(lightmap));
    let uv = lm / size;
    let base = textureSampleLevel(lightmap,linear_sampler,uv,0.);
    let scalar = 4.*base.rgb*base.rgb;
    let stride = round(base.a*255.);
    if stride < 1. || stride >= 255. || dot(ts.xy,ts.xy) < 0.00001 {
        return scalar;
    }
    let step_uv = vec2f(stride/size.x,0.);
    let a = textureSampleLevel(lightmap,linear_sampler,uv+step_uv,0.).rgb;
    let b = textureSampleLevel(lightmap,linear_sampler,uv+2.*step_uv,0.).rgb;
    let c = textureSampleLevel(lightmap,linear_sampler,uv+3.*step_uv,0.).rgb;
    let proj = max(vec3f(
        dot(ts, vec3f(0.81649658,0.,0.57735027)),
        dot(ts, vec3f(-0.40824829,0.70710678,0.57735027)),
        dot(ts, vec3f(-0.40824829,-0.70710678,0.57735027))
    ), vec3f(0.));
    let weights = proj*proj / max(dot(proj,proj),0.0001);
    let weighted = a*a*weights.x + b*b*weights.y + c*c*weights.z;
    let mean = (a*a+b*b+c*c)/3.;
    return scalar * (weighted+0.0001) / (mean+0.0001);
}

fn road_grain(p:vec2f) -> f32 {
    return noise(p*19.)*0.7+noise(p*53.)*0.3;
}
fn water_level(p:vec2f,grain:f32) -> f32 {
    let basin=noise(p*vec2f(0.82,0.59)+9.)*0.65+noise(p*2.7)*0.24+noise(p*11.5)*0.08+noise(p*44.)*0.03;
    return basin+0.083*grain+0.041*noise(p*0.51+23.)-0.017;
}
fn submerged(i:Varyings) -> bool {
    if frame.sky_rects[0].z>0.5 && i.lm.x< -5.5 {
        let p=i.pos.xy*0.0254+vec2f(2.42,-0.17);
        return water_level(p,road_grain(p))>0.766;
    }
    return false;
}

@fragment fn fs_depth(i: Varyings) {
    let m=surfaces[i.mat];
    let scale=m.rect.zw/vec2f(textureDimensions(atlas));
    let ux=dpdx(i.uv);
    let uy=dpdy(i.uv);
    let dx=ux*scale;
    let dy=uy*scale;
    if m.detail.y!=0u || submerged(i) {discard;}
    if m.flags.y!=0u && m.flags.w!=0u {
        let st=(m.rect.xy+tile_uv(m,i.uv,ux,uy)*m.rect.zw)/vec2f(textureDimensions(atlas));
        if textureSampleGrad(atlas,linear_sampler,st,i32(m.flags.z),dx,dy).a<m.physical.z {discard;}
    }
}

// Warped cell borders break asphalt into irregular plates. Keep only a
// subset of the edges so the fracture network never forms regular tiles.
fn fracture(uv:vec2f, foot:f32) -> f32 {
    let c=floor(uv);
    let at=fract(uv);
    var a=8.;
    var b=8.;
    for(var j=-1;j<2;j++){
        for(var i=-1;i<2;i++){
            let o=vec2f(f32(i),f32(j));
            let jitter=vec2f(hash(c+o),hash(c+o+37.8));
            let p=o+0.07+0.86*jitter-at;
            let r=dot(p,p);
            b=min(b,max(a,r));
            a=min(a,r);
        }
    }
    let spread=0.005+foot;
    return (1.-smoothstep(0.,spread*1.65,sqrt(b)-sqrt(a)))*min(1.,0.019/spread);
}

@fragment fn fs(i: Varyings) -> WorldOut {
    let m = surfaces[i.mat];
    let leaf=m.flags.w==2u && m.flags.y!=0u;
    let geometric = normalize(select(i.normal,-i.normal,leaf && dot(i.normal,frame.eye.xyz-i.pos)<0.));
    var n = geometric;
    let dp_x = dpdx(i.pos);
    let dp_y = dpdy(i.pos);
    let duv_x = dpdx(i.uv);
    let duv_y = dpdy(i.uv);
    let v = normalize(frame.eye.xyz - i.pos);
    let l = frame.sun.xyz;
    let h = normalize(l + v);
    let size = vec2f(textureDimensions(atlas));
    let st = (m.rect.xy + tile_uv(m,i.uv,duv_x,duv_y) * m.rect.zw) / size;
    let dx = dpdx(i.uv) * m.rect.zw / size;
    let dy = dpdy(i.uv) * m.rect.zw / size;
    let foot = max(fwidth(i.coord), vec2f(0.01));
    let ground_foot = fwidth(i.pos.xy / 32.);
    if m.detail.y != 0u || submerged(i) { discard; }
    var albedo = pow(max(m.color_emission.xyz * i.tint.xyz, vec3f(0.)), vec3f(2.2));
    var alpha = 1.;
    if m.flags.w != 0u {
        let sample_color = textureSampleGrad(atlas, linear_sampler, st, i32(m.flags.z), dx, dy);
        if m.flags.y != 0u && sample_color.w < m.physical.z { discard; }
        albedo *= sample_color.rgb;
        alpha = sample_color.w;
    } else if m.flags.x != 0u {
        albedo *= pattern(m.flags.x, i.coord, foot);
    }
    let water = m.flags.x == 8u;
    var ts_normal = vec3f(0.,0.,1.);
    let has_normal = m.detail.x > 0u && frame.shading.x != 0u;
    let phong = m.flags.x == 13u && m.flags.w != 0u;
    var spec_mask = 1.;
    if has_normal {
        if water {
            let drift = frame.eye.w * vec2f(0.026,0.017);
            let wave_a = normal_texel(m,i.uv+drift,duv_x,duv_y);
            let wave_b = normal_texel(m,i.uv*1.71-drift.yx,duv_x*1.71,duv_y*1.71);
            ts_normal = normalize(vec3f(wave_a.xy+0.56*wave_b.xy, max(wave_a.z,0.33)));
        } else {
            let packed = normal_sample(m,i.uv,duv_x,duv_y);
            ts_normal = surface_normal(m,packed.rgb);
            if phong { spec_mask = packed.a; }
        }
        n = perturb(geometric,dp_x,dp_y,duv_x,duv_y,ts_normal);
    } else if water && abs(geometric.z) > 0.8 && m.detail.x == 0u {
        let t = frame.eye.w;
        let p = i.pos.xy;
        let a1 = cos(dot(p, vec2f(0.08,0.13)) + 1.2*t);
        let a2 = sin(dot(p, vec2f(-0.2,0.056)) + 0.9*t);
        let swell = noise(p * 0.025 + vec2f(-0.19,0.06)*t);
        n = normalize(geometric + vec3f(a1*0.049+a2*0.035, a2*0.06+swell*0.09-0.045, 0.));
    }
    let hd=m.flags.w==2u;
    var puddle=0.;
    var corrosion=0.;
    var film=0.;
    let wp=i.pos*0.0254;
    if hd && m.flags.x==46u {
        // Senescent grasses retain fine variation in blade luminance.
        let dry=0.43+0.54*smoothstep(0.21,0.61,noise(wp.xy*0.49));
        let y=dot(albedo,vec3f(0.27,0.60,0.13));
        albedo=mix(albedo,y*vec3f(1.14,0.87,0.55),dry)*1.61;
    }
    if hd && m.flags.x==45u {
        let luma=dot(albedo,vec3f(0.24,0.67,0.09));
        albedo=mix(albedo,luma*vec3f(1.,0.98,0.72),0.38)*1.23;
    }
    if hd && m.flags.x==40u {
        // Break up periodic features on extended ground planes with a
        // second, rotated sample at a non-commensurate world scale.
        let rot=mat2x2f(vec2f(0.23,0.31),vec2f(-0.31,0.23));
        let p=tile_uv(m,rot*i.uv,rot*duv_x,rot*duv_y);
        let other=textureSampleGrad(atlas,linear_sampler,(m.rect.xy+p*m.rect.zw)/size,i32(m.flags.z),rot*dx,rot*dy);
        let variation=noise(wp.xy*0.18)+noise(wp.xy*0.052)*0.48;
        let tint=pow(max(m.color_emission.xyz*i.tint.xyz,vec3f(0.)),vec3f(2.2));
        albedo=mix(albedo,tint*other.rgb,smoothstep(0.36,1.08,variation)*0.71);
        let value=dot(albedo,vec3f(0.27,0.63,0.10));
        albedo=mix(albedo,value*vec3f(1.0,1.03,0.81),0.56)*(0.71+variation*0.5);
    }
    if hd && m.flags.x==47u {
        albedo*=vec3f(0.81,0.83,0.81)*(0.52+noise(wp.xy*0.71));
        film=0.54*smoothstep(0.2,0.9,noise(wp.xy*2.7));
    }
    if hd && m.flags.x==48u {
        let stratum=noise(vec2f(wp.z*2.8,wp.x*0.04+wp.y*0.02));
        let rock=dot(albedo,vec3f(0.31,0.54,0.15));
        albedo=mix(albedo,rock*vec3f(1.05,0.96,0.87),0.59)*(0.53+0.8*stratum+0.79*noise(wp.xy*0.22)+0.42*noise(wp.xy*2.2));
        if i.lm.x< -2.5 {
            // Leached mineral band on the rim, washed out by granular runoff.
            let height=-i.lm.y-1.;
            let grit=noise(wp.xy*0.52)*0.82+noise(wp.xy*3.1)*0.18;
            let band=smoothstep(0.24,0.75,height+0.19*grit);
            let seam=noise(vec2f(wp.z*1.1+grit,wp.x*0.26+wp.y*0.06));
            let ash=mix(vec3f(0.31,0.29,0.28),vec3f(1.44,1.27,1.15),band*(0.36+grit));
            albedo*=ash*(0.73+seam*0.62);
        }
    }
    if hd && m.flags.x==41u {
        let p=wp.xy+vec2f(2.42,-0.17);
        let shoulder=max(0.,-i.lm.y-1.);
        let roadfoot=max(length(dp_x),length(dp_y))*0.0254;
        let grain=road_grain(p);
        let warp=vec2f(noise(p*3.81),noise(p*4.29+12.))*0.18+grain*0.09;
        let wash=noise(p*1.15)*0.72+grain*0.28;
        let mask=smoothstep(0.16,0.77,wash);
        let fissure=fracture((p+warp)*0.94,roadfoot)*mask
             +fracture((p+warp*0.71)*3.2,roadfoot*3.2)*smoothstep(0.44,0.86,wash)*0.84;
        let dirt=1.-smoothstep(-0.2,0.27,shoulder-0.64*wash+0.02);
        let mud_id=frame.sky_rects[0].w;
        let irregularity=noise(p*0.44)*0.6+noise(p*2.8+3.)*0.4;
        albedo*=mix(vec3f(0.82,0.78,0.74),vec3f(1.31,1.29,1.29),irregularity);
        if mud_id>0. && dirt+fissure>0.015 {
            let soil=surfaces[u32(mud_id)-1u];
            let u=tile_uv(soil,i.uv*3.8,duv_x*3.8,duv_y*3.8);
            let texel=textureSampleGrad(atlas,linear_sampler,(soil.rect.xy+u*soil.rect.zw)/size,i32(soil.flags.z),dx*1.9,dy*1.9);
            let clay=texel.rgb*vec3f(0.54,0.45,0.36);
            albedo=mix(albedo,clay,clamp(dirt+fissure*0.45,0.,1.));
            if has_normal && dirt>0.05 {
                let nm=surface_normal(soil,normal_sample(soil,i.uv*3.8,duv_x*3.8,duv_y*3.8).xyz);
                n=normalize(mix(n,perturb(geometric,dp_x,dp_y,duv_x,duv_y,nm),dirt));
            }
        }
        let depress=water_level(p,grain)-0.115*dirt;
        puddle=smoothstep(0.758,0.773,depress);
        film=smoothstep(0.36,0.74,depress);
        albedo*=(1.-0.49*film)*(1.-0.79*min(1.,fissure));
        let waves=vec2f(sin(dot(wp.xy,vec2f(11.,19.))+frame.eye.w*1.4),sin(p.y*38.+p.x*15.-frame.eye.w));
        n=normalize(mix(n,vec3f(waves*0.0031,1.),puddle*0.996));
    }
    if hd && m.flags.x==42u {
        let wall=vec2f(wp.x+wp.y,-wp.z);
        let runoff=noise(wall*vec2f(3.2,0.34))*0.63+noise(wall*vec2f(18.,0.87))*0.37;
        albedo*=mix(vec3f(0.4,0.31,0.22),vec3f(1.),smoothstep(0.16,0.55,runoff));
    }
    if hd && m.flags.x==43u {
        let steel_uv=vec2f(wp.x*0.73+wp.y,wp.z+wp.x*0.44);
        let grain=noise(steel_uv*89.7);
        let oxid=noise(steel_uv*7.3)*0.49+grain*0.35+noise(steel_uv*214.)*0.16;
        corrosion=smoothstep(0.48,0.76,oxid);
        let iron=mix(vec3f(0.69,0.77,0.86),vec3f(1.44,0.93,0.68),corrosion);
        albedo=albedo*iron*(0.58+0.72*grain)+vec3f(0.019,0.013,0.008)*corrosion*m.physical.y;
    }
    let ray_origin = i.pos + geometric * clamp(0.18+length(i.pos-frame.eye.xyz)*0.00014,0.18,0.95);
    let nl = max(dot(n, l), 0.);
    let nv = max(dot(n, v), 0.01);
    let nh = max(dot(n, h), 0.);
    let vh = max(dot(v, h), 0.);
    let base_rough=select(m.physical.x,alpha,phong);
    let rough = mix(clamp(select(base_rough,m.physical.x*0.4+alpha*0.6,hd && !leaf)-film*0.21+corrosion*0.18,0.16,1.),0.058,puddle);
    let reflect_mask = select(1., 1. - alpha, m.detail.w != 0u);
    let metallic = select(m.physical.y*(1.-corrosion*0.94),0.,leaf);
    let a = rough * rough;
    let d = nh * nh * (a * a - 1.) + 1.;
    let dist = a * a / (3.14159 * d * d + 0.00001);
    let k = (rough + 1.) * (rough + 1.) * 0.125;
    let vis = 0.25 / (mix(nv, 1., k) * mix(nl, 1., k));
    let f0 = mix(vec3f(0.035), albedo, metallic);
    let fres = f0 + (1. - f0) * pow(1. - vh, 5.);
    let spec = dist * vis * fres;

    var sun_vis = 1.;
    if frame.flags.y != 0u && nl > 0. {
        if frame.rt_flags.x != 0u && nl > 0. && !leaf {
            sun_vis = rt_sun_shadow(ray_origin, n, i.clip.xy);
            if hd {sun_vis=min(sun_vis,shadow_map_sample(i.pos,n));}
        } else {
            sun_vis = shadow_map_sample(i.pos, n);
        }
    }
    let direct = nl * select(vec3f(1.,0.86,0.67),vec3f(0.91,0.95,1.),hd) * frame.sun.w * sun_vis;

    let use_relight = frame.rt_flags.w != 0u || frame.rt_flags.z==2u;
    let baked = i.lm.x >= 0. && !use_relight;

    var ambient = mix(vec3f(0.18, 0.18, 0.20), vec3f(0.45, 0.60, 0.80), n.z * 0.5 + 0.5);
    if hd {
        let hemi=n.z*0.5+0.5;
        ambient=mix(vec3f(0.14,0.13,0.11),vec3f(0.6,0.65,0.72),hemi);
        if m.flags.x==42u {
            let near_base=max(0.,-i.lm.y-1.);
            albedo*=mix(vec3f(0.36,0.32,0.27),vec3f(1.),smoothstep(0.1,1.52,near_base+noise(wp.xy*3.)*0.29));
        }
    }
    if frame.rt_flags.z != 0u && !baked && !leaf {
        let b_n = basis(n);
        let base_seed = ign(i.clip.xy + vec2f(frame.misc.z * 11.7, frame.misc.z * 5.3));
        var gi = vec3f(0.);
        for (var s = 0u; s < 2u; s++) {
            let u1 = fract(base_seed + f32(s) * 0.5);
            let u2 = fract(base_seed * 2.13 + f32(s) * 0.61803399);
            let sin_t = sqrt(u1);
            let cos_t = sqrt(max(0., 1. - u1));
            let phi = u2 * 6.283185;
            let hemi = normalize(b_n * vec3f(cos(phi) * sin_t, sin(phi) * sin_t, cos_t));
            if frame.rt_flags.z==2u {
                gi+=path_light(ray_origin,hemi,i.clip.xy,s);
                continue;
            }
            let hit_gi = rt_shade_hit(ray_origin, hemi, 1600., 1u);
            gi += select(hit_gi.rgb * 0.62, hit_gi.rgb * 0.92, hit_gi.a > 0.5);
        }
        let traced=select(mix(ambient,gi * 0.5,0.72),gi*0.5,frame.rt_flags.z==2u);
        // Keep the low-frequency overcast irradiance as a stable baseline.
        // Bound stochastic residuals on high-frequency scanned surfaces.
        ambient=select(traced,ambient*0.61+min(traced,ambient*1.7)*0.91,hd);
    }

    let refl = reflect(-v, n);
    var env_ref = mix(vec3f(0.18, 0.16, 0.14), vec3f(0.42, 0.64, 0.91), refl.z * 0.5 + 0.5);
    if water || rough < 0.26 {
        env_ref = sky(refl, sky_tex, linear_sampler);
    }
    if frame.rt_flags.y != 0u && (rough < 0.57 || metallic > 0.08) && reflect_mask > 0.05 && !leaf {
        let b_r = basis(refl);
        let rs = ign(i.clip.xy + vec2f(frame.misc.z * 17.3, frame.misc.z * 9.1));
        let spread = rough * rough * 0.39;
        let rr = sqrt(rs) * spread;
        let rphi = fract(rs * 3.7) * 6.283185;
        let sample_dir = normalize(b_r * vec3f(cos(rphi) * rr, sin(rphi) * rr, 1.));
        let rdir=normalize(sample_dir+geometric*max(0.,0.015-dot(sample_dir,geometric)));
        let traced = rt_shade_hit(ray_origin, rdir, 6000., 3u);
        env_ref = mix(env_ref, traced.rgb, select(0.95, 1.0, traced.a > 0.5));
    }

    var irradiance = direct + ambient;
    if leaf {
        let scatter=leaf_diffusion(m,i.uv,duv_x,duv_y,n,v,l,alpha);
        let open=select(shadow_map_sample(i.pos,n),sun_vis,nl>0.);
        irradiance=ambient*(0.62+open*0.34)+direct*0.72+scatter*(ambient*0.64+frame.sun.w*open);
    }
    let fresnel = f0 + (1. - f0) * pow(1. - nv, 5.);
    let reflectance = fresnel * (1. - rough) * (1. - rough) * reflect_mask;
    var glossy = min(spec * direct, vec3f(4.)) + env_ref * reflectance;
    if baked {
        irradiance = baked_light(i.lm,ts_normal) + 0.056;
        glossy = min(spec * direct, vec3f(0.7)) * 0.15 + env_ref * reflectance * select(0.23, 0.78, frame.rt_flags.y != 0u);
    } else {
        if frame.misc.x > 0.5 && !use_relight {
            irradiance *= 0.48;
            if i.ambient.x != 0u {
                let local = cube_light(i.ambient, n);
                irradiance = local * 0.90 + ambient*0.30 + direct * (0.17 + 0.28 * min(local.g,1.));
            }
        }
        for (var j = 0u; j < 16u; j++) {
            let light = frame.lights[j];
            if light.position.w <= 0. { break; }
            let dir = light.position.xyz - i.pos;
            let r = length(dir);
            let falloff = clamp(1. - r / light.position.w, 0., 1.);
            if falloff <= 0. { continue; }
            let ldir = dir / max(r, 0.01);
            let ndl = max(dot(n, ldir), 0.);
            if ndl <= 0. { continue; }
            var lvis = 1.;
            if frame.rt_flags.x != 0u && j < 4u {
                if rt_occluded(ray_origin, ldir, max(r - 2.0, 1.0)) {
                    lvis = 0.;
                }
            }
            irradiance += light.color.rgb * ndl * falloff * falloff * 2.5 * lvis;
        }
    }
    let range = distance(frame.eye.xyz, i.pos);
    if frame.lamp.w > 0.5 && range < 1050. {
        let radius = dot(-v,frame.lamp.xyz);
        let spot = smoothstep(0.855,0.967,radius) * (0.68+0.32*smoothstep(0.967,1.,radius));
        let fade = 1. - smoothstep(540.,1050.,range);
        if spot > 0. && (frame.rt_flags.x == 0u || !rt_occluded(ray_origin,v,max(1.,range-3.))) {
            let power = spot * fade * 2.8 / (1. + range*range*0.000011);
            irradiance += vec3f(1.,0.965,0.88) * power * nv;
            glossy += fresnel * pow(nv, 16.) * power * (1. - rough);
        }
    }
    // The first-person pass has no baked probe at the weapon. Use a soft
    // fill from the upper hemisphere without increasing specular energy.
    if phong && i.tint.w == 0.4375 {
        irradiance += vec3f(0.15,0.16,0.17) * (0.8+0.2*n.z);
    }
    var color = albedo * (1. - metallic * 0.65) * irradiance + glossy * spec_mask + albedo * m.color_emission.a * alpha;
    if m.detail.z != 0u { color = albedo; }
    if puddle>0. {
        let coat=0.026+0.974*pow(1.-nv,5.);
        color=mix(color,albedo*irradiance*0.32+env_ref*coat*5.7,puddle);
    }
    if water {
        let deep = vec3f(0.025, 0.104, 0.103) * (0.5 + max(0., n.z) * 0.33);
        color = mix(deep,env_ref,0.17 + 0.83*pow(1. - nv,4.)) + min(spec * direct, vec3f(2.));
    }
    color = distance_fog(color, range);
    switch frame.flags.x {
        case 1u: { color = albedo; }
        case 2u: { color = n * 0.5 + 0.5; }
        case 3u: { color = irradiance; }
        default: {}
    }
    if frame.misc.y > 0.5 && n.z > 0.99 {
        let grid = seam(i.pos.xy / 32., 0.003, ground_foot);
        color = mix(color, vec3f(0.40, 0.65, 0.87), (1. - grid) * 0.46 * (1. - smoothstep(250., 1000., range)));
    }
    let motion = clip_to_uv(i.prev_clip) - clip_to_uv(i.curr_clip);
    return WorldOut(vec4f(color, 1. + i.tint.w), motion);
}

@fragment fn fs_blend(i: Varyings) -> WorldOut {
    let m = surfaces[i.mat];
    let scale = m.rect.zw / vec2f(textureDimensions(atlas));
    let dx = dpdx(i.uv) * scale;
    let dy = dpdy(i.uv) * scale;
    let ux = dpdx(i.uv);
    let uy = dpdy(i.uv);
    let px = dpdx(i.pos);
    let py = dpdy(i.pos);
    if m.detail.y == 0u { discard; }
    let st = m.rect.xy / vec2f(textureDimensions(atlas)) + fract(i.uv) * scale;
    let texel = textureSampleGrad(atlas,linear_sampler,st,i32(m.flags.z),dx,dy);
    if m.flags.y != 0u && texel.a < m.physical.z { discard; }
    let alpha = clamp(texel.a * m.physical.w,0.,1.);
    let albedo = texel.rgb * pow(max(i.tint.rgb*m.color_emission.rgb,vec3f(0.)),vec3f(2.2));
    let dist = distance(frame.eye.xyz, i.pos);
    if m.flags.x == 11u {
        // Additive light volumes do not occlude either sky or geometry.
        let fade = smoothstep(3., 40., dist) * (1.-smoothstep(1800.,6500.,dist));
        return WorldOut(vec4f(albedo * alpha * 0.24 * fade,0.),vec2f(0.));
    }
    let v = normalize(frame.eye.xyz - i.pos);
    var n = normalize(i.normal);
    var ts_normal = vec3f(0.,0.,1.);
    if m.detail.x > 0u && frame.shading.x != 0u {
        ts_normal = normal_texel(m,i.uv,ux,uy);
        n = perturb(n,px,py,ux,uy,ts_normal);
    }
    var illumination = vec3f(0.57);
    if i.lm.x>=0. { illumination = baked_light(i.lm,ts_normal) + 0.056; }
    if m.detail.z != 0u { illumination = vec3f(1.); }
    let fresnel = pow(1. - clamp(abs(dot(v, n)),0.,1.), 4.);
    let color = albedo * (illumination + m.color_emission.w) + vec3f(0.45,0.58,0.67) * fresnel * (1.-m.physical.x);
    return WorldOut(vec4f(distance_fog(color,dist)*alpha,alpha),vec2f(0.));
}
