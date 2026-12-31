// Common forward shading uses these fallbacks on adapters without ray queries.
// The host clears all rt_flags when binding this pipeline.
fn rt_occluded(origin: vec3f, dir: vec3f, tmax: f32) -> bool { return false; }
fn rt_sun_shadow(origin: vec3f, normal: vec3f, pixel: vec2f) -> f32 { return shadow_map_sample(origin,normal); }
fn rt_shade_hit(origin: vec3f, dir: vec3f, tmax: f32, mask:u32) -> vec4f {
    return vec4f(sky(dir, sky_tex, linear_sampler),0.);
}
fn path_light(start:vec3f, first_dir:vec3f, pixel:vec2f, sample_id:u32)->vec3f {return vec3f(0.);}
