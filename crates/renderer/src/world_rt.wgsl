struct RtVertex {
    pos: vec3f,
    material: u32,
    normal: vec3f,
    _pad: u32,
    uv: vec2f,
    lm: vec2f,
}
struct RtInstance {
    model: mat4x4f,
    tint: vec4f,
    info: vec4u, // [first_vertex, first_index, material_override, mesh_id]
}
@group(0) @binding(10) var tlas: acceleration_structure;
@group(0) @binding(11) var<storage, read> rt_vertices: array<RtVertex>;
@group(0) @binding(12) var<storage, read> rt_indices: array<u32>;
@group(0) @binding(13) var<storage, read> rt_instances: array<RtInstance>;

// Only masked geometry in external surface banks is marked non-opaque.
// Evaluate the actual needle / blade at the candidate barycentrics.
fn covered_triangle(id:u32, primitive:u32, bary:vec2f, distance:f32)->bool{
    let inst=rt_instances[id];
    let base=inst.info.y+primitive*3u;
    let a=rt_vertices[inst.info.x+rt_indices[base]];
    let m=surfaces[select(a.material,inst.info.z,inst.info.z!=0xffffffffu)];
    if m.flags.y==0u {return true;}
    let b=rt_vertices[inst.info.x+rt_indices[base+1u]];
    let c=rt_vertices[inst.info.x+rt_indices[base+2u]];
    let uv=a.uv*(1.-bary.x-bary.y)+b.uv*bary.x+c.uv*bary.y;
    let mip=clamp(log2(max(distance*0.004,1.)),0.,5.);
    let pad=vec2f(exp2(mip))/m.rect.zw;
    let st=(m.rect.xy+clamp(fract(uv),pad,1.-pad)*m.rect.zw)/vec2f(textureDimensions(atlas));
    return textureSampleLevel(atlas,linear_sampler,st,i32(m.flags.z),mip).a>=m.physical.z;
}

fn rt_occluded(origin: vec3f, dir: vec3f, tmax: f32) -> bool {
    var rq: ray_query;
    let desc = RayDesc(
        RAY_FLAG_TERMINATE_ON_FIRST_HIT,
        1u,
        0.5,
        tmax,
        origin,
        dir,
    );
    rayQueryInitialize(&rq, tlas, desc);
    while rayQueryProceed(&rq) {
        let c=rayQueryGetCandidateIntersection(&rq);
        if covered_triangle(c.instance_custom_data,c.primitive_index,c.barycentrics,c.t) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    let hit = rayQueryGetCommittedIntersection(&rq);
    return hit.kind != RAY_QUERY_INTERSECTION_NONE;
}
fn rt_sun_shadow(origin: vec3f, normal: vec3f, pixel: vec2f) -> f32 {
    let basis_l = basis(frame.sun.xyz);
    let seed = ign(pixel + vec2f(frame.misc.z * 7.13, frame.misc.z * 3.71));
    var lit = 0.;
    for (var s = 0u; s < 2u; s++) {
        let r = sqrt(fract(seed + f32(s) * 0.5));
        let ang = (fract(seed * 1.7 + f32(s) * 0.5) + f32(s) * 0.37) * 6.283185;
        let offset = vec2f(cos(ang), sin(ang)) * r * 0.018;
        let dir = normalize(basis_l * vec3f(offset.x, offset.y, 1.));
        if dot(dir, normal) > 0.0 {
            if !rt_occluded(origin, dir, 12000.) {
                lit += 1.;
            }
        }
    }
    return lit * 0.5;
}
struct PathVertex {
    position: vec3f,
    normal: vec3f,
    albedo: vec3f,
    direct: vec3f,
}
fn rt_sample(origin: vec3f, dir: vec3f, tmax: f32, vertex:ptr<function,PathVertex>,mask:u32) -> vec4f {
    var rq: ray_query;
    let desc = RayDesc(0u, mask, 0.75, tmax, origin, dir);
    rayQueryInitialize(&rq, tlas, desc);
    while rayQueryProceed(&rq) {
        let c=rayQueryGetCandidateIntersection(&rq);
        if covered_triangle(c.instance_custom_data,c.primitive_index,c.barycentrics,c.t) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind != RAY_QUERY_INTERSECTION_TRIANGLE {
        return vec4f(sky(dir, sky_tex, linear_sampler), 0.);
    }
    let inst = rt_instances[hit.instance_custom_data];
    let idx_base = inst.info.y + hit.primitive_index * 3u;
    let v_base = inst.info.x;
    let v0 = rt_vertices[v_base + rt_indices[idx_base]];
    let v1 = rt_vertices[v_base + rt_indices[idx_base + 1u]];
    let v2 = rt_vertices[v_base + rt_indices[idx_base + 2u]];
    let w1 = hit.barycentrics.x;
    let w2 = hit.barycentrics.y;
    let w0 = 1. - w1 - w2;
    let local_n = normalize(v0.normal * w0 + v1.normal * w1 + v2.normal * w2);
    let scale = vec3f(length(inst.model[0].xyz), length(inst.model[1].xyz), length(inst.model[2].xyz));
    var n = normalize((inst.model * vec4f(local_n / max(scale * scale, vec3f(1e-6)), 0.)).xyz);
    if dot(n, dir) > 0. { n = -n; }
    let uv = v0.uv * w0 + v1.uv * w1 + v2.uv * w2;
    let lm = v0.lm * w0 + v1.lm * w1 + v2.lm * w2;
    let mat_id = select(v0.material, inst.info.z, inst.info.z != 0xffffffffu);
    let m = surfaces[mat_id];
    let edge1=(inst.model*vec4f(v1.pos-v0.pos,0.)).xyz;
    let edge2=(inst.model*vec4f(v2.pos-v0.pos,0.)).xyz;
    let face=normalize(cross(edge1,edge2));
    let geometric=select(face,-face,dot(face,dir)>0.);
    if dot(n,geometric)<0. {n=geometric;}
    var ts_normal = vec3f(0.,0.,1.);
    if m.detail.x > 0u && frame.shading.x != 0u {
        let size_n = vec2f(textureDimensions(normal_atlas));
        let st_n = (m.normal_rect.xy + tile_uv(m,uv,vec2f(0.0005),vec2f(0.)) * m.normal_rect.zw) / size_n;
        ts_normal = surface_normal(m,textureSampleLevel(normal_atlas,linear_sampler,st_n,i32(m.detail.x)-1,2.).rgb);
        n=perturb(n,edge1,edge2,v1.uv-v0.uv,v2.uv-v0.uv,ts_normal);
        if dot(n,geometric)<0.08 {n=geometric;}
    }
    var albedo = pow(max(m.color_emission.xyz * inst.tint.xyz, vec3f(0.)), vec3f(2.2));
    if m.flags.w != 0u {
        let size = vec2f(textureDimensions(atlas));
        let st = (m.rect.xy + tile_uv(m,uv,vec2f(0.0005),vec2f(0.)) * m.rect.zw) / size;
        albedo *= textureSampleLevel(atlas, linear_sampler, st, i32(m.flags.z), 2.).rgb;
    } else if m.flags.x != 0u {
        let hit_pos = origin + dir * hit.t;
        let coord = select(select(hit_pos.xz, hit_pos.yz, abs(n.x) > 0.5), hit_pos.xy, abs(n.z) > 0.5);
        albedo *= pattern(m.flags.x, coord, vec2f(2.5));
    }
    let hit_pos = origin + dir * hit.t + geometric * 1.1;
    let nl = max(dot(n, frame.sun.xyz), 0.);
    var sun_vis = select(0.,1.,frame.flags.y==0u);
    if nl > 0. && frame.flags.y != 0u {
        if !rt_occluded(hit_pos, frame.sun.xyz, 12000.) {
            sun_vis = 1.;
        }
    }
    var irr = nl * vec3f(1., 0.86, 0.67) * frame.sun.w * sun_vis
        + mix(vec3f(0.14, 0.14, 0.16), vec3f(0.38, 0.52, 0.72), n.z * 0.5 + 0.5);
    if frame.rt_flags.w == 0u && lm.x >= 0. {
        irr = baked_light(lm,ts_normal) + 0.032;
    }
    let color = albedo * irr + albedo * m.color_emission.a;
    (*vertex)=PathVertex(hit_pos,n,clamp(albedo,vec3f(0.),vec3f(0.98)),albedo*(nl*vec3f(1.,0.86,0.67)*frame.sun.w*sun_vis+m.color_emission.a));
    return vec4f(distance_fog(color, hit.t), 1.);
}
fn rt_shade_hit(origin:vec3f, dir:vec3f, tmax:f32, mask:u32)->vec4f {
    var vertex:PathVertex;
    return rt_sample(origin,dir,tmax,&vertex,mask);
}
// Cosine-weighted diffuse paths with explicit visibility to the sun at every hit.
// Lambert's cosine and 1/pi cancel the directional PDF.
fn path_light(start:vec3f, first_dir:vec3f, pixel:vec2f, sample_id:u32)->vec3f {
    var p=start;
    var dir=first_dir;
    var throughput=vec3f(1.);
    var radiance=vec3f(0.);
    for(var bounce=0u;bounce<3u;bounce++){
        var vertex:PathVertex;
        let hit=rt_sample(p,dir,12000.,&vertex,1u);
        if hit.a<0.5 {
            radiance+=throughput*min(hit.rgb,vec3f(8.));
            break;
        }
        let energy=throughput*vertex.direct;
        // Limit high-energy outliers without shifting the tint of emission.
        let peak=max(energy.x,max(energy.y,energy.z));
        radiance+=energy*(16./max(16.,peak));
        throughput*=vertex.albedo;
        p=vertex.position;
        let j=f32(2u*bounce+sample_id)+frame.misc.z*7.;
        let u=hash(pixel+vec2f(11.13,27.7)*j);
        let phi=6.283185*hash(pixel.yx+vec2f(64.93,8.52)*(j+0.53));
        dir=normalize(basis(vertex.normal)*vec3f(sqrt(u)*vec2f(cos(phi),sin(phi)),sqrt(1.-u)));
    }
    return radiance;
}
