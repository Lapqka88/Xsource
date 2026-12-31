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
    grade: array<vec4f,3>,
    effects:vec4f,
}
@group(0) @binding(0) var<uniform> frame: Uniform;

// Use the inverse projection of this frame for both the editor and outdoor view.
fn ao_depth(depth: texture_depth_2d, p: vec2i, max_p: vec2i) -> f32 {
    let z = textureLoad(depth, clamp(p, vec2i(0), max_p), 0);
    return 1. / max(1e-6, frame.inv_vp[3].w + z * frame.inv_vp[2].w);
}
// Opaque equipment writes an exactly representable layer tag. The private
// depth surface is valid only where the current frame carries this tag.
fn equipment_pixel(alpha:f32)->bool {return abs(alpha-1.4375)<0.002;}
fn contact_occlusion(depth: texture_depth_2d, p: vec2i, max_p: vec2i, held:bool) -> f32 {
    let z = ao_depth(depth, p, max_p);
    // Once a subpixel depth step is comparable to the contact bias, an
    // unbounded kernel produces contour lines on hills and distant crowns.
    let visibility = 1. - smoothstep(980., 2150., z);
    if visibility <= 0. {return 1.;}
    let radius = select(clamp(0.075*z,5.,24.),2.4,held)*frame.effects.z;
    let rad = clamp(radius * frame.screen.y / z, 3., 48.);
    var sum = 0.;
    // Interleaved gradient noise stratifies neighbouring pixels. Each
    // opposite pair shares a radius; one rotation replaces twelve sin/cos.
    let rotation = fract(52.982 * fract(dot(vec2f(p),vec2f(0.06711056,0.00583715)))) * 3.14159;
    var axis=vec2f(cos(rotation),sin(rotation));
    for (var i = 0; i < 12; i++) {
        let t = 0.09 + 0.91 * f32(i) / 12.;
        let offset = vec2i(round(axis * rad * t));
        axis=vec2f(-0.737369*axis.x-0.67549*axis.y,0.67549*axis.x-0.737369*axis.y);
        if all(offset==vec2i(0)) || any(p-abs(offset)<vec2i(0)) || any(p+abs(offset)>max_p) {continue;}
        let diff = z - ao_depth(depth, p + offset, max_p);
        let reverse = z - ao_depth(depth, p - offset, max_p);
        // Subtract local plane slope before estimating concavity. Reject
        // unrelated foreground silhouettes and the sky behind small props.
        let bias = radius*(0.002 + t*0.018)+0.000000042*z*z;
        let curvature=diff+reverse;
        let paired=abs(diff)<radius && abs(reverse)<radius;
        let horizon=select(0.18,smoothstep(bias,4.*bias,curvature),paired);
        let falloff=radius*select(0.78,1.3,held);
        let v = max(0., diff - bias);
        let r = max(0., reverse - bias);
        let span=max(0.02,radius*0.058);
        sum += horizon * (v/(v+span)*(1.-smoothstep(0.18*radius,falloff,v)) + r/(r+span)*(1.-smoothstep(0.18*radius,falloff,r)));
    }
    var occlusion=frame.grade[1].w*min(0.55,sum/19.);
    if frame.sky_rects[0].z>0.5 && !held && frame.flags.y!=0u {
        // Trace a short segment toward the sun in the resolved depth field.
        // Thickness rejection prevents unrelated silhouettes leaking across it.
        let uv=(vec2f(p)+0.5)/vec2f(max_p+1);
        let clip=vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),textureLoad(depth,p,0),1.);
        let wp=frame.inv_vp*clip;
        let endpoint=frame.vp_unjittered*vec4f(wp.xyz/wp.w+frame.sun.xyz*min(11.,z*0.057),1.);
        let offset=(endpoint.xy/endpoint.w-clip.xy)*vec2f(0.5,-0.5)*vec2f(max_p);
        var blocker=0.;
        for(var j=1;j<=7;j++){
            let t=f32(j)/7.;
            let at=p+vec2i(round(t*offset));
            if any(at<vec2i(0)) || any(at>max_p) {break;}
            let delta=mix(z,endpoint.w,t)-ao_depth(depth,at,max_p);
            let bias=0.063+z*0.0016;
            blocker=max(blocker,smoothstep(bias,2.*bias,delta)*(1.-smoothstep(2.6,6.,delta))*(1.-t*0.64));
        }
        occlusion+=blocker*0.27;
    }
    return 1. - visibility * min(0.88,occlusion);
}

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
        let upper=textureSampleLevel(sky_faces,sky_filter,st,i32(face),0.).rgb*1.32;
        if frame.sky_rects[0].z<0.5 {return upper;}
        // Two moving decks below the high photographed sky. Project in
        // world space so the seams and reflections move with the clouds.
        let eye=frame.eye.xy*0.0254;
        let run=rd.xy/max(0.075,rd.z+0.063);
        let flow=vec2f(-4.3,1.9)*frame.eye.w;
        let p=(eye+flow+run*360.)/338.;
        let q=(eye+flow*0.65+run*1240.)/715.;
        let humidity=noise(p+noise(p*2.7)*0.27)*0.61+noise(p*3.3)*0.22+noise(p*8.6)*0.12+noise(p*18.)*0.05;
        let thickness=smoothstep(0.29,0.76,humidity);
        let cover=thickness*smoothstep(0.01,0.19,rd.z);
        let mid=mix(upper,vec3f(0.38,0.41,0.47),0.24*smoothstep(0.24,0.88,noise(q)));
        let low=mix(vec3f(0.36,0.40,0.44),vec3f(0.041,0.054,0.079),thickness);
        return mix(mid,low,cover*0.71)+vec3f(0.026,0.03,0.039)*(1.-smoothstep(0.01,0.32,rd.z));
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
    if frame.sky_rects[0].z>0.5 {
        let veil=1.-exp(-t*1.29);
        return mix(c,frame.fog_color.rgb*vec3f(0.96,1.,1.05),veil);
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
        scatter += min(rgb, vec3f(6.)) * smoothstep(frame.grade[2].w, frame.grade[2].w+1.05, value) * (1. - f32(j)*0.075);
    }
    return scatter * (frame.fog_range.w / 6.);
}
// Keep sharpening, grade and film grain out of histories and motion fields.
// A luminance-limited high pass attenuates ringing across dark silhouettes.
fn acutance(c:vec3f, average:vec3f)->vec3f{
    if frame.flags.x!=0u && frame.flags.x!=3u {return c;}
    let y=dot(c,vec3f(0.2126,0.7152,0.0722));
    let delta=c-average;
    let limit=vec3f(0.017)+0.23*c;
    let adapt=0.16+0.84*smoothstep(0.001,0.07,y);
    return max(vec3f(0.),c+clamp(delta,-limit,limit)*frame.grade[0].x*adapt);
}
fn display_rgb(linear:vec3f,uv:vec2f,edge:bool,px:vec2f)->vec4f{
    if edge{return vec4f(1.,0.64,0.17,1.);}
    let lit=frame.flags.x==0u || frame.flags.x==3u;
    var c=max(linear,vec3f(0.));
    var gamma=2.2;
    var grain=0.;
    if lit{
        let a=frame.grade[0];let b=frame.grade[1];let d=frame.grade[2];
        let white=exp2(vec3f(0.378*a.w+0.152*d.z,-0.23*d.z,-0.47*a.w+0.195*d.z));
        let vig=1.-b.y*dot(uv-0.5,uv-0.5);
        let x=c*white*frame.screen.w*(0.81*vig);
        c=clamp(x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14),vec3f(0.),vec3f(1.));
        let luma=dot(c,vec3f(0.2126,0.7152,0.0722));
        if frame.sky_rects[0].z>0.5 {
            let cool=1.-smoothstep(0.008,0.28,luma);
            c=mix(vec3f(luma),c,0.84)*mix(vec3f(1.02,1.01,0.994),vec3f(0.96,0.99,1.04),cool);
            c+=vec3f(0.00155,0.0017,0.002)*cool;
        }
        let stops=d.x*(1.-smoothstep(0.04,0.52,luma))+d.y*smoothstep(0.26,0.93,luma);
        c*=exp2(stops*0.75);
        c=0.2*pow(max(c*5.,vec3f(0.)),vec3f(a.y));
        c=mix(vec3f(dot(c,vec3f(0.2126,0.7152,0.0722))),c,vec3f(a.z));
        gamma*=b.x;
        grain=(hash(px+13.19*frame.misc.z)-0.5)*b.z*0.098*(0.31+2.76*luma*(1.-luma));
    }
    c=pow(clamp(c,vec3f(0.),vec3f(1.)),vec3f(1./gamma));
    return vec4f(c+grain+(hash(px)-0.5)/255.,1.);
}

fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

// A shared pattern in metres for moving foam and the thin residue on the sand.
// Its coverage comes from entrained air. Noise breaks up the boundary and
// the last two bands resolve the menisci of millimetre bubbles up close.
fn foam_cells(x:vec2f,energy:f32,foot:f32)->f32{
    if energy<0.018 {return 0.;}
    let warp=vec2f(noise(x*6.2),noise(x.yx*6.9+5.23))-0.5;
    let v=x+warp*0.069;
    let broad=noise(v*5.4);
    let fingers=noise(v*17.3+warp*0.62);
    let froth=noise(v.yx*53.1);
    let specks=noise(v*154.);
    let mask=0.31*broad+0.31*fingers+0.26*froth+0.24*specks-0.06;
    let aa=0.041+0.1*smoothstep(0.001,0.015,foot);
    let value=mask+min(1.06,energy)*0.412;
    let patches=smoothstep(0.79-aa,0.91+aa,value);
    var detail=1.;
    if foot<0.006 {
        let q=v*126.+warp*2.7;
        let seed=hash(floor(q));
        let offset=fract(q)-0.5+(vec2f(seed,hash(floor(q)+4.67))-0.5)*0.31;
        let rad=length(offset)/(0.18+0.23*seed);
        let rim=1.-smoothstep(0.71,1.,rad);
        detail=1.-0.76*rim*(1.-smoothstep(0.0012,0.006,foot));
    }
    return min(1.,patches*detail+0.12*min(1.,energy)*specks)*smoothstep(0.018,0.31,energy);
}
