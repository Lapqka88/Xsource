@group(0) @binding(1) var<storage, read> field:array<vec4f>;
@group(0) @binding(2) var sun_map:texture_depth_2d;
@group(0) @binding(3) var cmp:sampler_comparison;
@group(0) @binding(4) var backdrop:texture_2d<f32>;
@group(0) @binding(5) var scene_depth:texture_depth_2d;
@group(0) @binding(6) var filtering:sampler;

const meter=0.0254;
const half_size=vec2f(10.24,8.96);
const water_base=230337u;
const flow_base=288162u;
const props=345987u;

fn table(p:vec2f,base:u32,width:u32,height:u32,scale:f32)->vec4f {
    let v=clamp((p+half_size)*scale,vec2f(0.),vec2f(f32(width)-1.001,f32(height)-1.001));
    let g=vec2u(v);
    let i=base+g.x+g.y*width;
    let t=fract(v);
    return mix(mix(field[i],field[i+1u],t.x),mix(field[i+width],field[i+width+1u],t.x),t.y);
}
fn sand(p:vec2f)->vec4f{return table(p,0u,513u,449u,25.);}
fn sea(p:vec2f)->vec4f{return table(p,water_base,257u,225u,12.5);}
fn flow_field(p:vec2f)->vec4f{return table(p,flow_base,257u,225u,12.5);}
fn inland(p:vec2f)->f32{
    let edge=half_size-abs(p);
    return smoothstep(-0.02,0.42,min(edge.x,edge.y));
}
fn coast_uv(c:vec4f)->vec2f{return c.xy/max(1e-5,c.w)*vec2f(0.5,-0.5)+0.5;}
fn noon()->f32{return smoothstep(0.12,0.69,frame.sun.z);}
fn daytime()->f32{return smoothstep(-0.108,0.054,frame.sun.z);}
fn solar()->vec3f {
    let light=mix(vec3f(1.0,0.462,0.168),vec3f(1.0,0.945,0.827),noon());
    return light*(0.003+daytime()*(1.-0.784*noon()))*frame.sun.w*2.88;
}
fn skylight(rd:vec3f)->vec3f {
    let up=max(rd.z,0.);
    let f=noon();
    let t=daytime();
    let look=max(0.,dot(frame.sun.xyz,rd));
    let lobe=pow(look,4.);
    let night=mix(vec3f(0.15,0.079,0.074),vec3f(0.004,0.015,0.044),smoothstep(0.,0.46,up));
    let rim=mix(vec3f(0.536,0.425,0.233),vec3f(1.074,0.564,0.174),lobe);
    let high=mix(vec3f(0.073,0.144,0.178),vec3f(0.025,0.145,0.505),f);
    let horizon=mix(rim,vec3f(0.737,1.027,1.32),f);
    let air=1.-exp(-up*(9.64-6.02*f));
    let sky_color=mix(horizon,high,air);
    let sun=pow(look,13.)*0.014+pow(look,64.)*0.095+pow(look,312.)*0.146+pow(look,1391.)*0.29;
    return mix(night,sky_color,t)+solar()*sun;
}
fn dome(rd:vec3f)->vec3f {
    let a=distance(frame.sun.xyz,rd);
    let disc=1.-smoothstep(0.008,0.0105,a);
    let halo=0.17*exp(-a*27.)+1.29*exp(-a*106.);
    let flare=pow(abs(cos(atan2(rd.z-frame.sun.z+0.00001,dot(rd.xy,vec2f(-frame.sun.y,frame.sun.x)))*5.)),34.);
    return skylight(rd)+solar()*(halo*(0.69+0.24*flare)+disc*6.);
}
fn horizon(p:vec3f,c:vec3f)->vec3f{
    let ray=p-frame.eye.xyz*meter;
    let dist=length(ray);
    let haze=1.-exp(-max(0.,dist-5.)*0.0058);
    return mix(c,min(vec3f(1.64),dome(normalize(ray))),haze);
}
fn sun_shadow(p:vec3f,n:vec3f)->f32 {
    if frame.flags.y==0u {return 1.;}
    let q=frame.sun_vp*vec4f((p+n*0.0039)/meter,1.);
    let edge=max(abs(q.x),abs(q.y));
    if edge>1. || q.z<0. || q.z>1. {return 1.;}
    let uv=coast_uv(q);
    let bias=0.000018+0.000023*(1.-max(0.,dot(n,frame.sun.xyz)));
    var oc=0.;
    for(var j=-1;j<=1;j++){
        for(var i=-1;i<=1;i++) {
            oc+=textureSampleCompareLevel(sun_map,cmp,uv+vec2f(f32(i),f32(j))*0.000435,q.z-bias);
        }
    }
    return mix(oc/9.,1.,smoothstep(0.90,1.,edge));
}
fn sunlight_caustics(p:vec3f)->f32 {
    let t=frame.eye.w;
    let v=p.xy+vec2f(p.z*0.49,p.z*0.28);
    let a=v*16.+vec2f(noise(v*2.7+t*0.41),noise(v.yx*3.4-t*0.32))*5.;
    let ridge=sin(a.x+t*1.9)+cos(a.y-t*2.4)+sin((a.x+a.y)*1.13-t*0.76);
    return 0.79+exp(-abs(ridge)*8.4)*1.63;
}
fn finish(p:vec3f,n:vec3f,diffuse:vec3f,roughness:f32,wet:f32,ao:f32,submerged:f32)->vec3f {
    let v=normalize(frame.eye.xyz*meter-p);
    let l=frame.sun.xyz;
    let h=normalize(v+l);
    let nl=max(0.,dot(n,l));
    let nv=max(0.005,dot(n,v));
    let nh=clamp(dot(n,h),0.,1.);
    let vh=clamp(dot(v,h),0.,1.);
    let a2=max(0.00012,pow(roughness,4.));
    let d=a2/(3.14159265*pow(1.+(a2-1.)*nh*nh,2.));
    let k=0.5*roughness*roughness;
    let vis=0.25/((nl*(1.-k)+k)*(nv*(1.-k)+k));
    let fres=0.027+0.973*pow(1.-vh,5.);
    let shade=sun_shadow(p,n);
    let env=mix(vec3f(0.186,0.133,0.079),vec3f(0.112,0.193,0.325),0.5+0.5*n.z);
    let fill=env*mix(0.09,1.,daytime())*(1.+0.46*noon())*ao;
    let transmission=mix(vec3f(1.),vec3f(0.68,0.97,0.94)*sunlight_caustics(p),submerged);
    let direct=solar()*shade*nl*transmission;
    let bounce=diffuse*fill;
    let spec=direct*min(8.,vis*d*fres);
    let sheen=(0.024+pow(1.-nv,5.)*0.82)*wet;
    let reflection=skylight(reflect(-v,n))*sheen*ao;
    var c=bounce+direct*diffuse*0.31831+spec+reflection+fire_light(p,n,v,diffuse,roughness);
    if frame.lamp.w>0. {
        c+=diffuse*smoothstep(0.83,0.98,dot(-v,frame.lamp.xyz))*nv*4./(0.25+distance(p,frame.eye.xyz*meter));
    }
    if frame.flags.x==1u{return diffuse;}
    if frame.flags.x==2u{return n*0.5+0.5;}
    if frame.flags.x==3u{return fill+direct*0.31831;}
    return horizon(p,c);
}

struct BeachVertex {
    @location(0) pos:vec3f,
    @location(1) normal:vec3f,
    @location(2) uv:vec2f,
    @location(3) lm:vec2f,
    @location(4) mat:u32,
    @location(5) a:vec4f, @location(6) b:vec4f, @location(7) c:vec4f, @location(8) d:vec4f,
    @location(9) tint:vec4f,
    @location(10) ident:vec2u,
    @location(11) pa:vec4f, @location(12) pb:vec4f, @location(13) pc:vec4f, @location(14) pd:vec4f,
}
struct BeachOut {
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) n:vec3f,
    @location(2) local:vec3f,
    @location(3) uv:vec2f,
    @location(4) @interpolate(flat) item:u32,
    @location(5) tint:vec4f,
    @location(6) prev:vec4f,
    @location(7) curr:vec4f,
    @location(8) @interpolate(flat) style:u32,
    @location(9) @interpolate(flat) axis_x:vec3f,
    @location(10) @interpolate(flat) axis_y:vec3f,
    @location(11) @interpolate(flat) axis_z:vec3f,
}
struct Opaque {
    @location(0) color:vec4f,
    @location(1) motion:vec2f,
}
fn deform(i:BeachVertex)->vec3f {
    let world=(mat4x4f(i.a,i.b,i.c,i.d)*vec4f(i.pos,1.)).xyz*meter;
    let style=field[props+min(i.ident.y,8191u)*3u+1u].w;
    var p=world;
    if style==25. && field[props+min(i.ident.y,8191u)*3u].w<0. {return vec3f(0.);}
    if style==20. && all(abs(p.xy)<=half_size+0.001) {
        let v=vec2u(round((p.xy+half_size)*25.));
        p.z=field[v.y*513u+v.x].x;
    }
    if i.lm.x< -7.5 && all(abs(p.xy)<=half_size) {
        p.z+=sand(p.xy).x-i.lm.y;
    }
    return p;
}
@vertex fn vs_shadow(i:BeachVertex)->@builtin(position) vec4f {
    return frame.sun_vp*vec4f(deform(i)/meter,1.);
}
@vertex fn strand_vertex(i:BeachVertex)->BeachOut {
    let model=mat4x4f(i.a,i.b,i.c,i.d);
    let p=deform(i);
    let world=vec4f(p/meter,1.);
    let item=props+min(i.ident.y,8191u)*3u;
    let size=max(vec3f(0.00001),abs(field[item+2u].xyz));
    let n=normalize((model*vec4f(i.normal/(size*size),0.)).xyz);
    let prev=mat4x4f(i.pa,i.pb,i.pc,i.pd)*vec4f(i.pos,1.);
    let style=u32(field[item+1u].w);
    return BeachOut(frame.vp*world,p,n,i.pos*meter*size,i.uv,item,i.tint,
        frame.prev_vp*select(prev,world,style==20u),frame.vp_unjittered*world,style,normalize(i.a.xyz),normalize(i.b.xyz),normalize(i.c.xyz));
}

// Resolve millimetre-scale grains near the camera. Four neighbouring
// jittered nuclei give separate mineral colours and softly rounded tops.
fn crystal(uv:vec2f,foot:f32)->vec4f {
    let v=uv*712.;
    let grid=floor(v);
    var best=2.;
    var seed=0.;
    var delta=vec2f(0.);
    for(var i=0u;i<4u;i++) {
        let q=grid+vec2f(f32(i&1u),f32(i>>1u));
        let id=hash(q+0.12);
        let d=v-q-(vec2f(id,hash(q+71.93))-0.5)*0.63;
        let r=dot(d,d);
        if r<best { best=r; seed=id; delta=d; }
    }
    let mask=1.-smoothstep(0.06,0.28,best);
    return vec4f(delta*mask,mix(-0.09,0.2,mask),seed-0.5)*(1.-smoothstep(0.0007,0.0031,foot));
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

fn sand_color(p:vec3f,base:vec3f,foot:f32,depth:f32,pixel:Span)->vec3f {
    let uv=p.xy;
    let surface=sand(uv);
    let factor=inland(uv);
    let churn=surface.z*factor;
    let patches=noise(uv*1.52)+0.49*noise(uv*5.7)+0.17*noise(uv*14.3)-0.83;
    let damp=mix(1.-smoothstep(0.01,0.31,p.z),surface.y,factor);
    let wet=smoothstep(0.048,0.79,damp+patches*0.245*min(1.,damp*8.));
    let water=mix(1.-smoothstep(0.,0.116,p.z),surface.w,factor);
    let film=smoothstep(0.03,0.81,water+patches*0.29*min(1.,water*3.));
    let dx=vec2f(0.04,0.);
    let z1=sand(uv-dx).x;
    let z2=sand(uv+dx).x;
    let z3=sand(uv-dx.yx).x;
    let z4=sand(uv+dx.yx).x;
    let n0=normalize(vec3f(z1-z2,z3-z4,0.08));
    let n1=normalize(mix(base,n0,factor));
    let concave=clamp((0.25*(z1+z2+z3+z4)-surface.x)*65.,0.,1.)*factor;
    let a=sin(uv.x*1.78+uv.y*0.91);
    let b=cos(uv.x*3.13-uv.y*3.81);
    let phase=uv.x*9.3+uv.y*38.1+a*3.4+b*1.26+0.38*sin(uv.x*9.21+uv.y*2.83);
    let wind=vec2f(0.223+0.11*cos(uv.x*1.78+uv.y*0.91),0.97);
    let small=phase+noise(uv*6.28)*0.54;
    let slope=-cos(small)-0.52*cos(2.*small+1.12)+0.21*sin(small*3.-0.37);
    let swath=clamp(0.62+0.27*sin(uv.x*1.45-uv.y*1.83+a*0.71)+0.16*b+0.42*patches,0.,1.);
    let ripple=(1.-churn)*(1.-0.97*wet)*swath*(1.-smoothstep(0.013,0.076,foot));
    let grain=hash(floor(uv*1201.));
    let fleck=hash(floor(uv*429.));
    let grit=mix(grain,fleck,0.36);
    let dust=noise(uv*133.)-0.5;
    let fine=noise(uv*39.)-0.5;
    let detail=1.-smoothstep(0.003,0.018,foot);
    var quartz=vec4f(0.);
    if foot<0.0031 { quartz=crystal(uv,foot); }
    let bump=vec2f(grit-0.5,hash(floor(uv*856.)+0.78)-0.5)*0.164+vec2f(dust,noise(uv.yx*115.)-0.5)*0.086;
    let shift=wind*(0.133*ripple*slope)+(bump*detail+quartz.xy*0.44)*(1.-0.56*wet-0.34*film);
    let normal=normalize(n1+vec3f(shift,0.));
    let dark=smoothstep(0.93,0.995,noise(uv*78.)+0.34*fine-0.24*patches);
    let minerals=detail*(0.93*(grit-0.5)+dust*0.38-0.57*dark)+quartz.z+quartz.w*0.62;
    let shade=clamp(0.955+0.117*patches+fine*0.153+minerals*(1.-0.52*wet)-0.075*churn,0.23,1.64);
    let dry=vec3f(0.90,0.543,0.267)+vec3f(0.031,0.045,0.059)*fine;
    let color=mix(dry,vec3f(0.383,0.166,0.068),wet)*shade;
    let soaked=smoothstep(0.006,0.092,depth);
    let albedo=mix(color,vec3f(0.649,0.493,0.292)*shade,soaked);
    let polish=(0.44*wet*wet+0.56*film)*(1.-0.36*churn);
    let ao=1.-0.081*churn-0.39*concave-0.084*ripple*(1.-sin(small));
    var sun_n=normal;
    var reflectance=albedo;
    var rough=mix(0.87,0.154,polish);
    var shadow=ao;
    if have_scans() {
        let v=normalize(frame.eye.xyz*meter-p);
        let sample=sand_scan(p,v,pixel,detail*(1.-film));
        // Retain the mineral colour of this shore and the scanned distribution
        // of quartz and darker fines. Pore water and the surface film act separately.
        let sand_rgb=sample.diffuse*vec3f(4.01,3.54,3.17);
        let blend=clamp(sand_rgb,vec3f(0.048,0.029,0.012),vec3f(0.975));
        let form=1.+0.139*patches-0.085*churn+0.107*fine;
        let tint=mix(vec3f(1.),vec3f(0.456,0.397,0.343),wet);
        let grains=clamp(1.+0.35*minerals*(1.-0.51*wet),0.52,1.52);
        let packed=blend*form*grains;
        reflectance=mix(packed*tint,packed*vec3f(0.85,0.99,1.06),soaked);
        let slope3=sample.gradient*(0.682-0.153*wet-0.417*film);
        let forms=vec3f(wind*(0.082*ripple*slope)+bump*0.46*detail+quartz.xy*0.38,0.);
        sun_n=normalize(n1+forms*(1.-0.69*film)+slope3-n1*dot(slope3,n1));
        shadow=ao*mix(0.36,1.,sample.ao);
        rough=mix(clamp(sample.rough,0.46,0.971),0.137+0.063*(1.-sample.height),polish);
    }
    let residue=flow_field(uv).zw*factor;
    let oil=smoothstep(0.012,0.84,residue.y*(0.94+0.38*fine+0.17*dust));
    let salt=smoothstep(0.012,0.93,-residue.y)*(1.-wet);
    reflectance=mix(reflectance,vec3f(0.712,0.694,0.652)*(0.81+0.33*grit),salt*0.68);
    reflectance*=mix(vec3f(1.),vec3f(0.48,0.341,0.197),oil);
    let lit=finish(p,sun_n,reflectance,mix(rough,0.148,oil),max(polish,oil),shadow,soaked);
    let trail=residue.x;
    if trail<0.043 || depth>0.009 {return lit;}
    let air=foam_cells(uv,trail*1.52,foot);
    let bubbles=vec3f(0.19,0.275,0.411)*daytime()+solar()*sun_shadow(p,n1)*0.45*max(0.03,dot(n1,frame.sun.xyz));
    return mix(lit,bubbles,air*smoothstep(0.043,0.6,trail)*0.82);
}

// Smooth value noise in local metres. The three-dimensional veins stay
// continuous over creases and rotate with the rock.
fn mineral(p:vec3f)->f32{
    let cell=floor(p);
    let v=fract(p);
    let u=v*v*(3.-2.*v);
    let o=cell.xy+vec2f(23.,71.)*cell.z;
    let d=vec2f(23.,71.);
    let x=vec2f(1.,0.);
    let y=x.yx;
    let a=mix(mix(hash(o),hash(o+x),u.x),mix(hash(o+y),hash(o+1.),u.x),u.y);
    let b=mix(mix(hash(o+d),hash(o+d+x),u.x),mix(hash(o+d+y),hash(o+d+1.),u.x),u.y);
    return mix(a,b,u.z);
}

fn wet_node(offset:u32,id:u32)->vec2f {
    let v=field[offset+1u+id/2u];
    return select(v.xy,v.zw,id%2u!=0u);
}
fn wet_slice(offset:u32,id:u32,n:u32,f:vec2f)->vec2f {
    let a=mix(wet_node(offset,id),wet_node(offset,id+1u),f.x);
    let b=mix(wet_node(offset,id+n),wet_node(offset,id+n+1u),f.x);
    return mix(a,b,f.y);
}
fn wet_map(item:u32,local:vec3f,profile:vec4f,z:f32)->vec2f {
    let offset=u32(field[item+2u].w);
    if offset==0u {
        return vec2f(profile.x*(1.-smoothstep(profile.z-0.017,profile.z+0.042,z)));
    }
    let h=field[offset];
    let n=u32(h.w);
    let q=clamp((0.5+0.5*local/h.xyz)*(h.w-1.),vec3f(0.),vec3f(h.w-1.0001));
    let g=vec3u(q);
    let f=fract(q);
    let id=g.x+n*(g.y+n*g.z);
    return mix(wet_slice(offset,id,n,f.xy),wet_slice(offset,id+n*n,n,f.xy),f.z);
}
fn stone_color(i:BeachOut,p:vec3f,base:vec3f,foot:f32,depth:f32,pixel:Span)->vec3f {
    let sub=smoothstep(0.001,0.025,depth);
    let profile=field[i.item];
    let moisture=wet_map(i.item,i.local,profile,p.z);
    let v=i.local;
    let uv=v+vec3f(1.38,4.52,0.35)*i.uv.y;
    let l=mineral(uv*4.68);
    let n=mineral(uv*12.3);
    let f=mineral(uv*31.7);
    let g=mineral(uv*77.1);
    let h=mineral(uv*192.9);
    let grit=hash(floor((uv.xy+uv.z*vec2f(0.37,0.61))*743.));
    let detail=1.-smoothstep(0.0016,0.013,foot);
    let boundary=(g-0.5)*0.23+(n-0.5)*0.19+(h-0.5)*0.135;
    let wet=max(sub,smoothstep(0.08,0.63,moisture.x+boundary*min(1.,moisture.x*6.)));
    let film=max(sub,smoothstep(0.046,0.88,moisture.y+boundary*min(1.,moisture.y*7.)));
    let pore=smoothstep(0.615,0.721,g*0.67+h*0.33+0.27*(f-0.5));
    let vein=1.-smoothstep(0.003,0.014,abs(0.53-l+(n-0.5)*0.22+f*0.064));
    let spot=smoothstep(0.647,0.809,h*0.705+n*0.295);
    let seam=clamp(i.uv.x,0.,1.);
    var color=pow(field[i.item+1u].rgb,vec3f(2.2));
    color*=vec3f(1.06,1.01,0.906)*(0.86+0.338*l+0.36*(n-0.5)+0.29*(f-0.5)+0.197*(g-0.5)+detail*(0.47*(grit-0.5)+0.37*(h-0.5)));
    color+=vec3f(0.294,0.285,0.228)*(spot*0.76+vein*(0.23+0.12*n));
    color*=(1.-seam*0.79)*(1.-pore*0.87);
    let moss=1.-smoothstep(-0.25,0.18,p.z+0.14*(f-l)+0.04*(h-0.5));
    color=mix(color,color*vec3f(0.427,0.762,0.283)+vec3f(0.042,0.051,0.009)*n,moss);
    var bump=vec3f(f+g-1.,n+h-1.,g+h-1.)*0.118+vec3f(h-0.5,grit-0.5,g-0.5)*detail*0.131;
    var rough=mix(0.73-0.227*wet,0.148+0.13*g,film);
    var ao=(1.-seam*0.65)*(1.-pore*0.27);
    if have_scans() && i.style==21u {
        let axes=mat3x3f(i.axis_x,i.axis_y,i.axis_z);
        let nlocal=transpose(axes)*base;
        let offset=vec3f(2.395,1.673,5.886)*i.uv.y;
        let m=stone_scan(v+offset,nlocal,pixel);
        let layer=m.diffuse*vec3f(5.96,7.44,9.23);
        let mineral_tint=pow(field[i.item+1u].rgb,vec3f(2.2));
        let strata=0.923+0.149*l+0.21*(f-0.5)+0.23*(g-0.5)+0.12*(n-0.5);
        let crystal_light=0.081*vein+0.116*spot;
        let rock=min(mineral_tint*layer*strata+crystal_light,vec3f(0.91));
        let algae=moss*clamp(0.71+0.69*(0.56-m.height)+0.461*(g-0.5),0.,1.);
        color=mix(rock,rock*vec3f(0.316,0.591,0.154)+vec3f(0.037,0.065,0.005)*n,algae)*(1.-seam*0.68);
        bump=axes*m.gradient*0.91+bump*0.25;
        ao=(1.-seam*0.63)*(0.128+0.872*m.ao);
        rough=mix(clamp(m.rough-0.242*wet,0.29,0.94),0.153+0.125*m.rough,film);
    }
    if i.style==22u {
        color=vec3f(0.97,0.82,0.69)*(0.91+0.13*cos(i.uv.y*39.+n)+0.12*sin(i.uv.x*3.2));
        bump*=0.17;
        rough=0.31;
        ao=1.;
    } else if i.style==23u {
        color=vec3f(0.33,0.175,0.073)*(0.31+noise(vec2f(v.x*12.,v.y*260.)));
    } else if i.style==24u {
        color=vec3f(0.65,0.51,0.43)*(0.58+0.81*g);
    }
    let normal=normalize(base+bump*(1.-0.69*film));
    let dark=mix(vec3f(1.),vec3f(0.384,0.419,0.454),wet);
    return finish(p,normal,color*dark,rough,(0.18*wet+0.809*film)*(1.-0.67*sub),ao,sub);
}

@fragment fn strand_fragment(i:BeachOut)->Opaque {
    let p=i.pos;
    let n=normalize(i.n);
    let pixel=Span(dpdx(p),dpdy(p));
    let local_span=Span(dpdx(i.local),dpdy(i.local));
    let uv_span=mat2x2f(dpdx(i.uv),dpdy(i.uv));
    let foot=max(length(pixel.x),length(pixel.y));
    let surface=sea(p.xy);
    let depth=select(0.,surface.x-p.z,surface.y>0.0002);
    var c=vec3f(0.);
    if i.style==20u {
        c=sand_color(p,n,foot,depth,pixel);
    } else if i.style==23u || i.style>=25u {
        c=camp_surface(i,n,foot,depth,pixel,local_span,uv_span);
    } else {
        c=stone_color(i,p,n,foot,depth,local_span);
    }
    let motion=coast_uv(i.prev)-coast_uv(i.curr);
    return Opaque(vec4f(c*i.tint.rgb,1.+i.tint.a),motion);
}
