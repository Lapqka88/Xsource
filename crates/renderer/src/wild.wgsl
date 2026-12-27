struct Region {
    size:vec4f, right:vec4f, forward:vec4f, weather:vec4f,
    sky:vec4f,cascade:array<mat4x4f,2>,
}
struct Inst { pos:vec4f, shape:vec4f }
@group(0) @binding(1) var<uniform> region:Region;
@group(0) @binding(2) var<storage,read> instances:array<Inst>;
@group(0) @binding(3) var topography:texture_2d<u32>;
@group(0) @binding(4) var biome:texture_2d<f32>;
@group(0) @binding(5) var cover:texture_2d<f32>;
@group(0) @binding(6) var paint:texture_2d_array<f32>;
@group(0) @binding(7) var bumps:texture_2d_array<f32>;
@group(0) @binding(8) var rough:texture_2d_array<f32>;
@group(0) @binding(9) var aniso:sampler;
@group(0) @binding(10) var lin:sampler;
@group(0) @binding(11) var woods:texture_2d_array<f32>;
const metre=0.0254;

fn sunlight()->vec3f{
    return mix(vec3f(1.,0.39,0.12),vec3f(1.,0.942,0.844),smoothstep(0.01,0.59,frame.sun.z))*frame.sun.w*smoothstep(-0.032,0.12,frame.sun.z);
}
fn day()->f32{return 0.045+smoothstep(-0.12,0.21,frame.sun.z)*0.955;}
fn air(v:vec3f)->vec3f{
    let l=max(0.,dot(v,frame.sun.xyz));
    let horizon=mix(vec3f(1.3,0.52,0.19),vec3f(0.625,0.821,1.08),smoothstep(-0.08,0.44,frame.sun.z));
    return mix(horizon,vec3f(0.092,0.245,0.531),pow(clamp(v.z,0.,1.),0.5))*day()+sunlight()*(0.127*pow(l,6.)+0.46*pow(l,152.));
}
fn atmosphere_at(p:vec3f,col:vec3f)->vec3f{
    let dir=p-frame.eye.xyz*metre;
    let dist=length(dir);
    let mist=vec3f(0.00042,0.00057,0.00071)*(0.71+0.42*exp(-max(0.,p.z)*0.009));
    let f=1.-exp(-dist*mist);
    return mix(col,air(normalize(dir))*0.692,f);
}
struct View{
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) tint:vec4f,
}
struct Lit{
    @location(0) color:vec4f,
    @location(1) motion:vec2f,
}
fn projected(clip:vec4f)->vec2f{return clip.xy/max(clip.w,0.0001)*vec2f(0.5,-0.5)+0.5;}
fn finish(p:vec3f,col:vec3f)->Lit{
    let world=vec4f(p/metre,1.);
    return Lit(vec4f(atmosphere_at(p,max(vec3f(0.),col)),1.),projected(frame.prev_vp*world)-projected(frame.vp_unjittered*world));
}
fn map_uv(p:vec2f)->vec2f{return ((p+region.size.x)/region.size.y+0.5)/region.size.z;}
fn heights(p:vec2f)->vec2f{
    let g=clamp((p+region.size.x)/region.size.y,vec2f(0.),vec2f(region.size.z-1.0002));
    let a=vec2i(g);let b=fract(g);
    let x=bitcast<vec2f>(textureLoad(topography,a,0).xy);
    let y=bitcast<vec2f>(textureLoad(topography,a+vec2i(1,0),0).xy);
    let z=bitcast<vec2f>(textureLoad(topography,a+vec2i(0,1),0).xy);
    let w=bitcast<vec2f>(textureLoad(topography,a+vec2i(1,1),0).xy);
    return mix(mix(x,y,b.x),mix(z,w,b.x),b.y);
}
fn ground_vertex(index:u32,id:u32,water:bool)->View{
    let t=instances[id].pos;
    let side=u32(t.z)+3u;
    let st=vec2f(f32(index%side),f32(index/side))-1.;
    let local=clamp(st,vec2f(0.),vec2f(t.z));
    let d=t.w/t.z;
    let xy=t.xy+d*local;
    let down=select(0.,d*2.7+0.4,any(st!=local));
    let levels=heights(xy);
    let step=vec2f(max(0.84,0.58*d),0.);
    let n=normalize(vec3f(heights(xy-step).x-heights(xy+step).x,heights(xy-step.yx).x-heights(xy+step.yx).x,step.x*2.));
    let pos=vec3f(xy,select(levels.x-down,levels.y,water));
    return View(frame.vp*vec4f(pos/metre,1.),pos,n,map_uv(xy),vec4f(levels,0.,1.));
}
@vertex fn wild_land(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return ground_vertex(i,j,false);}
@vertex fn wild_water(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return ground_vertex(i,j,true);}

fn fallback(m:i32)->vec3f{
    let cols=array<vec3f,19>(vec3f(0.144,0.095,0.061),vec3f(0.199,0.117,0.043),vec3f(0.052,0.028,0.017),vec3f(0.23,0.29,0.07),vec3f(0.166,0.162,0.112),vec3f(0.26,0.21,0.19),vec3f(0.17,0.119,0.084),vec3f(0.78,0.81,0.83),vec3f(0.041,0.091,0.026),vec3f(0.038,0.082,0.022),vec3f(0.117,0.228,0.042),vec3f(0.063,0.13,0.024),vec3f(0.159,0.227,0.047),vec3f(0.19,0.25,0.053),vec3f(0.102,0.18,0.04),vec3f(0.13,0.086,0.043),vec3f(0.606,0.465,0.283),vec3f(0.212,0.198,0.174),vec3f(0.107,0.065,0.034));
    return cols[m];
}
struct Surface {albedo:vec3f,normal:vec2f,ao:f32,r:f32,h:f32}
fn sample_ground(id:i32,uv:vec2f)->Surface{
    if textureDimensions(paint).x<2u{
        return Surface(fallback(id)*(0.82+0.36*noise(uv*16.)),vec2f(0.),1.,0.77,0.5);
    }
    let a=textureSample(paint,aniso,uv,id);
    let b=textureSample(bumps,aniso,uv,id).xy*2.-1.;
    let c=textureSample(rough,aniso,uv,id).xy;
    return Surface(a.rgb,b,c.x,c.y,a.a);
}
fn shade_floor(p:vec3f,n:vec3f,albedo:vec3f,ao:f32,roughness:f32,shade:f32,occl:f32)->vec3f{
    let l=frame.sun.xyz;
    let v=normalize(frame.eye.xyz*metre-p);
    let nl=max(0.,dot(n,l));let h=normalize(l+v);
    let nh=clamp(dot(n,h),0.,1.);let nv=max(0.09,dot(n,v));
    let a2=pow(max(roughness,0.11),4.);
    let den=nh*nh*(a2-1.)+1.;
    let spec=0.035*a2/max(0.0001,12.566*den*den*max(nl,0.097)*nv);
    let ambient=mix(vec3f(0.132,0.125,0.098),vec3f(0.44,0.53,0.68),n.z*0.5+0.5)*occl*ao*day();
    return albedo*ambient+(albedo*0.627+min(spec,1.43))*nl*sunlight()*shade*mix(0.63,1.,ao);
}
@fragment fn ground_color(i:View)->Lit{
    let p=i.pos;
    let n=normalize(i.n);
    let b=textureSampleLevel(biome,lin,i.uv,0.);
    let canopy=textureSampleLevel(cover,lin,i.uv,0.).x;
    let tree_sh=textureSampleLevel(cover,lin,map_uv(p.xy+frame.sun.xy*11.6/max(0.22,frame.sun.z)),0.).x;
    let fleck=noise(p.xy*0.056)*0.55+noise(p.xy*0.197)*0.3+noise(p.xy*0.72)*0.15;
    let sand=1.-smoothstep(1.58,2.52,p.z+fleck*0.47);
    let wet=1.-smoothstep(-0.023,0.39,p.z-i.tint.y+0.085*(fleck-0.42));
    let rock=max(smoothstep(0.42,0.77,b.b+0.26*(fleck-0.5)),1.-smoothstep(0.68,0.88,n.z));
    let shade=smoothstep(0.3,0.82,canopy+b.x*0.44);
    let frost=smoothstep(0.29,0.75,b.a+fleck*0.48-0.24-(1.-n.z)*1.5);
    let soil=select(select(3,0,shade>0.42),16,sand>0.5);
    let stone=select(select(select(1,2,wet>0.37),5,rock>0.31),7,frost>0.36);
    let uv=p.xy+vec2f(p.z*0.19,p.z*0.07);
    let a=sample_ground(soil,uv*select(0.5,0.317,soil==0));
    let c=sample_ground(stone,vec2f(uv.y,uv.x)*0.558);
    let mixval=mix(0.074,0.67,shade)*(1.-sand);
    let m=smoothstep(0.08,0.86,max(max(rock,frost),max(mixval,wet*(1.-sand)*0.86))+(c.h-a.h)*0.37);
    let dirt=mix(a.albedo,c.albedo,m);
    let grass=vec3f(0.305,0.538,0.084)*mix(vec3f(0.66,0.71,0.56),vec3f(1.06,0.97,0.71),fleck);
    let meadow=(1.-sand)*(1.-shade)*(1.-rock)*(1.-wet)*(1.-frost);
    let col=mix(dirt,grass*(0.41+0.68*a.albedo.g),meadow*0.91)*(0.81+0.33*fleck)*(1.-wet*0.47);
    let xy=mix(a.normal,c.normal.yx,m);
    let detail=normalize(n+vec3f(xy,0.)*select(0.,0.72,frame.shading.x!=0u));
    let light=forest_light(p,n,1.-smoothstep(0.03,0.98,tree_sh)*0.92);
    let occl=1.-0.49*canopy*f32(frame.flags.z);
    let rad=shade_floor(p,detail,col,mix(a.ao,c.ao,m),mix(mix(a.r,c.r,m),0.21,wet),light,occl);
    return finish(p,select(rad,0.5+0.5*detail,frame.flags.x==2u));
}
@vertex fn wild_crown(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{
    let t=instances[j];
    let uv=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.))[i];
    let z=1.-uv.y;
    let eye=frame.eye.xyz*metre;
    let look=normalize(eye-t.pos.xyz-vec3f(0.,0.,t.shape.y*0.52));
    let right=normalize(cross(-look,vec3f(0.,0.,1.))+vec3f(0.00001,0.,0.));
    let y=normalize(mix(vec3f(0.,0.,1.),cross(look,right),smoothstep(0.28,0.94,abs(look.z))));
    let p=t.pos.xyz+vec3f(0.,0.,t.shape.y*0.5)+right*(uv.x-0.5)*t.shape.x*2.52+
        y*(z-0.5)*(t.shape.y+0.35);
    return View(frame.vp*vec4f(p/metre,1.),p,look,uv,vec4f(t.pos.w,t.shape.zw,0.));
}
@fragment fn crown_color(i:View)->Lit{
    let c=textureSample(woods,lin,i.uv,i32(i.tint.x));
    if c.a<0.44{discard;}
    let leaf=array<vec3f,4>(vec3f(0.074,0.156,0.034),vec3f(0.121,0.211,0.055),vec3f(0.039,0.091,0.052),vec3f(0.051,0.118,0.066))[i32(i.tint.x)/4];
    let col=mix(vec3f(0.103,0.071,0.038),leaf*(0.68+0.59*i.tint.y)*vec3f(0.87+c.g*0.29,1.,1.+i.tint.z*0.13),c.b);
    let st=(i.uv-vec2f(0.5,0.39))*vec2f(2.15,-2.37);
    let n=normalize(i.n*sqrt(max(0.019,1.-dot(st,st)))+region.right.xyz*st.x+vec3f(0.,0.,st.y+0.22));
    let s=0.16+0.84*max(0.,dot(n,frame.sun.xyz));
    let diffuse=(vec3f(0.33,0.414,0.46)*day()+sunlight()*s*0.52)*col*(0.18+1.12*c.r);
    return finish(i.pos,diffuse);
}
@fragment fn river_color(i:View)->Lit{
    let xy=i.pos.xy;
    let l=heights(xy);
    if l.x>=l.y{discard;}
    let t=region.size.w;
    let h=noise(xy*1.6+t*0.29)+noise(xy*4.12-t*0.53)*0.46;
    let n=normalize(vec3f((h-0.71)*0.24,noise(xy*2.3+t*0.6)*0.16-0.08,1.));
    let v=normalize(frame.eye.xyz*metre-i.pos);
    let r=reflect(-v,n);
    let k=1.-exp(-(l.y-l.x)*0.6);
    let base=mix(vec3f(0.239,0.452,0.342),vec3f(0.014,0.161,0.176),k)*day();
    let f=0.037+0.89*pow(1.-clamp(dot(n,v),0.,1.),5.);
    return finish(i.pos,mix(base,air(r),f)+sunlight()*pow(max(0.,dot(r,frame.sun.xyz)),397.)*0.64);
}
@vertex fn wild_sky(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{
    return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],1.,1.);
}
@fragment fn atmosphere(@builtin(position)clip:vec4f)->Lit{
    let ndc=(clip.xy/frame.screen.xy-0.5)*vec2f(2.,-2.);
    let rd=normalize(region.forward.xyz+region.right.xyz*(ndc.x*region.right.w)+cross(region.right.xyz,region.forward.xyz)*(ndc.y*region.forward.w));
    let p=rd.xy*2.4/max(0.034,rd.z+0.094)+region.size.w*0.0031;
    let cloud=noise(p)+0.51*noise(p*2.29)+0.27*noise(p*4.53)+0.11*noise(p*9.7)+0.06*noise(p*21.51);
    let mask=smoothstep(0.99,1.26,cloud)*smoothstep(0.022,0.26,rd.z);
    let sunlight_disc=2.7*smoothstep(0.99992,0.99998,dot(rd,frame.sun.xyz))*sunlight();
    let rgb=mix(air(rd)+sunlight_disc,(vec3f(0.37,0.45,0.58)*day()+sunlight()*max(0.04,1.67-cloud)*0.51),mask);
    return Lit(vec4f(rgb,1.),projected(frame.prev_vp*vec4f(rd,0.))-clip.xy/frame.screen.xy);
}
