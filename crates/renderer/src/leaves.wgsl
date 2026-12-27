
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

@group(0) @binding(26) var sprigs:texture_2d_array<f32>;
@group(0) @binding(28) var flora_color:texture_2d_array<f32>;
@group(0) @binding(29) var flora_normal:texture_2d_array<f32>;
@group(0) @binding(30) var flora_ao:texture_2d_array<f32>;
// Two sets each of oak/birch shoots. Needles use the procedural bank.
// Keep the mapping shared between the colour and cascaded shadow passes.
fn leaf_photo(id:i32)->i32{
    if textureDimensions(flora_color).x<2u {return -1;}
    if id>=2048 {return id-2048;}
    let shoot=id-1024;
    if shoot<0 || shoot%12>=8 {return -1;}
    return shoot%12+(shoot/12)*8;
}
fn spin_axis(q:vec4f,v:vec3f)->vec3f{return v+2.*cross(q.xyz,cross(q.xyz,v)+v*q.w);}
struct ScanView{
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) tint:vec4f,
    @location(4) @interpolate(flat) pose_id:u32,
}
fn vegetation_vertex(i:u32,j:u32)->ScanView{
    let t=placement[j];let v=vertices[i];
    let rel=v.point.xyz;
    let kind=t.origin.w;
    let foliage=(u32(v.point.w)&4096u)!=0u;
    let h=clamp(rel.z,0.,1.);
    let trunk=kind>0.5&&kind<3.5;
    var scaled=rel*t.size.xyz;
    if trunk{
        let nominal=select(select(0.249/4.75,0.162/2.86,kind==2.),0.069,kind==3.);
        let delta=t.state.x-nominal*t.size.x;
        scaled+=unpack4x8snorm(v.pad).xyz*(delta*2.5);
        let notch=max(0.,1.-abs(scaled.z-0.39)/0.31);
        let shrink=select(1.-0.67*notch*t.state.z,1.,t.state.w>0.5);
        scaled=vec3f(scaled.xy*shrink,scaled.z);
        if t.state.w>0.5&&scaled.z<0.39{
            scaled=vec3f(scaled.xy*max(0.,scaled.z/0.39),0.39);
        }
    }
    let world=spin_axis(t.rotation,scaled);
    var p=world+t.origin.xyz;
    let root=t.origin.xy;
    // Fit buttress roots to the same bilinear ground as the physics body.
    // The felled trunk is transformed rigidly, with no remaining anchors.
    if trunk && !foliage && t.state.w<0.5 && rel.z<0.052 {
        let fit=1.-smoothstep(0.002,0.038,rel.z);
        p.z+=fit*(heights(p.xy).x-t.origin.z);
    }
    let breeze=region.weather.xy;
    let wave=region.size.w;
    let pulse=sin(dot(root,vec2f(0.35,0.17))-wave*2.013);
    let wiggle=sin(p.x*3.79+p.y*2.8+wave*4.2+p.z*1.6);
    let air_dir=normalize(breeze+vec2f(0.001));
    let stiffness=select(select(0.,t.state.x,kind==4.||kind==5.),0.42*(1.-t.state.w),trunk);
    let sway=h*h*stiffness;
    if kind==4.||kind==5.{
        let tilt=t.state.zw;
        p+=vec3f(tilt,-0.5*dot(tilt,tilt))*h*h*t.size.z;
    }
    let tip=select(0.,wiggle*0.008*sqrt(max(0.,length(breeze))),foliage);
    let offset=(breeze*(0.6+pulse*0.36)*min(t.size.z*0.023,0.078)+air_dir*tip)*sway;
    p+=vec3f(offset,-dot(offset,offset)/max(0.015,t.size.z));
    let pos=frame.vp*vec4f(p/metre,1.);
    let n=normalize(spin_axis(t.rotation,unpack4x8snorm(v.normal).xyz/t.size.xyz));
    return ScanView(pos,p,n,v.uv,vec4f(v.point.w,kind+t.size.w*0.48,h,t.state.y),j);
}
@vertex fn wild_scan(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->ScanView{
    return vegetation_vertex(i,j);
}
fn scan_maps(id:i32,uv:vec2f,dx:vec2f,dy:vec2f)->Surface{
    let leaf=leaf_photo(id);
    if leaf>=0 {
        let c=textureSampleGrad(flora_color,aniso,uv,leaf,dx*0.747,dy*0.747);
        let b=textureSampleGrad(flora_normal,aniso,uv,leaf,dx,dy);
        let a=textureSampleGrad(flora_ao,aniso,uv,leaf,dx,dy);
        return Surface(c.rgb,b.xy*2.-1.,a.r,a.g,c.a);
    }
    if id>=1024{
        let twig=select(id-1024,id%4,id>=2048);
        let shoot=textureSampleGrad(sprigs,aniso,uv,twig,dx*0.687,dy*0.687);
        let family=twig%12/4;
        let base=array<vec3f,3>(vec3f(0.059,0.125,0.027),vec3f(0.092,0.168,0.035),vec3f(0.046,0.091,0.042))[family];
        let col=select(vec3f(0.097,0.064,0.033),base*(0.24+1.39*shoot.x),shoot.x>0.09);
        return Surface(col,(shoot.yz-0.5)*1.77,0.89,0.563,shoot.a);
    }
    if id<19 || id>=512{
        let layer=select(id,select(6,id-512,textureNumLayers(paint)>19u),id>=512);
        let col=textureSampleGrad(paint,aniso,uv,layer,dx,dy);
        let norm=textureSampleGrad(bumps,aniso,uv,layer,dx,dy);
        let a=textureSampleGrad(rough,aniso,uv,layer,dx,dy);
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
@fragment fn scan_color(i:ScanView)->Lit{
    if i.tint.y>=7.{return boulder(i,placement[i.pose_id]);}
    let p=i.pos;
    let uv=i.uv;
    let material=i32(round(i.tint.x));
    let index=material&4095;
    let alpha=(material&4096)!=0;
    let kind=i32(floor(i.tint.y+0.001));
    let rnd=fract(i.tint.y)*2.08;
    // Coppice shoots use the same opaque bark layers as the trees.
    let leafy=alpha||(kind==4&&index<512)||kind==5;
    let tree=kind>=1&&kind<=3;
    let eye=frame.eye.xyz*metre;
    let to_eye=eye-p;
    let v=normalize(to_eye);
    let l=frame.sun.xyz;
    let dx=dpdx(uv);let dy=dpdy(uv);
    let available=index>=1024||select(textureDimensions(large_color).x,textureDimensions(paint).x,index<19||index>=512)>1u;
    var m=scan_maps(index,uv,dx,dy);
    if !available {
        m=Surface(select(select(vec3f(0.223,0.196,0.162),vec3f(0.135,0.077,0.046),kind!=0),vec3f(0.114,0.226,0.034),leafy),
            vec2f(0.),0.86,0.84,1.);
    }
    let unlit=i.n*select(1.,-1.,index<1024&&dot(i.n,v)<0.);
    let bump=tangent_normal(normalize(unlit),p,dx,dy,m.normal*0.71);
    let leaf_lod=smoothstep(7.,102.,length(to_eye));
    let photo=leaf_photo(index)>=0;
    let edge_cut=select(select(mix(0.41,0.284,leaf_lod),0.49+0.163*leaf_lod,index>=1024),mix(0.465,0.348,leaf_lod),photo);
    if alpha&&m.h<edge_cut{discard;}
    let cover_here=textureSampleLevel(cover,lin,map_uv(p.xy),0.).r;
    let shadow=textureSampleLevel(cover,lin,map_uv(p.xy+l.xy*max(0.,11.-select(0.,i.tint.z*14.,tree))/max(l.z,0.19)),0.).r;
    let z=i.tint.z;
    let wet=max(i.tint.w,region.weather.z);
    let exposed=select(0.,smoothstep(0.18,1.08,z),tree);
    let occlusion=1.-0.284*cover_here*(1.-exposed);
    let shade=forest_light(p,normalize(i.n),1.-smoothstep(0.04,0.96,shadow)*0.92*(1.-exposed));
    let contact=smoothstep(-0.02,0.27,z);
    var n=select(normalize(unlit),bump,frame.shading.x!=0u);
    var pigment=m.albedo*mix(0.83,1.15,rnd)*(1.-wet*0.31);
    if index>=1024 && !photo {
        let flecks=noise(p.xy*37.+p.z*17.);
        let shoot=noise(p.yz*3.4+p.x*0.942);
        pigment*=(0.235+0.833*flecks+0.515*shoot)*vec3f(0.994,0.884,1.073);
        let glint=hash(floor(uv*637.)+rnd*68.);
        n=normalize(n+vec3f(glint-0.5,flecks-0.5,shoot-0.5)*0.67);
    }
    if kind==1&&!leafy { pigment*=vec3f(1.21,1.168,1.016); }
    if kind==2&&!leafy {
        let a=vec2f(uv.x*2.23,p.z);
        let micro=noise(a*vec2f(126.,171.));
        let grain=noise(a*vec2f(9.3,36.)+micro*0.32+noise(p.xy*31.));
        let splinter=noise(a*vec2f(17.,3.8))+noise(a*39.4)*0.57;
        let flake=smoothstep(0.72,0.93,grain+0.23*micro+0.097*splinter);
        let white=smoothstep(0.022,0.218,z+0.082*splinter+0.055*grain-0.123);
        let moss=vec3f(0.163,0.193,0.112)*(0.5+micro);
        let ivory=vec3f(0.397,0.394,0.368)*(0.54+min(0.27,m.albedo.r)*1.9+0.24*micro);
        let lichen=smoothstep(0.87,1.35,splinter)*(0.61+0.14*grain);
        let film=mix(mix(ivory,pigment*0.43,flake*0.84),moss,lichen);
        pigment=mix(pigment,film,white*(0.66+0.291*rnd)*(1.-wet*0.32));
    }
    if leafy {
        let warm=mix(vec3f(0.83,0.937,0.93),vec3f(1.16,1.04,0.92),rnd);
        pigment*=warm*select(0.85,0.84,tree)*select(vec3f(0.95,0.92,1.02),vec3f(0.879,0.94,1.16),tree);
        if photo&&tree {
            n=normalize(n*0.82+normalize(i.n)*0.18);
        }
        n=normalize(n+vec3f(0.,0.,select(0.31,0.67,kind==5)));
    }
    let local=mix(select(0.34,0.68,tree),1.,contact);
    let ao=clamp(m.ao,0.17,1.)*local;
    var col=shade_floor(p,n,pigment,ao,mix(m.r,0.21,wet),shade,occlusion);
    if leafy {
        let through=pow(max(0.,dot(-v,l)),4.);
        let scatter=0.053+0.16*max(0.,dot(-n,l))+through*0.273;
        col+=pigment*direct_sun(p)*scatter*shade*vec3f(1.02,1.07,0.68)*ao;
        let gloss=pow(max(0.,dot(n,normalize(l+v))),23.);
        col+=direct_sun(p)*shade*gloss*(0.023+0.093*through)*ao;
    }
    return finish(p,select(col,0.5+0.5*n,frame.flags.x==2u));
}
