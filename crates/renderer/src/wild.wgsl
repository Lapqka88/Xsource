struct Region {
    size:vec4f, right:vec4f, forward:vec4f, weather:vec4f,
    climate:vec4f, windfield:vec4f, bolt:vec4f,
    sky:vec4f,shore:vec4f,cascade:array<mat4x4f,4>,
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
fn daylight()->f32{return 0.045+smoothstep(-0.12,0.21,frame.sun.z)*0.955;}
fn day()->f32{
    return daylight()*(1.+0.136*region.climate.y-0.412*region.climate.z)+region.windfield.w*1.54;
}
fn air(v:vec3f)->vec3f{
    let l=max(0.,dot(v,frame.sun.xyz));
    let clear=smoothstep(-0.08,0.44,frame.sun.z);
    let horizon=mix(vec3f(1.37,0.536,0.146),vec3f(0.703,0.787,0.928),clear);
    let cap=mix(vec3f(0.071,0.082,0.182),vec3f(0.082,0.181,0.362),clear);
    let gradient=mix(cap,horizon,exp(-6.34*max(v.z,0.)));
    let glare=(0.019*pow(l,5.)+0.071*pow(l,18.)+0.219*pow(l,144.));
    let storm=region.climate.z;
    let grey=mix(vec3f(0.414,0.481,0.569),vec3f(0.179,0.214,0.282),storm);
    return mix(gradient*daylight()+sunlight()*glare,grey*day(),
        min(1.,region.climate.w*0.94+region.climate.x*0.39));
}
// Average of exp(-z/H) along a segment. A midpoint approximation avoids
// cancellation when looking horizontally through a shallow fog bank.
fn haze_column(a:f32,b:f32,inv_h:f32)->f32{
    let low=max(0.,min(a,b))*inv_h;
    let height=max(0.,max(a,b))*inv_h-low;
    return exp(-low)*select(1.-0.5*height,(1.-exp(-height))/max(height,0.0001),height>0.006);
}
fn atmosphere_at(p:vec3f,col:vec3f)->vec3f{
    let eye=frame.eye.xyz*metre;
    let dir=p-eye;
    let dist=max(0.01,length(dir));
    let l=max(0.,dot(dir/dist,frame.sun.xyz));
    let mist=region.climate.x;
    let rain=region.climate.y;
    let storm=region.climate.z;
    let h=0.603+0.48*haze_column(eye.z,p.z,0.0069);
    let haze=mix(vec3f(0.122,0.197,0.275),vec3f(0.484,0.585,0.726),0.72*pow(l,6.)+0.32*smoothstep(613.,3915.,dist));
    var optical=vec3f(0.000213,0.00026,0.000322)*h*dist;
    // Separate a forward aerosol lobe from the blue altitude term. Warm
    // it near the setting sun and suppress it through the storm cover.
    let phase=0.108*inverseSqrt(max(0.058,1.548-1.48*l));
    let aerosol=phase*phase*(1.-0.79*region.climate.w);
    var scatter=haze*daylight()+sunlight()*(0.18*aerosol);
    if mist+rain>0.001 {
        let q=(mix(eye.xy,p.xy,0.59)-region.windfield.xy)*0.0039;
        let bank=0.546+0.73*noise(q)+0.29*noise(q*3.1);
        let low=haze_column(eye.z,p.z,0.0129);
        let depth=dist*(mist*(0.00122+0.00643*low*bank)+rain*0.00268*bank);
        let grey=mix(vec3f(0.425,0.488,0.526),vec3f(0.152,0.185,0.224),storm);
        let tint=mix(grey,vec3f(0.291,0.33,0.388),rain*(1.-storm));
        let g=tint*(0.859+0.329*pow(l,4.))*daylight()+vec3f(0.45,0.512,0.71)*region.windfield.w;
        scatter=mix(scatter,g,depth/max(0.00001,depth+optical.g));
        optical+=depth;
    }
    optical*=frame.effects.w;
    // In a wood, light filtering through the stand illuminates suspended
    // moisture. Integrate along the line of sight, counting only sunlit
    // lengths. The effect disappears above the crowns and in open fields.
    var aerial=vec3f(0.);
    if region.sky.z>0.001 && region.sky.x>0.5 && dist>1. {
        let reach=min(52.,dist);
        let ray=dir*(reach/(8.*dist));
        let phase=crown_threshold(projected(frame.vp*vec4f(p/metre,1.))*frame.screen.xy);
        var lit=0.;
        for(var j=0;j<8;j++){
            let q=eye+ray*(f32(j)+phase);
            let clip=region.cascade[1]*vec4f(q,1.);
            let uv=clip.xy*vec2f(0.5,-0.5)+0.5;
            lit+=textureSampleCompareLevel(cascade_depth,cascade_test,uv,1,clip.z-0.000034);
        }
        let length_in_air=(lit/8.)*reach;
        let volume=(0.00103+mist*0.0024)*length_in_air*region.sky.z;
        aerial=direct_sun(eye)*vec3f(0.748,0.94,1.021)*volume*(0.283+0.664*pow(l,6.));
    }
    // Under-canopy exposure must not multiply every object as the eye
    // crosses a stand boundary. Only the optical path depends on the eye.
    return mix(col+aerial,scatter,1.-exp(-optical));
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
@group(0) @binding(24) var<storage,read> shore_data:array<vec4f>;
const half_shore=vec2f(10.24,8.96);
const flow_offset=230337u;
const speed_offset=288162u;
const grain_offset=345987u;
const wave_header=412790u;
struct WaveState {
    field:vec4f,
    slope:vec2f,
}
fn wave_cell(at:vec2i)->vec4f {
    if any(at<vec2i(-4096)) || any(at>=vec2i(4096)){return vec4f(0.);}
    let u=vec2u(at+vec2i(4096));
    let entry=(u.y/32u)*256u+(u.x/32u);
    let slot=u32(shore_data[wave_header+1u+entry/4u][entry%4u]);
    if slot==0u {return vec4f(0.);}
    let site=(slot-1u)*1024u+(u.y%32u)*32u+(u.x%32u);
    return shore_data[wave_header+16385u+site];
}
fn travelling(xy:vec2f)->WaveState{
    if shore_data[wave_header].x<0.5 {return WaveState(vec4f(0.),vec2f(0.));}
    let g=xy-0.5;
    let at=vec2i(floor(g));
    let f=fract(g);
    let a=wave_cell(at);
    let b=wave_cell(at+vec2i(1,0));
    let c=wave_cell(at+vec2i(0,1));
    let d=wave_cell(at+vec2i(1,1));
    let wave=mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
    let slope=vec2f(mix(a.x-b.x,c.x-d.x,f.y),mix(a.x-c.x,b.x-d.x,f.x));
    return WaveState(wave,slope);
}

fn bank(xy:vec2f)->vec2f{return xy-region.shore.xy;}
fn margin(xy:vec2f)->f32{
    let b=half_shore-abs(bank(xy));
    return min(b.x,b.y);
}
fn zone(p:vec2f,base:u32)->vec4f{
    let g=clamp((bank(p)+half_shore)*select(12.5,25.,base==0u),vec2f(0.),select(vec2f(255.9999,223.9999),vec2f(511.9999,447.9999),base==0u));
    let i=vec2u(g);let f=fract(g);
    let stride=select(257u,513u,base==0u);
    let a=base+i.y*stride+i.x;
    return mix(mix(shore_data[a],shore_data[a+1u],f.x),mix(shore_data[a+stride],shore_data[a+stride+1u],f.x),f.y);
}
fn bed_height(xy:vec2f)->f32{
    return zone(xy,0u).x+region.shore.z;
}
fn offshore_waves(xy:vec2f,t:f32)->f32{
    let b=noise(xy*0.13+t*0.034);
    return 0.051*sin(dot(xy,vec2f(1.34,0.12))-3.62*t+1.66*b)
        +0.034*sin(dot(xy,vec2f(0.99,-0.28))-3.18*t+2.56*b)
        +0.016*sin(dot(xy,vec2f(2.42,1.08))-5.11*t+3.1*b);
}
fn bank_extent(xy:vec2f)->vec2f {
    let v=bank(xy);
    let overshoot=sign(v)*max(vec2f(0.),abs(v)-half_shore);
    return xy+overshoot*abs(overshoot)*0.46;
}
fn ground_vertex(index:u32,id:u32,water:bool)->View{
    let t=instances[id].pos;
    let side=u32(t.z)+3u;
    let st=vec2f(f32(index%side),f32(index/side))-1.;
    let local=clamp(st,vec2f(0.),vec2f(t.z));
    let d=t.w/t.z;
    var xy=t.xy+d*local;
    let exact=instances[id].shape.x;
    if water && exact>0.5 {xy=bank_extent(xy);}
    var levels=heights(xy);
    let still_level=levels.y;
    if water && levels.y>levels.x {
        levels.y=max(levels.x,levels.y+travelling(xy).field.x);
    }
    var n=vec3f(0.,0.,1.);
    let wave=offshore_waves(xy,region.size.w)*smoothstep(0.018,0.67,levels.y-levels.x)*(1.-smoothstep(0.,0.07,still_level))*(1.-smoothstep(22.,64.,distance(frame.eye.xy*metre,xy)));
    var down=select(0.,d*2.7+0.4,any(st!=local));
    if exact>0.5 {
        let grid=zone(xy,flow_offset);
        let fluid=grid.x+region.shore.z;
        let edge=margin(xy);
        down=select(0.,0.035,any(st!=local)&&edge<0.015);
        if water {
            // Fade only at the remote join. At the swash line it is the
            // solved volume, including dry cells, that determines coverage.
            let wet=smoothstep(0.00005,0.008,grid.y);
            let sheet=mix(min(levels.y,fluid-0.002),fluid,wet);
            let outside=1.-smoothstep(-2.,0.,edge);
            let ramp=smoothstep(-16.5,0.,edge);
            let lateral=max(0.,abs(bank(xy).y)-half_shore.y);
            let off=max(0.,abs(bank(xy).x)-half_shore.x);
            let ocean=1.-smoothstep(0.018,0.09,still_level);
            let curved=xy+vec2f(lateral*(0.082+noise(xy*0.31)*0.038),0.);
            let follow=zone(curved,flow_offset);
            let link=follow.x+region.shore.z;
            let adjacent=mix(min(levels.y,link-0.002),link,smoothstep(0.00005,0.008,follow.y));
            let join=mix(sheet,adjacent,smoothstep(0.,1.,lateral));
            let correction=ramp*mix(1.-smoothstep(0.,1.54,-edge),1.-smoothstep(0.,6.,off),ocean);
            let foam_noise=noise(xy*3.1+region.size.w*0.85);
            let white=grid.z*wet*min(1.,grid.y*14.)*(foam_noise-0.5)*0.053;
            levels.y=mix(levels.y+wave,join+white,correction)+wave*0.29*correction*outside;
            if edge< -16.8 {levels.y-=0.02;}
        } else {
            levels.x=bed_height(xy);
            levels.y=mix(min(levels.x,levels.y),fluid,smoothstep(0.0005,0.003,grid.y));
            let step=vec2f(0.04,0.);
            n=normalize(vec3f(bed_height(xy-step)-bed_height(xy+step),bed_height(xy-step.yx)-bed_height(xy+step.yx),0.08));
        }
    } else if !water {
        let step=vec2f(max(0.84,0.58*d),0.);
        n=normalize(vec3f(heights(xy-step).x-heights(xy+step).x,heights(xy-step.yx).x-heights(xy+step.yx).x,step.x*2.));
    }
    if water && exact<0.5{levels.y+=wave-select(0.,min(d*0.22,0.52),any(st!=local));}
    let pos=vec3f(xy,select(levels.x-down,levels.y,water));
    var hollow=0.;
    if exact>0.5 && !water {hollow=select(0.,1.,soil_tag(xy)>=16u);}
    return View(frame.vp*vec4f(pos/metre,1.),pos,n,map_uv(xy),vec4f(levels,exact,hollow));
}

// Rings outside the walkable map. The two adjacent samples on each side
// produce continuous slope normals even across the common corner vertices.
@group(0) @binding(31) var<storage,read> far_points:array<vec4f>;
@vertex fn wild_far_face(@builtin(vertex_index)i:u32)->View{
    let span=u32(region.sky.w);
    let last=arrayLength(&far_points)-1u;
    let col=i%span;
    let row=i-col;
    let here=far_points[i];
    let a=far_points[row+(col+span-1u)%span].xyz;
    let b=far_points[row+(col+1u)%span].xyz;
    let near=far_points[max(row,2u*span)-span+col].xyz;
    let beyond=far_points[min(row+span,last-(span-1u))+col].xyz;
    let normal=normalize(cross(beyond-near,b-a)+vec3f(0.,0.,0.0001));
    return View(frame.vp*vec4f(here.xyz/metre,1.),here.xyz,normal,vec2f(0.),vec4f(here.w,0.,0.,0.));
}
@fragment fn far_color(i:View)->Lit{
    let p=i.pos;
    let n=normalize(i.n);
    let family=noise(p.xy*0.0031);
    let hill=noise(p.xy*0.026+family);
    let twig=noise(p.xy*0.207+hill*0.36);
    let sun=frame.sun.xyz;
    let turf=mix(vec3f(0.047,0.082,0.013),vec3f(0.117,0.168,0.024),family);
    let tree=mix(vec3f(0.011,0.023,0.009),vec3f(0.033,0.051,0.021),hill);
    // Outside the simulation, shade the tops of irregularly spaced
    // crowns instead of drawing dark dots on a single hillside normal.
    // The four centres around this point compete by projected height.
    let cell=p.xy*0.141+0.64*family;
    let corner=floor(cell);
    var top=-1.;
    var offset=vec2f(0.);
    for(var k=0;k<4;k++){
        let at=corner+vec2f(f32(k&1),f32(k>>1));
        let shift=vec2f(hash(at),hash(at+vec2f(4.708,31.942)))-0.5;
        let delta=cell-at-shift*0.68;
        let height=0.87+0.29*shift.x-1.42*dot(delta,delta);
        if height>top {top=height;offset=delta;}
    }
    let footprint=max(length(dpdx(p)),length(dpdy(p)));
    let resolve=1.-smoothstep(3.,16.,footprint);
    let fullness=mix(0.61,clamp(top+0.34*(twig-0.5),0.,1.),resolve);
    let crowns=smoothstep(0.064,0.403,i.tint.x*(0.74+0.56*hill+0.61*(fullness-0.5)));
    let cap=normalize(n+vec3f(offset*1.72*resolve,0.23));
    let branch=max(0.,dot(cap,sun)+0.31*resolve*(twig-0.54));
    let ground=max(0.,dot(n,sun));
    let woods=tree*(0.38+0.97*fullness)*(0.64+0.69*twig);
    let cover=mix(turf*(0.91+0.19*hill),woods,crowns);
    let radiance=cover*(vec3f(0.203,0.279,0.354)*day()
        +direct_sun(p)*mix(ground,branch,crowns)*0.56);
    let sea=vec3f(0.042,0.124,0.178)*day();
    return finish(p,mix(sea,radiance,smoothstep(0.03,1.9,p.z)));
}

@vertex fn wild_land(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return ground_vertex(i,j,false);}
@vertex fn wild_water(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->View{return ground_vertex(i,j,true);}

// Pulled vertices of the full section replace just the triangles that
// touch at least one node with a void.
@vertex fn wild_section(@builtin(vertex_index)i:u32)->View{
    let cell=instances[i];
    let pos=cell.pos.xyz;
    return View(frame.vp*vec4f(pos/metre,1.),pos,cell.shape.xyz,map_uv(pos.xy),vec4f(cell.pos.w,heights(pos.xy).y,2.,cell.shape.w));
}
fn soil_tag(p:vec2f)->u32{
    let g=vec2u(clamp(round((bank(p)+half_shore)*25.),vec2f(0.),vec2f(512.,448.)));
    let site=g.y*513u+g.x;
    return u32(shore_data[grain_offset+9218u+site/4u][site%4u]);
}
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
fn topsoil(id:i32,scale:f32,q:vec2f,du:vec2f,dv:vec2f)->Surface {
    let c=textureSampleGrad(paint,aniso,q*scale,id,du*scale,dv*scale);
    let xy=textureSampleGrad(bumps,aniso,q*scale,id,du*scale,dv*scale).rg*2.-1.;
    let arm=textureSampleGrad(rough,aniso,q*scale,id,du*scale,dv*scale);
    let normal=vec2f(xy.x*0.874+xy.y*0.486,xy.x*0.486-xy.y*0.874);
    return Surface(c.rgb,normal,arm.x,arm.y,c.a);
}
fn blend_ground(a:Surface,b:Surface,t:f32)->Surface{
    return Surface(mix(a.albedo,b.albedo,t),mix(a.normal,b.normal,t),
        mix(a.ao,b.ao,t),mix(a.r,b.r,t),mix(a.h,b.h,t));
}
// Point lights from active effects use the same metre-to-Hammer scale
// as the forward pass. Unoccupied slots have zero power.
const ash_header=691319u;
fn soot(i:u32)->f32{
    return shore_data[ash_header+1u+i/4u][i%4u];
}
fn ash_cover(xy:vec2f)->f32{
    let base=shore_data[ash_header];
    if base.z<0.5 {return 0.;}
    let grid=(xy-base.xy)*4.;
    if any(grid<vec2f(0.)) || any(grid>=vec2f(255.)) {return 0.;}
    let idx=u32(grid.y)*256u+u32(grid.x);
    let uv=fract(grid);
    let value=mix(mix(soot(idx),soot(idx+1u),uv.x),mix(soot(idx+256u),soot(idx+257u),uv.x),uv.y);
    return smoothstep(0.01,0.42,value*(0.51+noise(xy*6.37)));
}
fn field_glow(p:vec3f,n:vec3f)->vec3f{
    var glow=vec3f(0.);
    for(var j=0u;j<4u;j++){
        let lamp=frame.lights[j];
        if lamp.position.w<=0. {break;}
        let d=lamp.position.xyz*metre-p;
        let r=lamp.position.w*metre;
        let range=length(d);
        if range<r{
            let fall=1.-range/r;
            glow+=lamp.color.xyz*fall*fall*(0.21+max(0.,dot(n,d)/max(0.01,range)));
        }
    }
    return glow;
}
fn shade_floor(p:vec3f,n:vec3f,albedo:vec3f,ao:f32,roughness:f32,shade:f32,occl:f32)->vec3f{
    let l=frame.sun.xyz;
    let v=normalize(frame.eye.xyz*metre-p);
    let nl=clamp(dot(n,l),0.,1.);
    let h=(l+v)*inverseSqrt(max(1.e-6,dot(l+v,l+v)));
    let nh=clamp(dot(n,h),0.,1.);let nv=clamp(dot(n,v),0.031,1.);
    let grit=clamp(roughness,0.145,1.);
    let a2=grit*grit*grit*grit;
    let den=nh*nh*(a2-1.)+1.;
    let visibility=0.5/max(0.001,nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2));
    let fresnel=0.035+0.965*pow(1.-clamp(dot(v,h),0.,1.),5.);
    let spec=fresnel*visibility*a2/max(0.000001,3.14159*den*den);
    let sky_color=mix(vec3f(0.523,0.607,0.717),vec3f(0.536,0.568,0.611),region.climate.w);
    let bounce=mix(vec3f(0.244,0.231,0.174),sky_color,n.z*0.5+0.5);
    let diffuse=ao*day()*(bounce*occl+vec3f(0.074,0.088,0.074)*(1.-occl));
    let wet_lobe=(1.-grit)*(1.-grit)*(0.035+0.57*pow(1.-nv,5.));
    let reflected=wet_lobe*sky_color*ao*occl*day()*smoothstep(-0.07,0.37,reflect(-v,n).z);
    let direct=(albedo*(0.643*(1.-fresnel))+min(spec,1.67))*nl*direct_sun(p)*shade*mix(0.63,1.,ao);
    return albedo*(diffuse+field_glow(p,n))+reflected+direct;
}
// Beyond the cascades march towards the light through the height and
// crown fields. This is also the contact shadow at the edge of a stand.
fn hill_light(p:vec3f,far:f32)->f32{
    if frame.flags.y==0u || (region.sky.x>0.5 && far<510.) || far<48.{return 1.;}
    let l=frame.sun.xyz;
    let axis=l.xy/max(0.295,l.z);
    let wobble=noise(p.xy*0.657)-0.5;
    var occlusion=0.;
    let distances=array<f32,12>(0.6,2.,4.,6.,8.5,11.,14.,17.5,21.,27.,42.,84.);
    for(var k=0;k<12;k++){
        let h=distances[k]+wobble*0.96;
        let xy=p.xy+axis*h;
        let uv=map_uv(xy);
        let q=textureSampleLevel(cover,lin,uv,0.);
        let y=textureLoad(topography,clamp(vec2i(uv*region.size.z),vec2i(0),vec2i(i32(region.size.z)-1)),0).x;
        let z=bitcast<f32>(y);
        let u=p.z+h-z;
        let terrain=1.-smoothstep(-2.,-0.15,u);
        let top=q.g*36.43;
        let hit=smoothstep(-1.3,1.14,top-u)*smoothstep(0.23,0.51,u/max(top,0.01));
        occlusion=max(occlusion,max(terrain,hit*smoothstep(0.015,0.46,q.r)));
    }
    return 1.-occlusion*0.913;
}
@fragment fn ground_color(i:View)->Lit{
    let p=i.pos;
    let n=normalize(i.n);
    let b=textureSampleLevel(biome,lin,i.uv,0.);
    let local=textureSampleLevel(cover,lin,i.uv,0.);
    let canopy=local.x;
    let distance=length(frame.eye.xyz*metre-p);
    let path=length(vec2f((local.z*255.-128.)/12.,local.w*7.083));
    let gravel=noise(p.xy*4.29)*0.63+noise(p.xy*12.7)*0.37;
    let rut=noise(p.yx*0.842)+0.41*noise(p.xy*6.66);
    let rim=path+gravel*0.316+rut*0.29-0.296;
    let track=(1.-smoothstep(0.347,0.738,rim))*smoothstep(-0.02,0.154,p.z-i.tint.y);
    let fleck=noise(p.xy*0.056)*0.55+noise(p.xy*0.197)*0.3+noise(p.xy*0.72)*0.15;
    let sand=1.-smoothstep(1.58,2.52,p.z+fleck*0.47);
    let exact=i.tint.z>0.5;
    let edge=margin(p.xy);
    var wet=1.-smoothstep(-0.023,0.39,p.z-i.tint.y+0.085*(fleck-0.42));
    var film=wet*wet;
    var churn=0.;
    if exact {
        let soil_at=zone(p.xy,0u);
        let first=zone(p.xy,speed_offset);
        let flood=zone(p.xy,flow_offset);
        wet=clamp(soil_at.y+0.25*soil_at.w,0.,1.);
        churn=soil_at.z;
        film=soil_at.w+first.z*0.18;
        if flood.y>0.004 {wet=1.;}
    }
    var layer=0u;
    if exact {layer=soil_tag(p.xy)&15u;}
    if i.tint.z>1.5 {
        wet=i.tint.w;
        film=0.;
        layer=u32(round(i.tint.x));
    }
    wet=max(wet,region.weather.z*0.74);
    // Connected turf covers the shoulder. Only fractured scarps and
    // exposed ledges reveal rock. Break up both the contour and UVs.
    let cliff=1.-smoothstep(0.487,0.693,n.z+(fleck-0.5)*0.13);
    let rock=max(smoothstep(0.537,0.91,b.b+0.35*(fleck-0.5)+0.16*(gravel-0.5)),cliff);
    let stand=b.x*0.68+canopy*0.32;
    let gaps=noise(p.xy*0.175+vec2f(3.21,6.37))*0.56+noise(p.xy*0.619)*0.44;
    let mantle=stand+0.482*(gaps-0.5)+0.241*(fleck-0.5);
    let shade=smoothstep(0.354,0.985,mantle);
    let frost=smoothstep(0.29,0.75,b.a+fleck*0.48-0.24-(1.-n.z)*1.5);
    let extended=textureNumLayers(paint)>=35u;
    let dry=p.z-i.tint.y;
    let creek=(1.-sand)*(1.-smoothstep(0.121,0.497,dry+(fleck-0.5)*0.51+(gravel-0.56)*0.168));
    let scarp=rock*(1.-sand)*(1.-frost);
    // Material weights come from the same crossing, high water mark and
    // forest mask as the placement rules. Micro-height breaks up their edges.
    let soil=select(select(3,0,shade>0.37),16,sand>0.5);
    let stone=select(select(select(select(1,2,wet>0.37),17,dry< -0.007),5,rock>0.31),7,frost>0.36);
    let face_uv=vec2f(p.y*0.712-p.x*0.602,p.z+p.x*0.136+p.y*0.127);
    let rough_scarp=vec2f(noise(p.xy*0.119+p.z*0.037),noise(p.yx*0.146));
    let uv=p.xy+vec2f(p.z*0.19,p.z*0.07);
    let a=sample_ground(soil,uv*select(0.5,0.317,soil==0));
    let c=sample_ground(stone,vec2f(uv.y,uv.x)*0.558);
    let mixval=mix(0.074,0.67,shade)*(1.-sand);
    let m=smoothstep(0.08,0.86,max(max(rock,frost),max(mixval,wet*(1.-sand)*0.86))+(c.h-a.h)*0.37);
    let dirt=mix(a.albedo,c.albedo,m);
    let meadow=(1.-sand)*(1.-shade)*(1.-rock)*(1.-wet)*(1.-frost);
    let moss=shade*(0.187+0.29*fleck)*(1.-rock)*(1.-sand)*(1.-wet)*(1.-frost);
    var xy=mix(a.normal,c.normal.yx,m);
    var ao=mix(a.ao,c.ao,m);
    var grit=mix(a.r,c.r,m);
    let rock_tint=mix(vec3f(1.),vec3f(0.673,0.781,0.881),rock);
    let base_floor=mix(dirt*vec3f(0.953,0.921,0.821),vec3f(0.049,0.055,0.02),moss);
    // Use real turf under physical grass. Vary at 80 cm, 7 m and 60 m.
    // The finer two frequencies continue past the final individual clumps.
    let stand_tone=noise(p.xy*0.018+fleck*0.45);
    let grain_field=noise(p.xy*1.193+vec2f(fleck,gravel)*0.63);
    let pasture=0.36*stand_tone+fleck*0.34+grain_field*0.194+gravel*0.106;
    let grass=mix(vec3f(0.022,0.052,0.008),vec3f(0.119,0.181,0.029),smoothstep(0.173,0.889,pasture));
    let distant=smoothstep(19.,164.,distance);
    let texture_weight=clamp(0.64+1.191*a.albedo.g,0.53,1.345);
    let open=grass*texture_weight*(0.715+0.56*gravel)*(0.673+0.196*distant);
    var col=mix(base_floor*rock_tint,open,meadow*0.988);
    if extended {
        // Two surface samples per pixel. Gradients are taken before choosing
        // a material so the edges do not fall back to a blurred mip.
        let soil_uv=vec2f(dot(uv,vec2f(0.874,0.486)),dot(uv,vec2f(-0.486,0.874)));
        let du=dpdx(soil_uv);let dv=dpdy(soil_uv);
        let cliff_uv=face_uv+rough_scarp*1.7;
        let bank_uv=soil_uv*vec2f(0.79,1.31)+rough_scarp*1.4;
        let du_cliff=dpdx(cliff_uv);let dv_cliff=dpdy(cliff_uv);
        let du_bank=dpdx(bank_uv);let dv_bank=dpdy(bank_uv);
        let coarse=0.36*fleck+0.38*noise(p.xy*0.68)+0.26*gravel;
        var turf=topsoil(22,0.314,soil_uv,du,dv);
        var other=topsoil(21,0.108,soil_uv,du,dv);
        var w=smoothstep(0.22,0.83,coarse);
        var tint=vec3f(1.);
        var mask=0.;
        let fade_rock=smoothstep(0.205,0.914,scarp);
        let fade_soil=smoothstep(0.26,0.934,mantle+0.396*(gravel-0.5));
        if creek>0.014 {
            turf=topsoil(25,0.691,soil_uv,du,dv);
            other=topsoil(select(26,27,dry< -0.162),0.464,soil_uv,du,dv);
            w=smoothstep(0.17,0.84,0.67*coarse+0.361*(1.-smoothstep(-0.431,0.19,dry)));
            mask=smoothstep(0.013,0.694,creek);
            tint=vec3f(0.994,1.083,1.152);
        } else if track>0.006 {
            turf=topsoil(20,0.691,soil_uv,du,dv);
            let pack=smoothstep(0.329,0.742,coarse+0.173*(gravel-0.5));
            let gravelly=topsoil(34,0.445,soil_uv,du,dv);
            let grass_path=topsoil(19,0.519,soil_uv,du,dv);
            other=blend_ground(gravelly,grass_path,smoothstep(0.176,0.531,rim));
            w=0.13+0.421*pack+0.349*smoothstep(0.23,0.52,rim);
            mask=smoothstep(0.005,0.817,track);
            tint=vec3f(0.975,1.031,1.137)*(0.687+0.534*gravel);
        } else if fade_rock>0.003 {
            turf=topsoil(33,0.139,bank_uv,du_bank,dv_bank);
            other=topsoil(32,0.084,cliff_uv,du_cliff,dv_cliff);
            w=smoothstep(0.31,0.984,coarse+0.516*(1.-n.z)+0.4*(rough_scarp.x-0.65));
            mask=fade_rock;
            tint=vec3f(0.612,0.751,0.91)*(0.57+0.75*stand_tone);
        } else if fade_soil>0.004 {
            turf=topsoil(1,0.522,soil_uv,du,dv);
            other=topsoil(23,0.347,soil_uv,du,dv);
            w=smoothstep(0.38,0.71,coarse+0.38*(gravel-0.5));
            mask=fade_soil;
            let humus=mix(vec3f(0.517,0.606,0.671),vec3f(0.905,0.982,1.069),coarse);
            tint=humus*mix(vec3f(1.),vec3f(0.574,0.87,0.55),smoothstep(0.52,0.85,gaps+0.37*(gravel-0.5)));
        }
        let mixh=w+(other.h-turf.h)*clamp(2.4*w*(1.-w),0.,1.);
        let rock_fine=blend_ground(turf,other,clamp(mixh,0.,1.));
        let level=rock_fine.h-a.h;
        let cover_mask=clamp(mask+level*mask*(1.-mask)*1.6,0.,1.)*(1.-sand)*(1.-frost);
        let base=rock_fine.albedo;
        let ground_grow=meadow*(1.-cover_mask);
        // Keep local leaf veins and pores through the transition between
        // moss and humus. Height contrast breaks up the flat blend.
        let seams=1.-abs(2.*w-1.);
        let litter_mix=fade_soil*mask*(1.-sand)*(1.-frost);
        tint*=max(0.32,1.+litter_mix*(0.937*(rock_fine.h-0.5)+0.46*(gravel-0.5)-0.107*seams));
        let grass_glint=clamp(0.612+base.g*2.091+0.157*rock_fine.h,0.53,1.536);
        col=mix(col*mix(1.,grass_glint,ground_grow*0.83),base*tint,cover_mask);
        let micro_relief=max(cover_mask,ground_grow*0.619);
        xy=mix(xy,rock_fine.normal,micro_relief);
        ao=mix(ao,rock_fine.ao,micro_relief*0.711);
        grit=mix(grit,rock_fine.r,cover_mask);
    }else{
        col=mix(col,vec3f(0.224,0.17,0.106)*(0.47+gravel*0.542+0.8*c.albedo.x),track*0.96);
    }
    let strata_uv=p.xy;
    let weights=pow(abs(n),vec3f(4.));
    let d3x=dpdx(p);
    let d3y=dpdy(p);
    let sandy=(layer==1u||layer==2u);
    let grain_uv=(strata_uv+vec2f(0.081,0.15))*416.;
    let grain_weight=1.-smoothstep(0.51,1.96,length(fwidth(grain_uv)));
    let grain=hash(floor(grain_uv));
    let sparkle=hash(floor(grain_uv*0.53)+vec2f(43.1,14.4));
    let strata_dx=dpdx(strata_uv);
    let strata_dy=dpdy(strata_uv);
    if layer>0u {
        let materials=array<i32,14>(16,16,0,1,1,17,5,5,0,2,2,2,0,5);
        let mineral=array<vec3f,14>(
            vec3f(1.,0.96,0.93),vec3f(0.71,0.73,0.68),vec3f(0.55,0.52,0.49),vec3f(1.09,0.77,0.62),
            vec3f(0.79,0.78,0.77),vec3f(0.84,0.83,0.79),vec3f(0.88,0.84,0.79),vec3f(0.66,0.62,0.58),
            vec3f(0.83,0.81,0.8),vec3f(0.47,0.49,0.43),vec3f(0.84,0.95,0.91),vec3f(0.73,0.74,0.65),
            vec3f(1.,0.93,0.82),vec3f(0.82,0.82,0.8));
        let index=min(layer-1u,13u);
        let mat=materials[index];
        col=fallback(mat)*mineral[index]*(0.85+0.3*gravel);
        if textureDimensions(paint).x>1u {
            var surface=topsoil(mat,0.84,strata_uv,strata_dx,strata_dy);
            if weights.x+weights.y>0.001 {
                let xface=topsoil(mat,0.84,p.yz,d3x.yz,d3y.yz);
                let yface=topsoil(mat,0.84,p.xz,d3x.xz,d3y.xz);
                let sides=blend_ground(xface,yface,weights.y/(weights.x+weights.y));
                surface=blend_ground(sides,surface,weights.z/dot(weights,vec3f(1.)));
            }
            col=surface.albedo*mineral[index];
            ao=surface.ao;
            grit=surface.r;
            xy=surface.normal;
        }
    }
    // The optional field library follows WORLD and the optional UPLAND.
    // Anchor shore debris to long tide bands, litter to the canopy and
    // aggregate to exposed banks. Displace blend edges by both height maps.
    let count=textureNumLayers(paint);
    if (count==31u || count==47u) && distance<96. && frost<0.92 {
        let patchiness=noise(p.xy*0.216+vec2f(5.3,2.7))*0.58+noise(p.yx*0.63)*0.29+gravel*0.13;
        var id=10;
        var strength=max(track,scarp)*0.67;
        var scale=0.42;
        var stain=vec3f(0.78,0.8,0.74);
        if sandy || (sand>0.32 && layer==0u) {
            let line=dry+(patchiness-0.5)*0.49;
            id=select(0,4,patchiness>0.59);
            if line<0.16 {id=select(1,2,wet>0.74);}
            if abs(line-0.27)<0.115 || (rock>0.48 && patchiness>0.44){id=3;}
            scale=select(0.28,0.41,id==4);
            stain=vec3f(1.07,1.04,1.);
            strength=select(0.42,0.81,id==3)*smoothstep(0.22,0.59,patchiness+0.12*wet);
        } else if creek>0.26 || wet>0.48 || layer==10u || layer==11u {
            id=select(8,9,shade>0.35);
            strength=max(wet,creek)*0.71;
        } else if scarp>0.38 {
            id=11;
            scale=0.27;
        } else if shade>0.14 && track<0.34 && layer==0u {
            id=select(5,6,stand_tone>0.52);
            if patchiness>0.61 {id=7;}
            stain=vec3f(0.51,0.57,0.52);
            strength=shade*0.72;
            scale=0.68;
        }
        if strength>0.01 {
            let rot=mat2x2f(vec2f(0.874,-0.486),vec2f(0.486,0.874));
            let surf=topsoil(i32(count)-12+id,scale,rot*strata_uv,rot*strata_dx,rot*strata_dy);
            let weight=clamp(strength*(0.39+patchiness*0.94+(surf.h-a.h)*0.6),0.,0.88)
                *(1.-smoothstep(41.,96.,distance))*(1.-frost);
            col=mix(col,surf.albedo*stain,weight);
            xy=mix(xy,surf.normal,weight);
            ao=mix(ao,surf.ao,weight);
            grit=mix(grit,surf.r,weight);
        }
    }
    if exact && (sandy || (sand>0.5 && layer==0u)) && distance<6. {
        let pores=(grain-0.5)*grain_weight;
        let flake=pow(sparkle,9.)*grain_weight;
        col*=1.+pores*0.59+flake*0.20;
        xy+=vec2f(pores,sparkle*grain_weight-0.5*grain_weight)*(0.205-0.139*wet);
        grit=clamp(grit+pores*0.22-wet*0.14,0.18,1.);
    }
    // Scatter attached surface details in small clusters. A cell's stamp
    // never crosses the cell border. Filter the fine ribs at grazing angles.
    let stamp=p.xy*3.6;
    let cell=floor(stamp);
    let seed=hash(cell+vec2f(29.,3.));
    let footprint=length(fwidth(stamp));
    if distance<18. && layer==0u && dry>0.007 && n.z>0.68 && frost<0.3 && churn<0.1 {
        let shore=sand>0.52;
        let cluster=noise(p.xy*0.81+vec2f(12.,4.));
        let threshold=select(0.62-0.46*shade,0.82-0.3*wet,shore);
        if (shore || shade>0.29 || track>0.32) && cluster*0.48+seed*0.52>threshold {
            let angle=hash(cell+vec2f(0.,61.))*6.283;
            let dir=vec2f(cos(angle),sin(angle));
            let offset=(vec2f(hash(cell),hash(cell+25.))-0.5)*0.52;
            let q=fract(stamp)-0.5-offset;
            let uv=vec2f(dot(q,dir),dot(q,vec2f(-dir.y,dir.x)));
            let size=0.09+hash(cell+7.)*0.139;
            let leaf=uv/max(size,0.01);
            let shell=shore || track>0.52;
            let w=max(0.015,footprint/size);
            let rib=abs(leaf.y+0.091*sin(leaf.x*3.1));
            let r=select(abs(leaf.x)*0.72+rib*1.94+0.23*leaf.x*leaf.x,length(leaf*vec2f(1.48,2.13)),shell);
            let mask=(1.-smoothstep(0.87-w,0.94+w,r))*(1.-smoothstep(0.08,0.29,footprint));
            let vein=1.-smoothstep(0.,0.016+w,rib);
            var paint_leaf=mix(vec3f(0.072,0.033,0.009),vec3f(0.28,0.155,0.031),seed)*(0.64+0.43*gravel+0.37*vein);
            if shell {paint_leaf=mix(vec3f(0.048,0.037,0.024),vec3f(0.49,0.44,0.34),hash(cell+15.))*(1.-r*0.45);}
            col=mix(col,paint_leaf,mask*0.88);
            xy+=mask*clamp(leaf.x*dir+leaf.y*vec2f(-dir.y,dir.x),vec2f(-0.4),vec2f(0.4))*select(0.32,0.92,shell);
            ao*=1.-0.46*mask*smoothstep(0.57,1.,r);
        }
    }
    let ash=ash_cover(p.xy);
    col=mix(col,vec3f(0.027,0.018,0.014)*(0.47+noise(p.xy*15.3))+col*0.077,ash);
    col*=(0.772+0.429*fleck)*(1.-wet*0.417);
    col*=mix(vec3f(1.),vec3f(0.86,0.75,0.63),churn);
    if dry< -0.005 && sand<0.5 {
        col*=vec3f(1.34,1.41,1.32);
    }
    let detail=normalize(n+vec3f(xy,0.)*select(0.,0.72,frame.shading.x!=0u));
    var light=forest_light(p,n,hill_light(p,distance));
    if exact && frame.flags.y!=0u && distance<10. && frame.sun.z>0. {
        var vis=1.;
        for(var step=1;step<=9;step++){
            let t=0.024*f32(step*step);
            let point=p+frame.sun.xyz*t;
            let separation=point.z-bed_height(point.xy);
            vis=min(vis,smoothstep(-0.013-t*0.030,0.003+t*0.012,separation));
        }
        light*=mix(1.,vis,1.-smoothstep(6.,10.,distance));
    }
    let distant_wood=smoothstep(9.,124.,distance)*smoothstep(0.19,0.84,mantle);
    // Litter under a distant crown receives less skylight than an open
    // hillside. Keep warm litter visible from the path through the wood.
    col=mix(col,col*vec3f(0.178,0.485,0.316),distant_wood);
    let occl=1.-(0.137*canopy+0.154*stand)*f32(frame.flags.z);
    var rad=shade_floor(p,detail,col,ao,mix(grit,0.19,min(1.,film*0.84+wet*0.16)),light,occl);
    // Indirect sky in the gaps, plus light transmitted through the upper
    // canopy. Preserve shadow contrast and the dark core of distant stands.
    let gap_light=(0.121+0.471*gaps)*(1.-light)*day()*smoothstep(0.19,0.78,stand);
    let understory=smoothstep(0.16,0.83,stand)*(1.-distant_wood)*(1.-track);
    rad+=col*vec3f(0.526,0.594,0.489)*gap_light*(1.-distant_wood)*ao;
    rad+=col*understory*(light*direct_sun(p)*1.19+day()*vec3f(0.164,0.17,0.112))*ao;
    // Sub-pixel grass should shade like the surrounding blades. Keep
    // deformed sand, streambed and rocky outcrops in the dielectric path.
    let carpet=select(meadow*(1.-track)*(1.-creek),0.,layer>0u);
    let sward=col*(vec3f(0.313,0.393,0.449)*occl*day()+light*direct_sun(p)*(0.187+0.398*max(0.,dot(detail,frame.sun.xyz))))*mix(0.85,1.,ao);
    rad=mix(rad,sward,carpet*(0.864-0.41*smoothstep(116.,413.,distance)));
    if exact {
        let reflected=reflect(normalize(p-frame.eye.xyz*metre),normalize(mix(detail,n,0.75)));
        let grazing=pow(1.-clamp(reflected.z,0.,1.),4.);
        rad+=air(reflected)*film*(0.024+0.37*grazing)*mix(0.32,1.,light);
        let residue=zone(p.xy,speed_offset).z;
        if residue>0.002 {
            let strand_uv=p.xy+0.011*ripples(p.xy*6.37);
            let coverage=clamp(residue*(0.39+0.61*noise(strand_uv*13.4)),0.,1.);
            let bubbles=foam_cells(strand_uv,coverage,max(length(strata_dx),length(strata_dy)));
            let suds=vec3f(0.16,0.205,0.239)*day()+direct_sun(p)*light*(0.06+0.37*max(0.,dot(n,frame.sun.xyz)));
            rad=mix(rad,suds,bubbles*0.76);
        }
    }
    if exact && i.tint.z<1.5 && i.tint.w>0.00001 {discard;}
    if !exact && region.shore.w>0.5 && edge>0.0005{discard;}
    return finish(p,select(rad,0.5+0.5*detail,frame.flags.x==2u));
}
// Linear reflectance is a property of the tree and species. Sample it
// identically for an individual blade, grouped shoot and relief atlas.
fn canopy_base(family:i32,seed:f32)->vec3f{
    let leaf=array<vec3f,4>(vec3f(0.031,0.054,0.019),vec3f(0.051,0.078,0.033),vec3f(0.026,0.049,0.029),vec3f(0.031,0.049,0.028))[family];
    let tone=mix(vec3f(0.706,0.782,0.902),vec3f(1.28,1.184,0.92),seed);
    return leaf*tone;
}
fn canopy_light(p:vec3f,view:vec3f,n:vec3f,macro_n:vec3f,albedo:vec3f,h:f32,shelter:f32,visibility:f32,wet:f32)->vec3f{
    let l=frame.sun.xyz;
    let nl=mix(dot(n,l),dot(macro_n,l),0.473);
    let forward=max(0.,dot(-l,view));
    let exposed=visibility*(0.175+0.825*shelter);
    let canopy=mix(0.225,1.,smoothstep(0.11,0.814,h));
    let bounce=(1.-canopy)*vec3f(0.367,0.42,0.276)*day()*(0.49+0.61*shelter);
    let sky=vec3f(0.225,0.31,0.409)*day()*(0.43+canopy*0.68)*(0.317+0.692*shelter)+bounce;
    let scatter=0.054+0.112*max(0.,dot(-n,l))+0.174*forward*forward;
    let direct=direct_sun(p)*exposed;
    let sun=direct*(0.656*max(0.,nl)+scatter);
    let gloss=pow(max(0.,dot(n,normalize(l+view))),17.+wet*19.);
    let shine=direct*(0.028+0.04*forward+0.044*wet)*gloss;
    return ((sky+sun+field_glow(p,n))*albedo*(1.-wet*0.207)+shine)*(0.394+canopy*0.699);
}
fn crown_face(i:u32,j:u32,axis:vec3f)->View{
    let t=instances[j];
    let uv=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.))[i];
    let centre=t.pos.xyz+vec3f(0.,0.,t.shape.y*0.52);
    let look=normalize(axis);
    let right=normalize(cross(-look,vec3f(0.,0.,1.))+vec3f(0.00001,0.,0.));
    let elevation=clamp(look.z+0.127*(hash(t.pos.xy)-0.5),0.,1.);
    let side=select(select(0u,1u,elevation>0.34),2u,elevation>0.797);
    let angle=array<f32,3>(0.06,0.598,1.204)[side];
    let view=normalize(vec3f(normalize(look.xy+vec2f(1.e-6))*cos(angle),sin(angle)));
    let up=cross(view,right);
    let span=t.shape.x;
    let rise=max(1.13*t.shape.y*cos(angle)+1.4*span*sin(angle),2.87*span*sin(angle));
    // Shear the vertical extent about the root. A free camera-facing
    // rectangle makes the foot skate as the viewer changes altitude.
    let vertical=mix(vec3f(0.,0.,1./cos(angle)),up,smoothstep(0.33,1.14,angle));
    let p=centre+right*(uv.x-0.5)*span*2.94+vertical*(0.5-uv.y)*rise;
    return View(frame.vp*vec4f(p/metre,1.),p,view,uv,vec4f(t.pos.w*3.+f32(side),t.shape.z,t.shape.xy));
}
// Both halves of a crossfade sample the same display-space micro-mask.
// Complementary thresholds avoid a hole when geometry and atlas overlap.
fn crown_threshold(pixel:vec2f)->f32{
    let temporal=any(frame.output_jitter.zw!=vec2f(0.));
    let phase=select(0.,fract(frame.misc.z*0.61803399),temporal);
    return fract(hash(floor(pixel)+vec2f(7.13,29.89))+phase);
}
fn reject_level(code:f32,pixel:vec2f)->bool{
    if code<2. {return false;}
    let cut=crown_threshold(pixel);
    return select((cut < code-2.), (cut >= code-4.), code >= 4.);
}
struct CrownView{
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) tint:vec4f,
    @location(4) @interpolate(flat) weight:f32,
}
@vertex fn wild_crown(@builtin(vertex_index)i:u32,@builtin(instance_index)j:u32)->CrownView{
    let t=instances[j];
    let b=crown_face(i,j,frame.eye.xyz*metre-t.pos.xyz-vec3f(0.,0.,t.shape.y*0.52));
    return CrownView(b.clip,b.pos,b.n,b.uv,b.tint,t.shape.w);
}
// The depth atlas contains orthographic samples. Undo the vertical
// shear about the root before moving the shaded point along the ray.
// Three slices per form, then two alder and two aspen forms.
fn crown_family(layer:i32)->i32{
    return select(layer/24,select(0,1,layer>=102),layer>=96);
}
fn crown_offset(uv:vec2f,shape:vec4f,encoded:f32)->f32{
    let id=i32(round(shape.x));
    let side=id%3;
    let angle=array<f32,3>(0.06,0.598,1.204)[side];
    let sine=sin(angle);let cosine=cos(angle);
    let radius=array<f32,4>(0.326,0.219,0.19,0.164)[crown_family(id)];
    let extent=max(1.13*shape.w*cosine+1.4*shape.z*sine,2.87*shape.z*sine);
    let shear=(0.5-uv.y)*extent*(sine/cosine)*(1.-smoothstep(0.33,1.14,angle));
    let scale=mix(shape.w,shape.z/radius,cosine*cosine);
    return clamp((encoded-0.5)*1.6*scale-shear,-0.65*shape.w,0.65*shape.w);
}
fn profile_layer(id:i32)->i32{return id+i32(textureNumLayers(woods))/2;}
struct CrownLit{
    @location(0) color:vec4f,
    @location(1) motion:vec2f,
    @builtin(frag_depth) depth:f32,
}
@fragment fn crown_color(i:CrownView)->CrownLit{
    // Do not truncate an interpolated layer index: a rounding error at an
    // edge would otherwise select pixels from two different tree species.
    let layer=i32(round(i.tint.x));
    // A 1x1 cutout mip would turn every summit into a row of squares.
    // Preserve a contour even where an entire tree spans only a few pixels.
    let grain=hash(floor(i.uv*213.)+i.tint.z*48.);
    let c=textureSampleGrad(woods,lin,i.uv,layer,
        clamp(dpdx(i.uv)*0.687,vec2f(-0.044),vec2f(0.044)),
        clamp(dpdy(i.uv)*0.687,vec2f(-0.044),vec2f(0.044)));
    let profile=textureSampleGrad(woods,lin,i.uv,profile_layer(layer),
        clamp(dpdx(i.uv)*0.687,vec2f(-0.044),vec2f(0.044)),
        clamp(dpdy(i.uv)*0.687,vec2f(-0.044),vec2f(0.044)));
    if c.a<0.268+grain*0.249 || crown_threshold(i.clip.xy)>=i.weight{discard;}
    let to_eye=normalize(frame.eye.xyz*metre-i.pos);
    let point=i.pos+to_eye*crown_offset(i.uv,i.tint,profile.r);
    let clip=frame.vp*vec4f(point/metre,1.);
    let shelter=clamp(profile.g,0.07,1.);
    let family=crown_family(layer);
    let q=c.xy*2.-1.;
    let view=normalize(i.n);
    let right=normalize(cross(-view,vec3f(0.,0.,1.)));
    let up=cross(view,right);
    let n=normalize(view*sqrt(max(0.012,1.-dot(q,q)))+right*q.x+up*q.y);
    let l=frame.sun.xyz;
    let silhouette=(i.uv-vec2f(0.5,0.364))*vec2f(2.55,-2.61);
    let macro_n=normalize(n*0.44+view*0.36+right*silhouette.x+up*silhouette.y);
    let fine=vec2f(grain,hash(floor(i.uv*171.)+i.tint.y*31.))-0.5;
    let blade=normalize(n+1.13*(fine.x*right+fine.y*up));
    let height=0.98-i.uv.y;
    let albedo=mix(vec3f(0.058,0.033,0.017),canopy_base(family,i.tint.y),profile.b);
    let neighbourhood=textureSampleLevel(cover,lin,map_uv(point.xy+l.xy*4.2),0.);
    let above=i.tint.w*(height+0.21+0.21*view.z);
    let gap=smoothstep(-3.,8.,neighbourhood.g*36.-above);
    let toward=point+l*(0.064*i.tint.w+0.42)+macro_n*0.23;
    let transmission=landscape_light(toward,1.-gap*0.918);
    let visible=(1.-0.46*gap)*(0.068+0.932*transmission);
    let variation=mix(0.572,(0.071+1.462*c.z)*(0.394+1.223*grain),profile.b);
    let col=canopy_light(point,view,blade,macro_n,albedo*variation,height+view.z*0.36,shelter,visible,region.weather.z);
    let shaded=finish(point,col);
    return CrownLit(shaded.color,shaded.motion,clamp(clip.z/clip.w,0.,1.));
}
@vertex fn wild_sky(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{
    return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],1.,1.);
}
