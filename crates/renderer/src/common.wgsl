struct Light { position: vec4f, color: vec4f };
struct Uniform {
    vp: mat4x4f,
    vp_unjittered: mat4x4f,
    prev_vp: mat4x4f,
    sun_vp: mat4x4f,
    inv_vp: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    screen: vec4f,
    output_jitter: vec4f,
    misc: vec4f,
    flags: vec4u,
    rt_flags: vec4u,
    sky_rects: array<vec4f, 6>,
    fog_color: vec4f,
    fog_range: vec4f,
    lamp: vec4f,
    shading: vec4u,
    lights: array<Light, 16>,
}
@group(0) @binding(0) var<uniform> frame: Uniform;

fn hash(p: vec2f) -> f32 {
    var v = fract(vec3f(p.xyx) * vec3f(0.1031, 0.1030, 0.0973));
    v += dot(v, v.yzx + 33.33);
    return fract((v.x + v.y) * v.z);
}
fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let a = fract(p);
    let u = a * a * (3. - 2. * a);
    return mix(
        mix(hash(i), hash(i + vec2f(1., 0.)), u.x),
        mix(hash(i + vec2f(0., 1.)), hash(i + 1.), u.x),
        u.y,
    );
}
fn sky(rd: vec3f, sky_faces: texture_2d_array<f32>, sky_filter: sampler) -> vec3f {
    if frame.sky_rects[0].x > 0. {
        let a = abs(rd);
        var face = 0u;
        var uv = vec2f(0.);
        if a.z >= max(a.x, a.y) {
            face = select(5u, 4u, rd.z > 0.);
            uv = vec2f(-rd.y, sign(rd.z) * rd.x) / a.z;
        } else if a.x >= a.y {
            face = select(3u, 1u, rd.x > 0.);
            uv = vec2f(-sign(rd.x) * rd.y, -rd.z) / a.x;
        } else {
            face = select(0u, 2u, rd.y > 0.);
            uv = vec2f(sign(rd.y) * rd.x, -rd.z) / a.y;
        }
        let dims = frame.sky_rects[face].xy;
        let st = (0.5 + (uv * 0.5 + 0.5) * (dims - 1.)) / vec2f(textureDimensions(sky_faces));
        return textureSampleLevel(sky_faces, sky_filter, st, i32(face), 0.).rgb * 1.32;
    }
    let z = max(rd.z, 0.);
    let h = pow(z, 0.5);
    var c = mix(vec3f(0.90, 1.08, 1.23), vec3f(0.084, 0.28, 0.54), h);
    let p = rd.xy / (z + 0.07) * 2.3;
    let v = noise(p) + noise(p * 2.3) * 0.5 + noise(p * 5.1) * 0.23 + noise(p * 11.5) * 0.1;
    let cloud = smoothstep(0.87, 1.45, v) * smoothstep(0., 0.22, z);
    c = mix(c, vec3f(1.56, 1.62, 1.63), cloud * 0.77);
    let s = max(dot(frame.sun.xyz, rd), 0.);
    return c + vec3f(1.0, 0.81, 0.57) * (pow(s, 9.) * 0.31 + pow(s, 480.) * 2.3 + smoothstep(0.99982, 0.99994, s) * 7.);
}
fn distance_fog(c: vec3f, d: f32) -> vec3f {
    var t = 1. - exp(-d * frame.screen.z);
    if frame.fog_range.z > 0. {
        t = clamp((d - frame.fog_range.x) / max(frame.fog_range.y - frame.fog_range.x, 0.1), 0., frame.fog_color.a);
    }
    return mix(c, frame.fog_color.rgb, t);
}
fn bloom_halo(tex: texture_2d<f32>, filter_s: sampler, uv: vec2f) -> vec3f {
    if frame.fog_range.w < 0.001 { return vec3f(0.); }
    let radius = vec2f(frame.screen.y / frame.screen.x, 1.) * 0.009;
    var scatter = vec3f(0.);
    for (var j=0; j<8; j++) {
        let angle = f32(j) * 2.39996;
        let tap = uv + vec2f(cos(angle),sin(angle)) * radius * (0.18 + 0.18 * f32(j));
        let rgb = textureSampleLevel(tex, filter_s, tap, 0.).rgb;
        let value = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
        scatter += min(rgb, vec3f(6.)) * smoothstep(0.55, 1.6, value) * (1. - f32(j)*0.075);
    }
    return scatter * (frame.fog_range.w / 6.);
}
fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}
