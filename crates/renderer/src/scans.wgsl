// Maps packed by examples/pack_beach. The sampler repeats with anisotropic
// filtering. All colour operations here use linear light. Local UVs have +Y
// up. Only the image lookup flips V for the top-down JPEG rows.
@group(0) @binding(7) var dune_colour:texture_2d<f32>;
@group(0) @binding(8) var dune_normal:texture_2d<f32>;
@group(0) @binding(9) var dune_arm:texture_2d<f32>;
@group(0) @binding(10) var scan_colour:texture_2d_array<f32>;
@group(0) @binding(11) var scan_normal:texture_2d_array<f32>;
@group(0) @binding(12) var scan_arm:texture_2d_array<f32>;
@group(0) @binding(13) var scan_filter:sampler;

struct Scan {
    diffuse:vec3f,
    height:f32,
    gradient:vec3f,
    ao:f32,
    rough:f32,
}

struct Span {
    x:vec3f,
    y:vec3f,
}

fn have_scans()->bool {return textureDimensions(scan_colour).x>1u;}

fn relief(xy:vec2f)->vec2f {
    let a=xy*2.-1.;
    return a*inverseSqrt(max(0.25,1.-dot(a,a)));
}

fn sand_scan(p:vec3f,view:vec3f,pixel:Span,close:f32)->Scan {
    let scale=vec2f(0.5,-0.5);
    // A broad, continuous warp breaks the straight repetitions in the dry areas.
    let warp=vec2f(sin(dot(p.xy,vec2f(0.81,1.15))),cos(dot(p.xy,vec2f(1.69,-0.34))));
    var uv=(p.xy+warp*0.128)*scale;
    let dx=pixel.x.xy*scale;
    let dy=pixel.y.xy*scale;
    let h=textureSampleGrad(dune_colour,scan_filter,uv,dx,dy);
    // Small parallax is confined to close, dry views. Deformations and
    // large relief still come from the physical height field.
    let delta=view.xy/max(0.33,view.z)*scale*close*0.017;
    uv+=delta*(h.w-0.56);
    let col=textureSampleGrad(dune_colour,scan_filter,uv,dx,dy);
    let n=textureSampleGrad(dune_normal,scan_filter,uv,dx,dy).xy;
    let arm=textureSampleGrad(dune_arm,scan_filter,uv,dx,dy).xy;
    return Scan(col.rgb,col.w,vec3f(relief(n),0.),arm.x,arm.y);
}

fn project_scan(id:i32,uv:vec2f,gx:vec2f,gy:vec2f)->Scan {
    let flip=vec2f(1.,-1.);
    let p=uv*flip;
    let dx=gx*flip;
    let dy=gy*flip;
    let col=textureSampleGrad(scan_colour,scan_filter,p,id,dx,dy);
    let n=textureSampleGrad(scan_normal,scan_filter,p,id,dx,dy).xy;
    let arm=textureSampleGrad(scan_arm,scan_filter,p,id,dx,dy).xy;
    return Scan(col.rgb,col.w,vec3f(relief(n),0.),arm.x,arm.y);
}

// Triplanar surface gradients stay in the local frame even while a rock rolls.
// A flat normal map leaves the interpolated vertex normal unchanged.
fn stone_scan(p:vec3f,n:vec3f,pixel:Span)->Scan {
    let w=n*n*n*n;
    let a=w/max(0.0001,dot(w,vec3f(1.)));
    let q=p*0.5;
    let dx=pixel.x*0.5;
    let dy=pixel.y*0.5;
    let x=project_scan(0,q.yz,dx.yz,dy.yz);
    let y=project_scan(0,q.zx,dx.zx,dy.zx);
    let z=project_scan(0,q.xy,dx.xy,dy.xy);
    let slope=x.gradient.zxy*a.x+y.gradient.yzx*a.y+z.gradient*a.z;
    return Scan(x.diffuse*a.x+y.diffuse*a.y+z.diffuse*a.z,
        dot(vec3f(x.height,y.height,z.height),a),
        slope-n*dot(n,slope),
        dot(vec3f(x.ao,y.ao,z.ao),a),
        dot(vec3f(x.rough,y.rough,z.rough),a));
}

fn trunk_scan(p:vec3f,pixel:Span,seed:f32)->Scan {
    // Around the cylinder the derivative of atan2 is taken analytically
    // to avoid a low-resolution stripe at its wrap.
    let tangent=normalize(vec2f(-p.z,p.y)+vec2f(0.,0.00001));
    let coord=vec2f(atan2(p.z,p.y+0.000001)*0.15915494,p.x*0.5)+vec2f(seed,seed*0.806);
    let angular=tangent*(0.15915494/max(0.015,length(p.yz)));
    let dx=vec2f(dot(angular,pixel.x.yz),pixel.x.x*0.5);
    let dy=vec2f(dot(angular,pixel.y.yz),pixel.y.x*0.5);
    let sample=project_scan(1,coord,dx,dy);
    let slope=vec3f(sample.gradient.y,tangent*sample.gradient.x);
    return Scan(sample.diffuse,sample.height,slope,sample.ao,sample.rough);
}

// Rebuild the cloth basis from its deformed surface and material derivatives.
// The handedness can change on folds seen from the reverse side.
fn jersey_scan(uv:vec2f,pixel:Span,d:mat2x2f,normal:vec3f)->Scan {
    let tiles=vec2f(3.627,-3.867);
    let m=project_scan(2,uv*tiles,d[0]*tiles,d[1]*tiles);
    let t=d[0].x*d[1].y-d[0].y*d[1].x;
    let u=(d[1].y*pixel.x-d[0].y*pixel.y)*sign(t);
    let v=(d[1].x*pixel.x-d[0].x*pixel.y)*sign(t);
    let tangent=u*inverseSqrt(max(1.e-23,dot(u,u)));
    let bitangent=v*inverseSqrt(max(1.e-23,dot(v,v)));
    let slope=m.gradient.x*tangent+m.gradient.y*bitangent;
    return Scan(m.diffuse,m.height,slope-normal*dot(slope,normal),m.ao,m.rough);
}
