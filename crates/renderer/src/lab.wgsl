// Storage is indexed in vec4 units. See coast/lab.rs for bounds and layout.
const lab_base=524163u;
const tubs=lab_base+9u;

fn fire_light(p:vec3f,n:vec3f,v:vec3f,reflectance:vec3f,rough:f32)->vec3f{
    var glow=vec3f(0.);
    let count=u32(field[lab_base].y);
    for(var i=0u;i<count;i++){
        let lamp=field[lab_base+1u+i];
        let to=lamp.xyz-p;
        let d2=dot(to,to);
        let l=to*inverseSqrt(max(0.00001,d2));
        let cosine=max(0.,dot(n,l));
        let glint=pow(max(0.,dot(normalize(v+l),n)),mix(287.,9.,rough));
        let w=lamp.w*0.0000165/(d2+0.048+lamp.w*0.0000021);
        glow+=vec3f(1.,0.287,0.041)*(reflectance*(0.059+cosine*0.51)+glint*(0.078+0.29*(1.-rough)))*w;
    }
    return glow;
}

fn thermometer(temp:f32)->vec3f{
    let t=sqrt(clamp((temp-14.)/800.,0.,1.));
    let a=mix(vec3f(0.006,0.004,0.086),vec3f(0.29,0.012,0.32),smoothstep(0.01,0.28,t));
    let b=mix(a,vec3f(1.16,0.074,0.011),smoothstep(0.22,0.62,t));
    return mix(b,vec3f(2.6,1.77,0.71),smoothstep(0.58,0.96,t));
}

fn glowing(t:f32,ember:f32)->vec3f{
    let v=smoothstep(324.,1040.,t);
    return vec3f(1.,0.032+0.203*v,0.006+0.025*v*v)*(1.13*v+0.74*ember)*v;
}

fn timber_state(id:u32,local:vec3f)->vec4f{
    if id<=lab_base {return vec4f(22.,1.,0.,0.);}
    let size=field[id];
    let x=clamp((0.5+0.5*local.x/size.x)*size.w-0.5,0.,size.w-1.0001);
    let angle=atan2(local.z/size.z,local.y/size.y+0.000001);
    let f=fract(angle/6.2831853+1.)*10.;
    let start=id+1u+10u*u32(x);
    let j=u32(f)%10u;
    let k=(j+1u)%10u;
    return mix(mix(field[start+j],field[start+k],fract(f)),mix(field[start+10u+j],field[start+10u+k],fract(f)),fract(x));
}
fn log_color(i:BeachOut,n:vec3f,foot:f32,depth:f32,pixel:Span)->vec3f{
    let p=i.local;
    let id=u32(max(0.,field[i.item].w));
    let state=timber_state(id,p);
    if field[lab_base].x>0.5 {return thermometer(state.x);}
    let r=length(p.yz);
    let knot=0.005*sin(21.*p.x+0.8)*sin(67.*p.y)+0.004*mineral(p*39.);
    let fibre=mineral(p*vec3f(5.2,218.,218.)+knot*79.);
    let plate=mineral(p*vec3f(9.78,46.,46.));
    let groove=1.-smoothstep(0.027,0.163,abs(plate-0.53));
    let bark=vec3f(0.261,0.116,0.042)*(0.43+0.61*plate+0.58*fibre)*(1.-0.74*groove);
    let ring=sin((r+knot)*1392.);
    let heart=vec3f(0.575,0.314,0.13)*(0.88+0.11*ring+0.14*fibre);
    let cap=select(0.,smoothstep(field[id].x*0.941,field[id].x*0.986,abs(p.x)),id>lab_base);
    let small=hash(floor((p.xy+p.z*vec2f(0.51,0.78))*648.));
    let fine=1.-smoothstep(0.001,0.008,foot);
    let shade=mix(bark,heart,cap)*(1.+(small-0.5)*0.43*fine);
    let wet=max(state.z,wet_map(i.item,p,field[i.item],i.pos.z).x);
    let carbon=1.-smoothstep(0.6,0.997,state.y+0.14*(plate-0.5));
    let fissure=smoothstep(0.10,0.69,carbon)*(1.-smoothstep(0.01,0.073,abs(fibre-0.51)));
    let coal=vec3f(0.024,0.021,0.023)*(0.7+0.31*plate+0.6*small);
    let albedo=mix(shade,coal,carbon)*(1.-0.65*wet);
    let normal=normalize(n+vec3f(fibre-0.5,plate-0.5,groove-0.5)*0.286);
    if have_scans() {
        let axes=mat3x3f(i.axis_x,i.axis_y,i.axis_z);
        let m=trunk_scan(p,pixel,fract(f32(i.item)*0.76841));
        let exposed=1.-cap;
        let rind=m.diffuse*vec3f(1.38,1.19,1.04)*(0.851+0.27*plate+0.067*fibre);
        let bark_colour=mix(heart,rind,exposed)*(1.-0.142*cap*groove);
        let crack=exposed*(1.-smoothstep(0.33,0.59,m.height))*smoothstep(0.05,0.64,carbon);
        let char=mix(coal,vec3f(0.075,0.056,0.041),m.height*0.36)*mix(0.48,1.,m.ao);
        let blackened=mix(bark_colour,char,carbon)*(1.-0.616*wet);
        let delta=axes*m.gradient;
        let surface=normalize(n+(delta-n*dot(n,delta))*exposed*0.87+0.12*(normal-n));
        let rough=clamp(mix(0.73,m.rough,exposed)+0.13*carbon-0.435*wet,0.129,0.98);
        let lit=finish(i.pos,surface,blackened,rough,wet,mix(1.,m.ao,exposed),smoothstep(0.,0.046,depth));
        return lit+glowing(state.x,state.w)*(0.075+1.41*fissure+crack*3.48+0.28*small);
    }
    let lit=finish(i.pos,normal,albedo,0.659-0.408*wet,wet,0.94-0.31*groove,smoothstep(0.,0.046,depth));
    return lit+glowing(state.x,state.w)*(0.098+fissure*2.35+0.41*groove+0.29*small);
}

fn textile_color(p:vec3f,normal:vec3f,uv:vec2f,state:vec4f,base:vec3f,foot:f32,pixel:Span,d:mat2x2f)->vec3f{
    if field[lab_base].x>0.5 {return thermometer(state.x);}
    let view=normalize(frame.eye.xyz*meter-p);
    let n=select(-normal,normal,dot(view,normal)>0.);
    let stripe=min(uv.x,1.-uv.x);
    let hem=min(stripe,min(uv.y,1.-uv.y));
    let thread=vec2f(uv.x*474.,uv.y*511.);
    let y1=sin(thread.x*6.28318);
    let y2=sin(thread.y*6.28318);
    let across=sin(thread.y*3.14159)*sin(thread.x*3.14159);
    let fine=1.-smoothstep(0.001,0.0056,foot);
    let fleck=noise(uv*109.)-0.5;
    let fuzz=(hash(floor(uv*1264.))-0.5);
    let weave=0.955+0.159*fine*mix(y1,y2,0.5+0.5*across)+fleck*0.156+fuzz*0.144;
    let slub=(noise(uv*vec2f(54.,7.))-0.5)*0.126;
    let wet=smoothstep(0.033,0.837,state.z*(1.025+0.34*fleck));
    let edge=1.-smoothstep(0.008,0.011,hem);
    let stitch=(1.-smoothstep(0.00065,0.00182,abs(hem-0.011)))*smoothstep(0.14,0.23,fract((uv.x+uv.y)*134.));
    let trim=(1.-smoothstep(0.0039,0.0054,abs(stripe-0.053)))+(1.-smoothstep(0.0015,0.0028,abs(stripe-0.069)));
    let dyed=mix(base,vec3f(0.58,0.209,0.06),trim*0.75);
    let cloth=dyed*(weave+slub-0.18*edge+0.221*stitch)*(1.-0.664*wet);
    let brown=1.-smoothstep(0.43,0.99,state.y+0.151*fleck-0.07*smoothstep(173.,330.,state.x));
    var burnt=mix(cloth,vec3f(0.026,0.012,0.008)*(1.+0.6*fleck+fuzz*0.39),brown);
    var fiber=normalize(n+vec3f(fine*y1,fine*y2,across)*0.034);
    var rough=0.814-0.544*wet;
    var occlusion=0.91-0.15*edge;
    if have_scans() {
        let knit=jersey_scan(uv,pixel,d,n);
        let discolour=clamp(knit.diffuse*vec3f(1.83,2.46,2.92),vec3f(0.16),vec3f(1.6));
        let basecloth=dyed*discolour*(1.+slub-0.22*edge+0.31*stitch+0.061*fleck);
        let water_dark=mix(vec3f(1.),vec3f(0.309,0.372,0.391),wet);
        let dark_burn=mix(vec3f(0.041,0.016,0.008),vec3f(0.007),brown*0.83)*knit.ao;
        burnt=mix(basecloth*water_dark,dark_burn,brown);
        fiber=normalize(n+knit.gradient*(0.94-0.27*wet)+0.19*(fiber-n));
        rough=clamp(knit.rough-0.446*wet,0.285,0.961);
        occlusion=knit.ao*(1.-0.24*edge);
    }
    let lit=finish(p,fiber,burnt,rough,wet*0.51,occlusion,0.);
    let fuzz_light=pow(1.-clamp(dot(n,view),0.,1.),3.)*(0.13-0.091*wet);
    let transmission=solar()*max(0.,dot(-n,frame.sun.xyz))*0.094*(1.-0.63*wet);
    let rim=glowing(state.x,state.w)*(0.36+1.48*brown+fleck+0.61*fuzz);
    return lit+burnt*(transmission+fuzz_light)+max(rim,vec3f(0.));
}

fn camp_surface(i:BeachOut,n:vec3f,foot:f32,depth:f32,pixel:Span,local_span:Span,uv_grad:mat2x2f)->vec3f{
    let p=i.local;
    if i.style==23u {return log_color(i,n,foot,depth,local_span);}
    let base=pow(field[i.item+1u].rgb,vec3f(2.2));
    if i.style==25u {return textile_color(i.pos,n,i.uv,vec4f(22.,1.,0.,0.),base,foot,pixel,uv_grad);}
    let tarnish=mineral(p*26.);
    let speckle=mineral(p*108.);
    let corrosion=smoothstep(0.64,0.826,tarnish*0.68+speckle*0.32);
    let wear=0.83+0.26*tarnish+0.084*speckle;
    if i.style==26u {
        let c=mix(base,vec3f(0.064,0.132,0.114),corrosion);
        let r=reflect(normalize(i.pos-frame.eye.xyz*meter),n);
        return finish(i.pos,n,c*0.76,0.264+0.38*corrosion,0.56,0.84,0.)+c*skylight(r)*0.167;
    }
    if i.style==28u {
        let band=1.-smoothstep(0.092,0.102,abs(i.uv.y-0.5));
        let cap=1.-smoothstep(0.009,0.015,abs(i.uv.y-0.759));
        let buoy=mix(base,vec3f(0.861,0.064,0.012),band+cap);
        return finish(i.pos,n,buoy*wear,0.28,0.81,0.95,0.);
    }
    return finish(i.pos,n,mix(base*wear,vec3f(0.283,0.126,0.064),corrosion*0.51),0.26,0.54,0.81,0.);
}

struct YarnPoint {
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) state:vec4f,
    @location(4) base:vec3f,
    @location(5) prev:vec4f,
    @location(6) curr:vec4f,
}
@vertex fn fabric_vertex(@builtin(vertex_index) v:u32,@builtin(instance_index) index:u32)->YarnPoint{
    let f=field[index];
    let id=u32(f[v]);
    let a=field[id];
    let b=field[id+1u];
    let pos=vec4f(a.xyz/meter,1.);
    let prev=frame.prev_vp*vec4f(field[id+2u].xyz/meter,1.);
    let dye=pow(field[u32(f.w)+1u].rgb,vec3f(2.2));
    return YarnPoint(frame.vp*pos,a.xyz,b.xyz,vec2f(a.w,b.w),field[id+3u],dye,prev,frame.vp_unjittered*pos);
}
@vertex fn fabric_shadow(@builtin(vertex_index) v:u32,@builtin(instance_index) index:u32)->@builtin(position) vec4f{
    let a=field[u32(field[index][v])];
    return frame.sun_vp*vec4f(a.xyz/meter,1.);
}
@fragment fn fabric_fragment(i:YarnPoint)->Opaque{
    let foot=max(length(dpdx(i.pos)),length(dpdy(i.pos)));
    let c=textile_color(i.pos,normalize(i.n),i.uv,i.state,i.base,foot,Span(dpdx(i.pos),dpdy(i.pos)),mat2x2f(dpdx(i.uv),dpdy(i.uv)));
    return Opaque(vec4f(c,1.),coast_uv(i.prev)-coast_uv(i.curr));
}

struct PoolOut {
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) st:vec2f,
    @location(2) @interpolate(flat) item:u32,
}
fn pool_level(id:u32,uv:vec2f)->f32{
    let wave=cos(3.14159265*uv);
    let h=dot(field[id+3u],vec4f(wave,2.*wave*wave-1.))+field[id+4u].x*wave.x*wave.y;
    return min(field[id].w+h,field[id].z+field[id+1u].z);
}
@vertex fn tank_vertex(@builtin(vertex_index) v:u32,@builtin(instance_index) index:u32)->PoolOut{
    let id=tubs+index*6u;
    let c=v/6u;
    let k=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.));
    let uv=(vec2f(f32(c%24u),f32(c/24u))+k[v%6u])/24.;
    let size=field[id+1u].xy;
    let p=vec3f(field[id].xy+size*(uv-0.5),pool_level(id,uv));
    return PoolOut(frame.vp*vec4f(p/meter,1.),p,uv,id);
}
@fragment fn tank_fragment(i:PoolOut)->@location(0) vec4f{
    let id=i.item;
    let fluid=field[id+2u];
    let uv=i.clip.xy/frame.screen.xy;
    let v=normalize(frame.eye.xyz*meter-i.pos);
    let brine=clamp((fluid.y-1000.)/200.,0.,1.);
    let film=fluid.x/max(0.00001,field[id+1u].x*field[id+1u].y);
    let oil=1.-exp(-film*235.);
    let step=vec2f(0.012,0.);
    let size=field[id+1u].xy;
    let x=pool_level(id,i.st-step)-pool_level(id,i.st+step);
    let y=pool_level(id,i.st-step.yx)-pool_level(id,i.st+step.yx);
    let edge=abs(i.st-0.5);
    let meniscus=sign(i.st-0.5)*smoothstep(vec2f(0.478),vec2f(0.5),edge)*0.132;
    let n=normalize(vec3f(vec2f(x,y)/(0.024*size)-meniscus,1.));
    let behind_p=linear_depth(uv,raw_z(uv));
    let travel=length(behind_p-i.pos);
    var off=clamp(uv+vec2f(n.x,-n.y)*min(travel,0.34)*0.22,vec2f(0.001),vec2f(0.999));
    if raw_z(off)<i.clip.z {off=uv;}
    let src=textureSampleLevel(backdrop,filtering,off,0.).rgb;
    let dye=mix(mix(vec3f(0.072,0.432,0.493),vec3f(0.19,0.43,0.343),brine),vec3f(0.556,0.207,0.009),oil);
    let transmit=mix(src,dye*(0.09+0.66*daytime()),1.-exp(-travel*(1.7+brine)-min(travel,film)*35.));
    let sheen=reflect(-v,n);
    let fres=0.042+0.927*pow(1.-max(0.,dot(v,n)),5.);
    let spec=pow(max(0.,dot(sheen,frame.sun.xyz)),892.)*sun_shadow(i.pos,n);
    let c=mix(transmit,reflected(i.pos,sheen,skylight(sheen)),fres)+solar()*spec*0.52;
    return vec4f(c+fire_light(i.pos,n,v,dye,0.13)*0.23,1.);
}
