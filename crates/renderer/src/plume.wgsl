struct PlumeOut{
    @builtin(position) clip:vec4f,
    @location(0) st:vec2f,
    @location(1) pos:vec3f,
    @location(2) parameters:vec4f,
    @location(3) age:f32,
    @location(4) radius:f32,
}
@vertex fn plume_vertex(@builtin(vertex_index) v:u32,@builtin(instance_index) index:u32)->PlumeOut{
    let id=3u*index;
    let a=field[id];
    let b=field[id+1u];
    let gas=field[id+2u];
    let k=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(-1.,1.),vec2f(-1.,1.),vec2f(1.,-1.),vec2f(1.,1.));
    let st=k[v];
    let eye=frame.eye.xyz*meter;
    let look=normalize(eye-a.xyz);
    var up=vec3f(0.,0.,1.)+b.xyz*0.24;
    if gas.x<0. {up=b.xyz+vec3f(0.,0.,0.0001);}
    let u=normalize(cross(look,up)+vec3f(0.00001,0.,0.));
    let y=normalize(cross(u,look));
    let r=max(a.w,0.00081*distance(eye,a.xyz));
    let projected=b.xyz-look*dot(look,b.xyz);
    let len=select(select(1.48*r,r+0.006*length(b.xyz),gas.x<0.),r+0.0026*length(projected),gas.x< -1.5);
    let p=a.xyz+u*(st.x*r)+y*(st.y*len);
    return PlumeOut(frame.vp*vec4f(p/meter,1.),st,p,gas,b.w,r);
}
@fragment fn plume_fragment(i:PlumeOut)->@location(0) vec4f {
    let uv=i.clip.xy/frame.screen.xy;
    let back=linear_depth(uv,raw_z(uv));
    let fade=smoothstep(0.,0.63*i.radius,distance(back,i.pos));
    let r2=dot(i.st,i.st);
    if r2>=1. {discard;}
    let c=i.parameters;
    if c.x< -1.5 {
        let v=normalize(frame.eye.xyz*meter-i.pos);
        let rim=pow(r2,2.);
        let glint=1.-smoothstep(0.004,0.041,dot(i.st-vec2f(0.23,0.43),i.st-vec2f(0.23,0.43)));
        let shift=i.st*vec2f(-1.,1.)*min(8.,frame.screen.y*i.radius/max(0.18,length(frame.eye.xyz*meter-i.pos)));
        let pixel=vec2i(clamp(i.clip.xy+shift,vec2f(0.),frame.screen.xy-1.));
        let src=textureLoad(backdrop,pixel,0).rgb;
        let tint=mix(vec3f(0.87,0.96,1.)+vec3f(-0.15,0.1,-0.17)*c.z,vec3f(0.968,0.531,0.156),c.y);
        let col=mix(src*tint,skylight(-v),0.084+rim*0.49)+solar()*glint*0.117;
        let opacity=(0.61+0.29*rim)*fade*(1.-smoothstep(0.88,1.,r2));
        return vec4f(col*opacity,opacity);
    }
    if c.x<0. {
        let glow=exp(-5.4*r2)*smoothstep(0.,0.15,i.age)*c.y;
        return vec4f(vec3f(16.,4.7,0.37)*glow,glow*0.33);
    }
    let coords=i.pos*vec3f(14.1,14.1,8.73)-vec3f(0.26,0.3,1.3)*frame.eye.w*5.2;
    let eddy=mineral(coords)*0.63+0.37*mineral(coords*2.7+7.);
    let kernel=pow(1.-r2,2.)*fade*(0.41+eddy*1.1);
    let heat=smoothstep(620.,1670.,c.x+270.*(eddy-0.5));
    let fire=mix(vec3f(1.,0.033,0.001),vec3f(1.,0.286,0.013),heat);
    let flame=heat*kernel*c.w*0.49;
    let smoke=mix(vec3f(0.014,0.012,0.011),vec3f(0.097,0.112,0.132),eddy)*daytime();
    let steam=vec3f(0.49,0.547,0.653)*(daytime()+0.12);
    let depth=clamp(kernel*(c.z*0.133+c.y*0.141)*(1.-heat),0.,0.35);
    let fog=mix(smoke,steam,c.y/max(0.000001,c.y+c.z));
    return vec4f(fire*flame+fog*depth,depth+flame*0.032);
}
