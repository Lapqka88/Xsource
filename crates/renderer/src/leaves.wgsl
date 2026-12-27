
// Physical instances. Geometry is stored once in object space for every LOD.
struct ScanVertex { point:vec4f, uv:vec2f, normal:u32, pad:u32 }
struct Placement { origin:vec4f, rotation:vec4f, size:vec4f, state:vec4f }
@group(0) @binding(12) var<storage,read> vertices:array<ScanVertex>;
@group(0) @binding(13) var<storage,read> placement:array<Placement>;
@group(0) @binding(14) var large_color:texture_2d_array<f32>;
@group(0) @binding(15) var large_normal:texture_2d_array<f32>;
@group(0) @binding(16) var large_ao:texture_2d_array<f32>;
@group(0) @binding(17) var small_color:texture_2d_array<f32>;
@group(0) @binding(18) var small_normal:texture_2d_array<f32>;
@group(0) @binding(19) var small_ao:texture_2d_array<f32>;

fn spin_axis(q:vec4f,v:vec3f)->vec3f{return v+2.*cross(q.xyz,cross(q.xyz,v)+v*q.w);}
fn vegetation_vertex(i:u32,j:u32)->View{
    let t=placement[j];let v=vertices[i];
    let rel=v.point.xyz;
    let kind=t.origin.w;
    let foliage=(u32(v.point.w)&4096u)!=0u;
    let h=clamp(rel.z,0.,1.);
    let world=spin_axis(t.rotation,rel*t.size.xyz);
    var p=world+t.origin.xyz;
    let root=t.origin.xy;
    let breeze=region.weather.xy;
    let wave=region.size.w;
    let pulse=sin(dot(root,vec2f(0.35,0.17))-wave*2.013);
    let wiggle=sin(p.x*3.79+p.y*2.8+wave*4.2+p.z*1.6);
    let air_dir=normalize(breeze+vec2f(0.001));
    let sway=h*h*t.state.x;
    let tip=select(0.,wiggle*0.008*sqrt(max(0.,length(breeze))),foliage);
    let offset=(breeze*(0.6+pulse*0.36)*min(t.size.z*0.023,0.078)+air_dir*tip)*sway;
    p+=vec3f(offset,-dot(offset,offset)/max(0.015,t.size.z));
    let pos=frame.vp*vec4f(p/metre,1.);
    let n=normalize(spin_axis(t.rotation,unpack4x8snorm(v.normal).xyz/t.size.xyz));
    return View(pos,p,n,v.uv,vec4f(v.point.w,kind+t.size.w*0.48,h,t.state.y));
}
@vertex fn wild_scan(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{
    return vegetation_vertex(i,j);
}
fn scan_maps(id:i32,uv:vec2f,dx:vec2f,dy:vec2f)->Surface{
    if id<19{
        let col=textureSampleGrad(paint,aniso,uv,id,dx,dy);
        let norm=textureSampleGrad(bumps,aniso,uv,id,dx,dy);
        let a=textureSampleGrad(rough,aniso,uv,id,dx,dy);
        return Surface(col.rgb,norm.rg*2.-1.,a.r,a.g,col.a);
    }
    if id<43{
        let col=textureSampleGrad(large_color,aniso,uv,id-19,dx,dy);
        let norm=textureSampleGrad(large_normal,aniso,uv,id-19,dx,dy);
        let a=textureSampleGrad(large_ao,aniso,uv,id-19,dx,dy);
        return Surface(col.rgb,norm.rg*2.-1.,a.r,a.g,col.a);
    }
    let col=textureSampleGrad(small_color,aniso,uv,id-43,dx,dy);
    let norm=textureSampleGrad(small_normal,aniso,uv,id-43,dx,dy);
    let a=textureSampleGrad(small_ao,aniso,uv,id-43,dx,dy);
    return Surface(col.rgb,norm.rg*2.-1.,a.r,a.g,col.a);
}
fn tangent_normal(n:vec3f,p:vec3f,dx:vec2f,dy:vec2f,xy:vec2f)->vec3f{
    let t=cross(dpdy(p),n);let b=cross(n,dpdx(p));
    let u=t*dx.x+b*dy.x;let v=t*dx.y+b*dy.y;
    let m=inverseSqrt(max(1.e-16,max(dot(u,u),dot(v,v))));
    return normalize(n*sqrt(max(0.11,1.-dot(xy,xy)))+(u*xy.x-v*xy.y)*m);
}
@fragment fn scan_color(i:View)->Lit{
    let p=i.pos;
    let uv=i.uv;
    let material=i32(round(i.tint.x));
    let index=material&4095;
    let alpha=(material&4096)!=0;
    let kind=i32(floor(i.tint.y+0.001));
    let rnd=fract(i.tint.y)*2.08;
    let leafy=alpha||kind==4||kind==5;
    let tree=kind>=1&&kind<=3;
    let eye=frame.eye.xyz*metre;
    let to_eye=eye-p;
    let v=normalize(to_eye);
    let l=frame.sun.xyz;
    let dx=dpdx(uv);let dy=dpdy(uv);
    let available=select(textureDimensions(large_color).x,textureDimensions(paint).x,index<19)>1u;
    var m=scan_maps(index,uv,dx,dy);
    if !available {
        m=Surface(select(select(vec3f(0.223,0.196,0.162),vec3f(0.135,0.077,0.046),kind!=0),vec3f(0.114,0.226,0.034),leafy),
            vec2f(0.),0.86,0.84,1.);
    }
    let unlit=i.n*select(1.,-1.,dot(i.n,v)<0.);
    let bump=tangent_normal(normalize(unlit),p,dx,dy,m.normal*0.71);
    if alpha&&m.h<mix(0.39,0.18,smoothstep(7.,46.,length(to_eye))){discard;}
    let cover_here=textureSampleLevel(cover,lin,map_uv(p.xy),0.).r;
    let shadow=textureSampleLevel(cover,lin,map_uv(p.xy+l.xy*max(0.,11.-select(0.,i.tint.z*14.,tree))/max(l.z,0.19)),0.).r;
    let z=i.tint.z;
    let wet=max(i.tint.w,region.weather.z);
    let exposed=select(0.,smoothstep(0.18,1.08,z),tree);
    let occlusion=1.-0.45*cover_here*(1.-exposed);
    let shade=forest_light(p,normalize(i.n),1.-smoothstep(0.04,0.96,shadow)*0.92*(1.-exposed));
    let contact=smoothstep(-0.02,0.27,z);
    var n=select(normalize(unlit),bump,frame.shading.x!=0u);
    var pigment=m.albedo*mix(0.86,1.16,rnd)*(1.-wet*0.31);
    if kind==2&&!leafy {
        let a=vec2f(p.x*0.72+p.y*0.84,p.z);
        let flake=noise(a*vec2f(32.,83.));
        let grain=noise(a*vec2f(5.3,36.)+flake*0.22+noise(p.xy*21.));
        let vein=noise(a*vec2f(3.2,0.53));
        let stripe=smoothstep(0.71,0.89,grain*0.82+flake*0.17+vein*0.12);
        let bark=vec3f(0.55,0.515,0.466)*(0.56+min(0.33,m.albedo.r)*1.3+0.18*flake+vein*0.15);
        pigment=mix(mix(pigment*1.52,bark,smoothstep(0.015,0.153,z+0.085*vein+0.043*grain)),pigment*0.55,stripe);
    }
    if leafy {
        let warm=mix(vec3f(0.81,0.95,0.78),vec3f(1.19,1.04,0.76),rnd);
        pigment*=warm*select(0.91,0.71,kind==3)*select(vec3f(1.),vec3f(0.68,0.86,1.14),tree);
        n=normalize(n+vec3f(0.,0.,select(0.31,0.67,kind==5)));
    }
    let local=mix(select(0.24,0.46,tree),1.,contact);
    let ao=clamp(m.ao,0.17,1.)*local;
    var col=shade_floor(p,n,pigment,ao,mix(m.r,0.21,wet),shade,occlusion);
    if leafy {
        let through=pow(max(0.,dot(-v,l)),4.);
        let scatter=0.11+0.25*max(0.,dot(-n,l))+through*0.36;
        col+=pigment*sunlight()*scatter*shade*vec3f(0.98,1.19,0.54)*ao;
    }
    return finish(p,select(col,0.5+0.5*n,frame.flags.x==2u));
}
