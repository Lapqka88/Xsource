struct Surface {
    color_emission: vec4f,
    physical: vec4f,
    rect: vec4f,
    flags: vec4u,
}
@group(0) @binding(1) var<storage, read> surfaces: array<Surface>;
@group(0) @binding(2) var atlas: texture_2d_array<f32>;
@group(0) @binding(3) var lightmap: texture_2d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;
@group(0) @binding(5) var shadow_map: texture_depth_2d;
@group(0) @binding(6) var shadow_sampler: sampler_comparison;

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
}
struct Varyings {
    @builtin(position) clip: vec4f,
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) lm: vec2f,
    @location(4) @interpolate(flat) mat: u32,
    @location(5) tint: vec4f,
    @location(6) coord: vec2f,
    @location(7) curr_clip: vec4f,
    @location(8) prev_clip: vec4f,
}
struct WorldOut {
    @location(0) color: vec4f,
    @location(1) motion: vec2f,
}
@vertex fn vs_shadow(i: Input) -> @builtin(position) vec4f {
    let model = mat4x4f(i.a, i.b, i.c, i.d);
    return frame.sun_vp * model * vec4f(i.pos, 1.);
}
@vertex fn vs(i: Input) -> Varyings {
    let model = mat4x4f(i.a, i.b, i.c, i.d);
    let prev_model = mat4x4f(i.pa, i.pb, i.pc, i.pd);
    let world = model * vec4f(i.pos, 1.);
    let prev_world = prev_model * vec4f(i.pos, 1.);
    let scale = vec3f(length(i.a.xyz), length(i.b.xyz), length(i.c.xyz));
    let normal = normalize((model * vec4f(i.normal / (scale * scale), 0.)).xyz);
    var v: Varyings;
    v.clip = frame.vp * world;
    v.curr_clip = frame.vp_unjittered * world;
    v.prev_clip = frame.prev_vp * prev_world;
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
fn shadow(pos: vec3f, normal: vec3f) -> f32 {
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
@fragment fn fs(i: Varyings) -> WorldOut {
    let m = surfaces[i.mat];
    let n = normalize(i.normal);
    let v = normalize(frame.eye.xyz - i.pos);
    let l = frame.sun.xyz;
    let h = normalize(l + v);
    let size = vec2f(textureDimensions(atlas));
    let st = (m.rect.xy + fract(i.uv) * m.rect.zw) / size;
    let dx = dpdx(i.uv) * m.rect.zw / size;
    let dy = dpdy(i.uv) * m.rect.zw / size;
    let foot = max(fwidth(i.coord), vec2f(0.01));
    let ground_foot = fwidth(i.pos.xy / 32.);
    var albedo = pow(max(m.color_emission.xyz * i.tint.xyz, vec3f(0.)), vec3f(2.2));
    var alpha = 1.;
    if m.flags.w != 0u {
        let sample_color = textureSampleGrad(atlas, linear_sampler, st, i32(m.flags.z), dx, dy);
        if m.flags.y != 0u && sample_color.w < 0.42 { discard; }
        albedo *= sample_color.rgb;
        alpha = sample_color.w;
    } else if m.flags.x != 0u {
        albedo *= pattern(m.flags.x, i.coord, foot);
    }
    let nl = max(dot(n, l), 0.);
    let nv = max(dot(n, v), 0.01);
    let nh = max(dot(n, h), 0.);
    let vh = max(dot(v, h), 0.);
    let rough = clamp(m.physical.x, 0.13, 1.);
    let metallic = m.physical.y;
    let a = rough * rough;
    let d = nh * nh * (a * a - 1.) + 1.;
    let dist = a * a / (3.14159 * d * d + 0.00001);
    let k = (rough + 1.) * (rough + 1.) * 0.125;
    let vis = 0.25 / (mix(nv, 1., k) * mix(nl, 1., k));
    let f0 = mix(vec3f(0.035), albedo, metallic);
    let fres = f0 + (1. - f0) * pow(1. - vh, 5.);
    let spec = dist * vis * fres;
    let direct = nl * vec3f(1., 0.86, 0.67) * frame.sun.w * shadow(i.pos, n);
    let ambient = mix(vec3f(0.18, 0.18, 0.20), vec3f(0.45, 0.60, 0.80), n.z * 0.5 + 0.5);
    let refl = reflect(-v, n);
    let sky_ref = mix(vec3f(0.18, 0.16, 0.14), vec3f(0.42, 0.64, 0.91), refl.z * 0.5 + 0.5);
    var irradiance = direct + ambient;
    var glossy = spec * direct + sky_ref * (f0 + (1. - f0) * pow(1. - nv, 5.)) * (1. - rough) * 0.7;
    let baked = i.lm.x >= 0.;
    if baked {
        let b = textureSampleLevel(lightmap, linear_sampler, i.lm / vec2f(textureDimensions(lightmap)), 0.).rgb;
        irradiance = b * b * 4. + 0.032;
        glossy *= 0.12;
    } else {
        if frame.misc.x > 0.5 { irradiance *= 0.48; }
        for (var j = 0u; j < 16u; j++) {
            let light = frame.lights[j];
            if light.position.w <= 0. { break; }
            let dir = light.position.xyz - i.pos;
            let r = length(dir);
            let falloff = clamp(1. - r / light.position.w, 0., 1.);
            let ndl = max(dot(n, dir / max(r, 0.01)), 0.);
            irradiance += light.color.rgb * ndl * falloff * falloff * 2.5;
        }
    }
    var color = albedo * (1. - metallic * 0.65) * irradiance + glossy + albedo * m.color_emission.a * alpha;
    let range = distance(frame.eye.xyz, i.pos);
    color = mix(color, vec3f(0.69, 0.82, 0.94), 1. - exp(-range * frame.screen.z));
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
