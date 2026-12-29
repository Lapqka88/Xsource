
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
// Bank 3072..3103 packs four single blades per layer. The next eight
// layers are open side shoots. Older libraries can still render the meshes.
fn leaf_photo(id:i32)->i32{
    if textureDimensions(flora_color).x<2u {return -1;}
    if id>=3104 {return select(id-3104,72+id-3104,textureNumLayers(flora_color)>=80u);}
    if id>=3072 {return select(52+(id-3072)%4,64+(id-3072)/4,textureNumLayers(flora_color)>=80u);}
    if id>=2048 {return id-2048;}
    let shoot=id-1024;
    if shoot<0 || shoot%12>=8 {return -1;}
    return shoot%12+(shoot/12)*8;
}
fn leaf_coords(id:i32,uv:vec2f)->vec3f{
    if id>=3072 && id<3104 && textureNumLayers(flora_color)>=80u{
        let spot=vec2f(f32(id&1),f32((id>>1u)&1));
        return vec3f(spot*0.5+0.006+uv*0.488,0.488);
    }
    return vec3f(uv,1.);
}
fn blade_mask(uv:vec2f)->f32{
    let t=clamp(uv.y,0.,1.);
    return 1.-smoothstep(-0.02,0.02,abs(uv.x-0.5)-0.398*pow(max(0.,sin(t*3.14159)),0.78));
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
    let t=placement[j];
    let corner=i>>24u;
    let v=vertices[i&0x00ffffffu];
    var rel=v.point.xyz;
    let kind=t.origin.w;
    let foliage=(u32(v.point.w)&4096u)!=0u;
    let trunk=kind>0.5&&kind<3.5;
    let fallen=t.state.w==1.;
    var uv=v.uv;
    var sheet_normal=unpack4x8snorm(v.normal).xyz/t.size.xyz;
    var scaled=rel*t.size.xyz;
    if corner!=0u{
        // Five vertex fan. A tilted midrib, asymmetric roll and sag give
        // actual thickness to a silhouette seen parallel to the parent shoot.
        let ref_size=select(vec3f(4.75,4.75,15.),vec3f(2.86,2.86,14.),kind==2.);
        let adjust=t.size.xyz/ref_size;
        let compact=(u32(v.point.w)&4095u)<3104u;
        let scale=select(adjust,clamp(adjust,vec3f(0.82),vec3f(1.19)),compact);
        let direction=unpack4x8snorm(v.normal).xyz;
        let lateral=unpack4x8snorm(v.pad).xyz;
        let face=normalize(cross(lateral,direction));
        let axis=select(face,-face,face.z<0.);
        uv=array<vec2f,5>(vec2f(0.,1.),vec2f(1.,1.),vec2f(1.,0.),vec2f(0.,0.),vec2f(0.5,0.509))[corner-1u];
        let f=1.-uv.y; let u=uv.x*2.-1.;
        let tilt=f*u*select(0.26,0.139,compact);
        let spine=(1.-abs(u))*select(0.201,0.129,compact);
        let bend=(spine+tilt)*v.uv.y;
        scaled+=scale*(direction*f*v.uv.x+lateral*u*v.uv.y*0.5+axis*bend-vec3f(0.,0.,0.116*v.uv.x*f*f));
        sheet_normal=(axis+lateral*(u*0.36-tilt)+direction*(f-0.18)*0.46)/scale;
        rel=scaled/t.size.xyz;
    }
    let h=clamp(rel.z,0.,1.);
    if trunk{
        let nominal=select(select(0.249/4.75,0.162/2.86,kind==2.),0.069,kind==3.);
        let delta=t.state.x-nominal*t.size.x;
        if !foliage{scaled+=unpack4x8snorm(v.pad).xyz*(delta*2.5);}
        let notch=max(0.,1.-abs(scaled.z-0.39)/0.31);
        let shrink=select(1.-0.67*notch*t.state.z,1.,fallen);
        scaled=vec3f(scaled.xy*shrink,scaled.z);
        if fallen&&scaled.z<0.39{
            scaled=vec3f(scaled.xy*max(0.,scaled.z/0.39),0.39);
        }
    }
    let world=spin_axis(t.rotation,scaled);
    var p=world+t.origin.xyz;
    let root=t.origin.xy;
    // Fit buttress roots to the same bilinear ground as the physics body.
    // The felled trunk is transformed rigidly, with no remaining anchors.
    if trunk && !foliage && !fallen && rel.z<0.052 {
        let fit=1.-smoothstep(0.002,0.038,rel.z);
        p.z+=fit*(heights(p.xy).x-t.origin.z);
    }
    let breeze=region.weather.xy;
    let wave=region.size.w;
    let pulse=sin(dot(root,vec2f(0.35,0.17))-wave*2.013);
    let wiggle=sin(p.x*3.79+p.y*2.8+wave*4.2+p.z*1.6);
    let air_dir=normalize(breeze+vec2f(0.001));
    let stiffness=select(select(0.,t.state.x,kind==4.||kind==5.),select(0.42,0.,fallen),trunk);
    let sway=h*h*stiffness;
    if kind==4.||kind==5.{
        let tilt=t.state.zw;
        p+=vec3f(tilt,-0.5*dot(tilt,tilt))*h*h*t.size.z;
    }
    let tip=select(0.,wiggle*0.008*sqrt(max(0.,length(breeze))),foliage);
    let offset=(breeze*(0.6+pulse*0.36)*min(t.size.z*0.023,0.078)+air_dir*tip)*sway;
    p+=vec3f(offset,-dot(offset,offset)/max(0.015,t.size.z));
    let pos=frame.vp*vec4f(p/metre,1.);
    let n=normalize(spin_axis(t.rotation,sheet_normal));
    return ScanView(pos,p,n,uv,vec4f(v.point.w,kind+t.size.w*0.48,h,t.state.y),j);
}
@vertex fn wild_scan(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->ScanView{
    return vegetation_vertex(i,j);
}
fn scan_maps(id:i32,uv:vec2f,dx:vec2f,dy:vec2f)->Surface{
    let leaf=leaf_photo(id);
    if leaf>=0 {
        let st=leaf_coords(id,uv);
        let c=textureSampleGrad(flora_color,aniso,st.xy,leaf,dx*(0.62*st.z),dy*(0.62*st.z));
        let b=textureSampleGrad(flora_normal,aniso,st.xy,leaf,dx*st.z,dy*st.z);
        let a=textureSampleGrad(flora_ao,aniso,st.xy,leaf,dx*st.z,dy*st.z);
        return Surface(c.rgb,b.xy*2.-1.,a.r,a.g,c.a);
    }
    if id>=3072 && id<3104 {
        return Surface(vec3f(0.054,0.108,0.024),vec2f((uv.x-0.5)*0.31,0.),0.86,0.58,blade_mask(uv));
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
    if i.tint.y>=8. {
        let n=normalize(i.n);
        let cap=smoothstep(4.94,5.51,i.uv.y);
        let specks=noise(i.pos.xy*145.+i.pos.z*64.);
        let gills=sin(i.uv.x*201.06)*0.09*smoothstep(2.8,3.9,i.uv.y);
        let skin=mix(vec3f(0.13,0.042,0.013),vec3f(0.406,0.142,0.034),placement[i.pose_id].size.w);
        let pigment=mix(vec3f(0.58,0.448,0.302)*(0.86+gills),skin,cap)*(0.82+specks*0.36);
        let light=forest_light(i.pos,n,1.);
        let ao=0.45+smoothstep(0.,0.72,i.tint.z)*0.54;
        return finish(i.pos,shade_floor(i.pos,n,pigment,ao,0.69-0.26*cap,light,0.81));
    }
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
    if kind==1 && !leafy && index>=512 && textureDimensions(paint).x>1u {
        // Older broadleaves develop longitudinal fissures. Keep the
        // species' original lichens, variegation and large scale normals.
        let grain_uv=vec2f(1.12,0.86);
        let old=scan_maps(6,uv*grain_uv+vec2f(rnd,0.),dx*grain_uv,dy*grain_uv);
        let age=smoothstep(0.088,0.294,placement[i.pose_id].state.x);
        let mix_in=(0.262+0.516*age)*(1.-0.5*smoothstep(0.3,0.68,i.tint.z));
        m=Surface(mix(m.albedo,old.albedo,mix_in),
            mix(m.normal,old.normal,mix_in)*1.13,mix(m.ao,old.ao,mix_in),
            mix(m.r,old.r,mix_in),m.h);
    }
    let unlit=i.n*select(1.,-1.,index<1024&&dot(i.n,v)<0.);
    let bump=tangent_normal(normalize(unlit),p,dx,dy,m.normal*select(0.71,1.04,tree&&!leafy));
    let leaf_lod=smoothstep(7.,102.,length(to_eye));
    let photo=leaf_photo(index)>=0;
    var edge_cut=select(select(mix(0.41,0.284,leaf_lod),0.49+0.163*leaf_lod,index>=1024),mix(0.465,0.348,leaf_lod),photo);
    if tree&&alpha {
        let footprint=max(length(dx),length(dy));
        let leaf_hash=hash(floor(uv*219.)+rnd*33.);
        edge_cut=mix(0.479,0.163+leaf_hash*0.652,smoothstep(0.009,0.147,footprint));
    }
    if alpha&&m.h<edge_cut{discard;}
    if tree&&reject_level(placement[i.pose_id].state.w,i.clip.xy){discard;}
    let cover_here=textureSampleLevel(cover,lin,map_uv(p.xy),0.).r;
    let shadow=textureSampleLevel(cover,lin,map_uv(p.xy+l.xy*max(0.,11.-select(0.,i.tint.z*14.,tree))/max(l.z,0.19)),0.).r;
    let z=i.tint.z;
    let wet=max(i.tint.w,region.weather.z);
    let exposed=select(0.,smoothstep(0.18,1.08,z),tree);
    let occlusion=1.-0.284*cover_here*(1.-exposed);
    let shade=forest_light(p,normalize(i.n),1.-smoothstep(0.04,0.96,shadow)*0.92*(1.-exposed));
    let contact=smoothstep(-0.02,0.27,z);
    var n=select(normalize(unlit),bump,frame.shading.x!=0u);
    if tree&&leafy{
        let pose=placement[i.pose_id];
        let centre=pose.origin.xyz+spin_axis(pose.rotation,vec3f(0.,0.,pose.size.z*0.672));
        let offset=(p-centre)/max(vec3f(0.093),pose.size.xyz*vec3f(1.,1.,0.405));
        let radial=length(offset);
        let macro_n=normalize(0.613*offset+normalize(i.n)*0.43+vec3f(0.,0.,0.12));
        // Keep the continuous colour and veins on a close leaf. A
        // per-texel random multiplier was magnified into visible squares.
        let grain=hash(floor(uv*183.)+rnd*114.);
        let fleck=mix(0.5,grain,smoothstep(0.006,0.044,max(length(dx),length(dy))));
        let chroma=clamp(m.albedo/max(m.albedo.g,0.013),vec3f(0.17),vec3f(1.74));
        let detail=mix(vec3f(1.),chroma*vec3f(1.97,1.,3.12),0.235);
        let family=select(kind-1,3,kind==3&&pose.size.z/pose.size.x>5.87);
        let stem=1.-smoothstep(0.854,1.136,m.albedo.g/max(0.003,m.albedo.r));
        // Preserve veins but anchor mean lightness to the species across
        // photographed leaves, twig cards and relief crowns.
        let cluster=0.65*noise(p.xy*1.84+p.z*0.92)+0.35*noise(p.zy*5.31+p.x*2.7);
        let variation=clamp(0.429+3.46*m.albedo.g,0.354,1.316)*(0.58+0.84*fleck)
            *(0.573+0.822*cluster);
        let under=mix(0.59,1.,smoothstep(0.28,0.93,radial));
        let shelter=under*mix(0.78,1.,m.ao)*(1.-cover_here*(1.-exposed)*0.21);
        let pigment=canopy_base(family,rnd)*detail*variation;
        let leaf=mix(pigment,m.albedo*0.683,stem);
        let face=normalize(n*0.831+macro_n*0.241+vec3f(0.,0.,0.063));
        let lit=canopy_light(p,v,face,macro_n,leaf,z,shelter,shade,wet);
        return finish(p,select(lit,0.5+0.5*face,frame.flags.x==2u));
    }
    var pigment=m.albedo*mix(0.83,1.15,rnd)*(1.-wet*0.31);
    if index>=1024 && !photo {
        let flecks=noise(p.xy*37.+p.z*17.);
        let shoot=noise(p.yz*3.4+p.x*0.942);
        pigment*=(0.235+0.833*flecks+0.515*shoot)*vec3f(0.994,0.884,1.073);
        let glint=hash(floor(uv*637.)+rnd*68.);
        n=normalize(n+vec3f(glint-0.5,flecks-0.5,shoot-0.5)*0.67);
    }
    if kind==1 {
        let ridges=noise(vec2f(uv.x*86.,uv.y*13.)+0.68*noise(uv*16.));
        let furrow=smoothstep(0.08,0.514,ridges);
        pigment*=vec3f(0.755,0.838,0.897)*mix(0.393,1.17,furrow);
    }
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
    if tree{
        let inner=1.-0.42*smoothstep(0.15,0.74,z);
        let h=z*placement[i.pose_id].size.z;
        let favour=clamp(0.52-0.31*dot(n.xy,l.xy)+0.23*wet,0.,1.);
        let spores=noise(p.xy*3.63+p.z*1.15)+0.39*noise(p.zy*19.+p.x*8.);
        let moss=smoothstep(0.742,1.27,spores+favour*0.36)
            *(1.-smoothstep(0.05,0.44+favour*0.88,h));
        pigment=mix(pigment,vec3f(0.051,0.079,0.019)*(0.43+0.51*spores),moss*0.78);
        let bark=vec3f(0.064,0.048,0.035);
        pigment=mix(pigment,bark,select(0.27,0.053,kind==2))*inner;
    }
    if leafy {
        let warm=mix(vec3f(0.83,0.937,0.93),vec3f(1.16,1.04,0.92),rnd);
        if kind==4 && index>=2048 {
            // Keep the relative vein contrast of each photograph, but
            // match the albedo of outer blades to the inner shoots.
            let value=clamp(0.017+pigment.g*0.643,0.023,0.169);
            let hue=pigment/max(0.014,pigment.g);
            let olive=vec3f(0.58+0.12*rnd,1.,0.233+0.157*rnd);
            let bloom=smoothstep(1.09,1.58,hue.x)*smoothstep(0.121,0.326,pigment.r);
            pigment=mix(value*mix(olive,clamp(hue,vec3f(0.068),vec3f(1.31)),0.34),pigment,bloom);
        }
        let woody=select(1.,0.836,kind==4);
        pigment*=warm*0.745*vec3f(0.99,0.873,1.06)*woody;
        pigment=mix(pigment,vec3f(dot(pigment,vec3f(0.27,0.62,0.11))),0.096);
        n=normalize(n+vec3f(0.,0.,select(0.31,0.67,kind==5)));
    }
    let local=mix(select(0.34,0.68,tree),1.,contact);
    let ao=clamp(m.ao,0.17,1.)*local;
    let roughness=select(m.r,max(0.53,m.r),kind==4 && leafy);
    var col=shade_floor(p,n,pigment,ao,mix(roughness,0.21,wet),shade,occlusion);
    if !leafy && tree {
       let bounce=day()*(1.-shade)*mix(0.115,0.762,cover_here)*ao;
       col+=pigment*vec3f(0.927,0.986,0.861)*bounce;
    }
    if leafy {
        let through=pow(max(0.,dot(-v,l)),4.);
        let scatter=0.053+0.16*max(0.,dot(-n,l))+through*0.273;
        col+=pigment*direct_sun(p)*scatter*shade*vec3f(1.02,1.07,0.68)*ao;
        col+=pigment*day()*cover_here*ao*vec3f(0.641,0.662,0.497);
        let gloss=pow(max(0.,dot(n,normalize(l+v))),31.);
        col+=direct_sun(p)*shade*gloss*(0.023+0.093*through)*ao;
    }
    return finish(p,select(col,0.5+0.5*n,frame.flags.x==2u));
}
