// Packed vertices are shared by rolling stock, scenery and track.
struct Model {
    float4 place [[attribute(0)]];
    float4 look [[attribute(1)]];
#if defined(POSED) || defined(INSTANCED)
    float4 a [[attribute(2)]];
    float4 b [[attribute(3)]];
#endif
};
struct Part {
    float4 pos [[position]];
    float2 uv;
    float4 col;
    float3 normal, world, light;
};
float3 facing(float k) {
    float2 p=float2(floor(k/4096),fmod(k,4096.0f))/2047-1;
    float3 n=float3(p,1-abs(p.x)-abs(p.y));
    if (n.z<0) n.xy=(1-abs(p.yx))*select(float2(-1),float2(1),p>=0);
    return normalize(n);
}
float3 colour(float k) {
    uint c=uint(k);
    return float3(c>>16,(c>>8)&255,c&255)/255;
}
float3 turned(float4 q,float3 v) { return v+2*cross(q.xyz,cross(q.xyz,v)+q.w*v); }
vertex Part vertexShader(Model a [[stage_in]], constant float *u [[buffer(0)]]) {
    float4 p=float4(a.place.xyz,1);
    float3 d=facing(a.place.w);
    float4 col=float4(colour(a.look.z),a.look.w);
#ifdef INSTANCED
    // Copied in render_model.rs
    float4 q=normalize(float4(floor(a.b.xy/4096),fmod(a.b.xy,4096.0f)).xzyw/2047-1);
    float3 size=a.a.w*float3(1,1,a.b.w);
    float3 world=a.a.xyz+turned(q,size*p.xyz);
    float3 light=0;
    if (u[23]<0.5) col.rgb=col.rgb*colour(a.b.z)+(1-col.rgb);
    else if (abs(a.b.z-u[28])<0.5) light=float3(0.3,0.2,0.2);
    return {clip(matrix4(u)*float4(world,1)),a.look.xy,col,normalize(turned(q,d/size)),world,light};
#else
    // Numbers followed by optional bone rows in meshes.rs
#ifdef POSED
    float4 r0=0,r1=0,r2=0;
    for (int i=0;i<4;i++) {
        constant float *b=u+80+int(a.a[i])*12;
        r0+=a.b[i]*v4(b);
        r1+=a.b[i]*v4(b+4);
        r2+=a.b[i]*v4(b+8);
    }
    p=float4(dot(r0,p),dot(r1,p),dot(r2,p),1);
    d=float3(dot(r0.xyz,d),dot(r1.xyz,d),dot(r2.xyz,d));
#endif
    float4 world=matrix4(u)*p;
    float3 w=(matrix4(u)*float4(d,0)).xyz, n=normalize(w);
    float3 uv=float3(a.look.xy,1);
    float3 light=v3(u+46)+v3(u+49)*max(dot(u[42]>1.5 ? n : w,v3(u+52)),0.0f);
    if (u[42]>1.5) light=v3(u+43)+col.rgb*light;
    return {clip(matrix4(u+16)*world),float2(dot(v3(u+32),uv),dot(v3(u+35),uv)),col,n,world.xyz,min(light,1.0f)};
#endif
}

#ifdef INSTANCED
#define MAP 4
#define CUBE 8
#define COUNT 9
#else
#define MAP 3
#define CUBE 2
#define COUNT 7
#endif
fragment float4 fragmentShader(Part f [[stage_in]], constant float *u [[buffer(0)]], MAPS(COUNT)) {
    float3 n=normalize(f.normal), paint=1, lit=1, cam, gain, highlight;
#ifdef INSTANCED
    // Opaque buildings cast a solid silhouette. Foliage still needs its
    // texture alpha test, including all four seasonal weights.
    if (u[27]<0 && u[23]>=0.5) return float4(0,0,0,1);
    float4 t=0;
    for (int j=0;j<4;++j) if (u[19+j]!=0) t+=READ(j,f.uv)*u[19+j];
    if (u[23]<0.5 && t.a<249.5/255.0) discard_fragment();
    if (u[27]<0) return float4(0,0,0,1);
    t*=f.col;
    float alpha=u[27];
    cam=v3(u+24);
    if (u[23]<0.5) {
        float3 sun=v3(u+16), h=normalize(normalize(cam-f.world)+sun);
        return float4(t.rgb*(1.3*max(dot(n,sun),0.0f)+0.5+f.col.a*1.35*pow(max(dot(n,h),0.0f),4.0)),alpha);
    }
    gain=float3(2,3,10);
    highlight=f.light;
#else
    // Negative cut means opaque. A shadow needs no material lookup.
    float cut=u[41], lamp=u[55];
    if (lamp < -0.5 && cut<0) return float4(0,0,0,1-u[79]);
    float4 s=READ(0,f.uv);
    float4 t=s*f.col;
    if (t.a<=cut) discard_fragment();
    float alpha=(1-u[79])*(cut<0 ? 1 : t.a);
    if (lamp < -0.5) return float4(0,0,0,alpha);
    if (lamp>2.5) return float4(t.rgb*(lamp>3.5 ? 1 : 0.5),t.a);
    highlight=v3(u+73);
    paint=v3(u+76);
    cam=v3(u+38);
    gain=lamp>0.5 ? float3(1,3,32) : float3(1.2,5,10);
    float4 q=matrix4(u+57)*float4(f.world,1);
    if (u[56]>0.5 && u[56]<1.5) lit=saturate(READ(1,targetUV(q.xy*0.5+0.5)).rgb+0.5);
    if (lamp>1.5) {
        float3 studio=0.45+float3(1,0.98,0.914)*saturate(dot(n,normalize(float3(298,-341,235))))+
            float3(0.7,0.67,0.56)*saturate(dot(n,normalize(float3(-340,-266,136))))+
            float3(0.426,0.51,0.54)*saturate(dot(n,normalize(float3(27,398,86))))+
            saturate(dot(n,normalize(float3(0.25,-2.02,99.76)-f.world)));
        return float4(t.rgb*sqrt(mix(paint,float3(1),READ(MAP,f.uv).a))*studio,alpha);
    }
    if (u[42]>0.5) return float4((u[42]>1.5 ? s.rgb : t.rgb)*f.light+highlight,alpha);
#endif
    float4 m=READ(MAP,f.uv);
    float3 dx=cross(-dfdy(f.world),n), dy=cross(n,dfdx(f.world));
    float3 tangent=dx*dfdx(f.uv).x-dy*dfdy(f.uv).x;
    float3 bitangent=dx*dfdx(f.uv).y-dy*dfdy(f.uv).y;
    float size=max(dot(tangent,tangent),dot(bitangent,bitangent));
    float3 b=m.rgb*2-1;
    if (size>1e-20) n=normalize((tangent*b.x+bitangent*b.y)*rsqrt(size)+n*b.z);
    float3 v=normalize(cam-f.world);
    float3 d=lin(READ(CUBE,octa(n+float3(0,0,0.5))).rgb)*gain.x;
#ifdef SOLAR
    // The cube light was baked at noon. Apply only the change in direct
    // exposure so midday and indoor lighting retain their original color.
#ifdef INSTANCED
    float3 daylight=v3(u+16);
#else
    float3 daylight=v3(u+52);
#endif
    float shift=saturate(dot(n,daylight))-saturate(dot(n,float3(0.484275,-0.279596,0.829038)));
    d*=1+0.65f*shift;
#endif
    float shine=pow(max(dot(n,(v+n)*0.5),0.0f),gain.z);
    float3 spec=(gain.z>20 ? float3(shine) : saturate(shine*d))*lin(READ(MAP+1,f.uv).rgb);
    float3 r=reflect(-v,n);
    float turn=max(length(dfdx(r)),length(dfdy(r)));
    float4 e=tex[MAP+3].sample(smp[MAP+3],octa(r),level(max(log2(turn*128+1e-6f),0.0f)));
    float3 env=gain.y*lin(e.rgb)*lin(READ(MAP+2,f.uv).rgb)*e.a;
    float3 c=sqrt(max(d*lin(t.rgb)*mix(paint,float3(1),m.a)*lit+spec+env+highlight,0.0f));
#ifndef INSTANCED
    if (u[56]>1.5) c*=READ(1,targetUV(q.xy/q.w*0.5+0.5)).r;
#endif
    return float4(c,alpha);
}
