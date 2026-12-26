// The volume is owned by the CPU. Draw a granular clump in the palm,
// flattened deposits in the object's local frame and loose primary grains.
const grains=370563u;
struct GrainOut {
    @builtin(position) clip:vec4f,
    @location(0) pos:vec3f,
    @location(1) normal:vec3f,
    @location(2) local:vec3f,
    @location(3) info:vec4f,
    @location(4) uv:vec2f,
    @location(5) motion:vec2f,
}
fn grain_position(id:u32,index:u32,shadow:bool)->GrainOut{
    let source=grains+index*3u;
    let packet=field[source];
    let detail=field[source+1u];
    let effect=field[source+2u];
    let kind=u32(effect.x);
    let r=packet.w;
    let center=packet.xyz;
    let corner=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),
        vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.))[id%6u];
    var p=vec3f(0.);
    var n=vec3f(0.);
    var local=vec3f(0.);
    var flow=vec3f(0.);
    if kind<2u {
        let w=select(48u,16u,kind==1u);
        let h=select(32u,10u,kind==1u);
        let uv=(vec2f(f32((id/6u)%w),f32(id/(6u*w)))+corner)/vec2f(f32(w),f32(h));
        let axis=detail.xyz;
        let tx=normalize(cross(axis,select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),abs(axis.z)>0.8)));
        let ty=cross(axis,tx);
        let angle=uv.x*6.2831853;
        let slope=(uv.y-0.5)*3.14159265;
        let tangent=(tx*cos(angle)+ty*sin(angle))*cos(slope);
        local=tangent+axis*sin(slope);
        let shape=0.88+0.151*mineral(local*1.9+effect.y)+0.084*mineral(local*6.8)+0.037*mineral(local*18.1);
        if kind==1u {
            // A rounded cone with a granular fringe which runs into the
            // supporting mesh. The angle increases with capillary bonding.
            let radial=vec2f(cos(angle),sin(angle));
            let u=uv.y*1.12;
            let xy=center.xy+radial*r*(u*shape);
            let low=center.z-r*0.52;
            var z=low;
            var gradient=vec2f(0.);
            let end=u32(effect.w);
            let begin=u32(effect.z);
            let start=max(begin,u32(max(0.,f32(index)-16.)));
            for(var j=start; j<min(index+17u,end); j++){
                let point=field[grains+j*3u];
                let support=field[grains+j*3u+1u];
                let delta=xy-point.xy;
                if dot(delta,delta)>point.w*point.w*1.89 || abs(center.z-point.z)>0.105 {continue;}
                let dist=sqrt(dot(delta,delta)+0.006*point.w*point.w);
                let peak=0.36+0.138*support.w;
                let slope=-support.xy*0.68;
                let height=point.z+dot(delta,slope)+peak*(point.w-dist);
                let blend=0.012;
                let weight=saturate(0.5+0.5*(height-z)/blend);
                z=mix(z,height,weight)+blend*weight*(1.-weight);
                gradient=mix(gradient,slope-peak*delta/dist,weight);
            }
            let grain_h=(mineral(vec3f(xy*121.,z*43.))-0.5)*0.0044;
            n=normalize(vec3f(-gradient,1.));
            p=vec3f(xy,z+grain_h-r*smoothstep(0.82,1.12,u)*0.143);
            local=(p-center)/r;
        }else{
            n=normalize(tangent+axis*sin(slope)/0.935);
            p=center+(tangent+axis*sin(slope)*0.935)*(r*shape);
        }
    }else{
        let seed=vec2f(f32(id/6u)+effect.y*242.173,effect.y*335.194);
        let jitter=vec3f(hash(seed),hash(seed.yx+0.871),hash(seed+33.))*2.-1.;
        let dir=normalize(select(frame.eye.xyz*meter-center,frame.sun.xyz,shadow));
        let tx=normalize(cross(dir,select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),abs(dir.z)>0.8)));
        let ty=cross(dir,tx);
        flow=detail.xyz;
        let rad=max(r*(0.055+0.146*hash(seed*9.39)),0.00072);
        local=jitter*(r*0.84)+flow*0.0092*jitter.y;
        n=dir;
        p=center+local+(tx*(corner.x*2.-1.)+ty*(corner.y*2.-1.))*rad;
    }
    let prev=frame.prev_vp*vec4f((p-flow/60.)/meter,1.);
    let curr=frame.vp_unjittered*vec4f(p/meter,1.);
    let clip=select(frame.vp*vec4f(p/meter,1.),frame.sun_vp*vec4f(p/meter,1.),shadow);
    return GrainOut(clip,p,n,local,vec4f(effect.x,detail.w,effect.y,r),corner*2.-1.,coast_uv(prev)-coast_uv(curr));
}
@vertex fn grain_shadow(@builtin(vertex_index) id:u32,@builtin(instance_index) index:u32)->@builtin(position) vec4f{
    return grain_position(id,index,true).clip;
}
@vertex fn grain_vertex(@builtin(vertex_index) id:u32,@builtin(instance_index) index:u32)->GrainOut{
    return grain_position(id,index,false);
}
@fragment fn grain_fragment(i:GrainOut)->Opaque{
    let grain=i.info.x>1.5;
    let seed=select(i.local*i.info.w,i.pos,i.info.x==1.);
    let grit=hash(floor((seed.xy+seed.z*vec2f(0.61,0.39))*1616.));
    let f=mineral(i.local*32.+i.info.z);
    let v=mineral(i.local*10.+i.info.z);
    let k=select(0.81+0.34*f+0.18*(v-0.5)+0.72*(grit-0.5),0.73+v*0.52,grain);
    let wet=i.info.y;
    var n=normalize(i.normal+vec3f(f-0.5,grit-0.5,v-0.5)*0.265);
    if grain{
        if dot(i.uv,i.uv)>1. {discard;}
        n=normalize(i.normal*0.67+vec3f(0.,0.,0.83)+vec3f(i.uv.x,i.uv.y,i.uv.y)*0.42);
    }
    let color=mix(vec3f(0.895,0.54,0.27),vec3f(0.47,0.239,0.114),wet)*k;
    let shaded=finish(i.pos,n,color,0.77-wet*0.24,wet*0.16,1.,0.);
    return Opaque(vec4f(shaded,1.),i.motion);
}
