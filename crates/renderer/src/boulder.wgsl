// The geology library and the contact hull share a local box. Project
// tileable rock PBR in this frame so turning a stone never slides its grain.
fn rock_sample(id:i32,uv:vec2f,dx:vec2f,dy:vec2f)->Surface{
    let c=textureSampleGrad(paint,aniso,uv,id,dx,dy);
    let b=textureSampleGrad(bumps,aniso,uv,id,dx,dy);
    let a=textureSampleGrad(rough,aniso,uv,id,dx,dy);
    return Surface(c.rgb,b.xy*2.-1.,a.r,a.g,c.a);
}
fn boulder(i:ScanView,body:Placement)->Lit{
    let inverse=vec4f(-body.rotation.xyz,body.rotation.w);
    let local=spin_axis(inverse,i.pos-body.origin.xyz);
    let n=normalize(spin_axis(inverse,i.n));
    let view=normalize(frame.eye.xyz*metre-i.pos);
    let roll=body.size.w;
    let layer=i32(round(body.state.x));
    let id=select(17,layer,i32(textureNumLayers(paint))>layer);
    // Keep detail at arm's length even on pebbles, without stretching
    // the same UV chart over every stone.
    let scale=mix(2.42,0.632,smoothstep(0.03,0.33,body.size.x))*(0.814+0.433*roll);
    let q=local*scale+vec3f(roll,0.73*roll,roll*1.683)*5.31;
    let dx=dpdx(q);let dy=dpdy(q);
    let a=rock_sample(id,q.yz,dx.yz,dy.yz);
    let b=rock_sample(id,q.zx,dx.zx,dy.zx);
    let c=rock_sample(id,q.xy,dx.xy,dy.xy);
    let w=pow(abs(n),vec3f(4.));
    let k=w/max(dot(w,vec3f(1.)),0.00001);
    let albedo=a.albedo*k.x+b.albedo*k.y+c.albedo*k.z;
    let roughness=dot(k,vec3f(a.r,b.r,c.r));
    let ambient=dot(k,vec3f(a.ao,b.ao,c.ao));
    let perturbed=k.x*vec3f(0.,a.normal.x,-a.normal.y)
        +k.y*vec3f(-b.normal.y,0.,b.normal.x)+k.z*vec3f(c.normal.x,-c.normal.y,0.);
    let ridge=dot(k,vec3f(a.h,b.h,c.h));
    let strata=noise(q.xz*1.84+q.y*2.7);
    let speck=noise(q.xy*36.+q.z*14.);
    let available=textureDimensions(paint).x>1u;
    let crease=clamp(i.uv.x,0.,1.);
    let tint=mix(vec3f(0.824,0.893,0.986),vec3f(1.13,0.989,0.836),i.uv.y);
    let mineral=mix(vec3f(0.132,0.134,0.128),vec3f(0.269,0.222,0.171),strata);
    let color=select(mineral*(0.36+1.24*speck),albedo,available)*tint;
    // A capillary band follows the water. Retained film on a lifted stone
    // then drains on the simulation clock, independently of the camera.
    let gap=i.pos.z-body.state.z+0.046*(strata-0.55)+0.018*(speck-0.5);
    let soaked=1.-smoothstep(-0.006,0.081,gap);
    let water=max(soaked,max(body.state.y,region.weather.z*0.92));
    let film=clamp(water*(0.86+0.19*strata+0.206*crease),0.,1.);
    let micro=perturbed-dot(perturbed,n)*n;
    let normal=normalize(n+select(vec3f(0.),micro*(0.737-0.32*film),available&&frame.shading.x!=0u));
    let wn=spin_axis(body.rotation,normal);
    let ao=select(0.94,ambient,available)*(1.-crease*0.531);
    let dark=0.665+0.42*strata+0.123*speck+0.096*select(0.52,ridge,available);
    let diffuse=color*dark*(1.-0.367*film)*(1.-0.304*crease)*(0.86+0.246*roll);
    let occlusion=mix(0.59,1.,smoothstep(0.,0.38,i.tint.z));
    let shade=forest_light(i.pos,normalize(i.n),1.);
    let r=mix(select(0.72,clamp(roughness,0.325,0.93),available),0.182,film);
    let lit=shade_floor(i.pos,wn,diffuse,ao,r,shade,occlusion);
    let fresnel=0.035+0.384*pow(1.-clamp(dot(wn,view),0.,1.),5.);
    let reflection=air(reflect(-view,wn))*fresnel*film*ao*max(0.,0.28+0.66*wn.z);
    return finish(i.pos,select(lit+reflection,wn*0.5+0.5,frame.flags.x==2u));
}
