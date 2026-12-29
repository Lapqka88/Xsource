@group(0) @binding(1) var hdr: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var motion: texture_2d<f32>;
@group(0) @binding(4) var history_prev: texture_2d<f32>;
@group(0) @binding(5) var lin: sampler;
@group(0) @binding(6) var sky_tex: texture_2d_array<f32>;

@group(0) @binding(7) var gear_depth:texture_depth_2d;
struct TaauOut {
    @location(0) history: vec4f,
    @location(1) color: vec4f,
}

@vertex fn quad(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    return vec4f(f32((id << 1u) & 2u) * 2. - 1., f32(id & 2u) * 2. - 1., 0., 1.);
}

fn rgb_to_ycocg(c: vec3f) -> vec3f {
    return vec3f(
        0.25 * c.r + 0.5 * c.g + 0.25 * c.b,
        0.5 * c.r - 0.5 * c.b,
        -0.25 * c.r + 0.5 * c.g - 0.25 * c.b,
    );
}
fn ycocg_to_rgb(c: vec3f) -> vec3f {
    let t = c.x - c.z;
    return max(vec3f(t + c.y, c.x + c.z, t - c.y), vec3f(0.));
}
fn fetch_hdr(p: vec2i, max_p: vec2i) -> vec4f {
    return textureLoad(hdr, clamp(p, vec2i(0), max_p), 0);
}

@fragment fn resolve(@builtin(position) position: vec4f) -> TaauOut {
    let out_size = frame.output_jitter.xy;
    let in_size = frame.screen.xy;
    let max_in = vec2i(in_size) - 1;
    let uv = position.xy / out_size;
    let p_in = vec2i(floor(uv * in_size));
    let raw = fetch_hdr(p_in, max_in);

    // Selection outline check in internal coordinates.
    let n = fetch_hdr(p_in + vec2i(0, -1), max_in);
    let s = fetch_hdr(p_in + vec2i(0, 1), max_in);
    let e = fetch_hdr(p_in + vec2i(1, 0), max_in);
    let w = fetch_hdr(p_in + vec2i(-1, 0), max_in);
    let sel = raw.a > 1.5;
    let edge = sel != (n.a > 1.5) || sel != (s.a > 1.5) || sel != (e.a > 1.5) || sel != (w.a > 1.5);

    if raw.a < 1. {
        let ray = frame.inv_vp * vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0.95, 1.);
        var sc = raw.rgb + sky(normalize(ray.xyz / ray.w - frame.eye.xyz), sky_tex, lin) * (1.-raw.a);
        let hist = vec4f(sc, 0.);
        return TaauOut(hist,display_rgb(sc,uv,edge,position.xy));
    }

    // Closest-depth dilation for motion vector in 3x3 neighborhood.
    let held=equipment_pixel(raw.a);
    var best_z = 1e9;
    var best_p = p_in;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let q = clamp(p_in + vec2i(dx, dy), vec2i(0), max_in);
            if equipment_pixel(fetch_hdr(q,max_in).a)!=held {continue;}
            var z=textureLoad(depth,q,0);
            if held {z=textureLoad(gear_depth,q,0);}
            if z < best_z {
                best_z = z;
                best_p = q;
            }
        }
    }
    // Negative history depth rejects reprojection across a weapon edge.
    if held {best_z=-best_z;}
    let mv = textureLoad(motion, best_p, 0).xy;
    let prev_uv = uv + mv;

    // 3x3 YCoCg variance clipping bounds.
    var mean = vec3f(0.);
    var m2 = vec3f(0.);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let c = rgb_to_ycocg(fetch_hdr(p_in + vec2i(dx, dy), max_in).rgb);
            mean += c;
            m2 += c * c;
        }
    }
    mean /= 9.;
    let variance = max(m2 / 9. - mean * mean, vec3f(0.));
    let sigma = sqrt(variance);
    let any_rt = (frame.rt_flags.x | frame.rt_flags.y | frame.rt_flags.z | frame.rt_flags.w) != 0u;
    let speed = length(mv * out_size);
    let gamma = select(1.35, select(2.15, 1.35, speed > 0.75), any_rt);
    let lo = mean - sigma * gamma;
    let hi = mean + sigma * gamma;

    // Unjittered bilinear sample of current internal HDR buffer.
    let curr_rgb = textureSampleLevel(hdr, lin, clamp(uv + frame.output_jitter.zw / in_size, vec2f(0.), vec2f(1.)), 0.).rgb;
    var accum = curr_rgb;
    if frame.misc.w > 0.5 && prev_uv.x >= 0. && prev_uv.x <= 1. && prev_uv.y >= 0. && prev_uv.y <= 1. {
        let history = textureSampleLevel(history_prev, lin, prev_uv, 0.);
        let hist_rgb = history.rgb;
        // Clip along one line through the neighbourhood to preserve hue.
        let history_delta=rgb_to_ycocg(hist_rgb)-mean;
        let limits=max(hi-lo,vec3f(0.0001))*0.5;
        let ratio=abs(history_delta)/limits;
        let hist_ycocg = mean+history_delta/max(1.,max(ratio.x,max(ratio.y,ratio.z)));
        let clamped = ycocg_to_rgb(hist_ycocg);
        let base_alpha = select(0.14, 0.08, any_rt);
        let lum=rgb_to_ycocg(curr_rgb).x;
        let change=abs(lum-hist_ycocg.x)/(0.08+max(lum,hist_ycocg.x));
        let reactive=smoothstep(0.24,0.84,change)*select(0.51,0.12,any_rt);
        let alpha = clamp(base_alpha + speed * 0.021 + reactive, base_alpha, 0.78);
        // Depth is stored in half precision; retain a floor at one ULP.
        let disoccluded = (history.a < 0.)!=held || abs(history.a - best_z) > max(0.0005, 0.135 * (1. - abs(best_z)));
        accum = mix(clamped, curr_rgb, select(alpha, 1., disoccluded));
    }

    let cross_avg = 0.25 * (n.rgb + s.rgb + e.rgb + w.rgb);
    var c = acutance(accum,cross_avg);
    let hist_out = vec4f(accum, best_z);
    if frame.flags.z != 0u && frame.flags.x == 0u {
        if held {c*=contact_occlusion(gear_depth,p_in,max_in,true);}
        else {c*=contact_occlusion(depth,p_in,max_in,false);}
    }
    if sel { c = mix(c, vec3f(1., 0.47, 0.12), 0.08); }
    if frame.flags.x == 0u || frame.flags.x == 3u {
        c+=bloom_halo(hdr,lin,uv);
    }
    return TaauOut(hist_out,display_rgb(c,uv,edge,position.xy));
}
