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
fn sky(rd: vec3f) -> vec3f {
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
fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}
