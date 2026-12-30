// Macroquad reserves the first 36 floats and texture slots 0 and 1.
struct LensUniforms {
    float4x4 projection, model;
    float4 time;
    float4x4 inverseVP, previousVP;
    float4 eye, sun, effects, viewport;
};
vertex float4 vertexShader(Vertex a [[stage_in]], constant LensUniforms &u [[buffer(0)]]) {
    return clip(u.projection*u.model*float4(a.pos,1));
}

constexpr sampler linearEdge(coord::normalized, address::clamp_to_edge, filter::linear);
half luma(half3 c) { return dot(c, half3(0.299h,0.587h,0.114h)); }
half3 pixel(texture2d<half> image, float2 uv) { return image.sample(linearEdge,uv,level(0)).rgb; }

half3 fxaa(texture2d<half> image, float2 uv, float2 px, half3 c) {
    // Exact texel neighbours. Only the later subpixel taps need filtering.
    constexpr sampler point(coord::normalized, address::clamp_to_edge, filter::nearest);
    half a=luma(image.sample(point,uv,level(0),int2(-1,-1)).rgb);
    half b=luma(image.sample(point,uv,level(0),int2( 1,-1)).rgb);
    half d=luma(image.sample(point,uv,level(0),int2(-1, 1)).rgb);
    half e=luma(image.sample(point,uv,level(0),int2( 1, 1)).rgb);
    half lo=min(luma(c),min(min(a,b),min(d,e)));
    half hi=max(luma(c),max(max(a,b),max(d,e)));
    if (hi-lo<max(0.04h,hi*0.12h)) return c;
    half2 dir=half2(d+e-a-b,a+d-b-e);
    half bias=max(0.008h,(a+b+d+e)*0.03125h);
    float2 stepUV=px*float2(clamp(dir/(min(abs(dir.x),abs(dir.y))+bias),-8.0h,8.0h));
    half3 narrow=0.5h*(pixel(image,uv-stepUV/6)+pixel(image,uv+stepUV/6));
    half3 wide=0.5h*narrow+0.25h*(pixel(image,uv-stepUV*0.5)+pixel(image,uv+stepUV*0.5));
    return luma(wide)<lo || luma(wide)>hi ? narrow : wide;
}

// Same golden-angle disk as optics.glsl. No per-fragment trigonometry.
constant float2 disk[10] = {
    float2(0.22360680,0.00000000),
    float2(-0.28558168,0.26161633),
    float2(0.04371263,-0.49808554),
    float2(0.35995761,0.46950029),
    float2(-0.66056599,-0.11684420),
    float2(0.62574522,-0.39804890),
    float2(-0.20929861,0.77858467),
    float2(-0.39915843,-0.76855224),
    float2(0.86601203,0.31626440),
    float2(-0.90093984,0.37189705)
};
#ifdef CONTACTS
// Depth-aware bilinear reconstruction. Reject taps from other surfaces
// so a building cannot project a dark border onto the sky behind it.
half visibility(texture2d<half> field,float2 uv,float z) {
    int2 size=int2(field.get_width(),field.get_height());
    float2 p=uv*float2(size)-0.5;
    float2 f=fract(p);
    float blocked=0, weight=0;
    for (int y=0;y<2;++y) for (int x=0;x<2;++x) {
        int2 at=clamp(int2(floor(p))+int2(x,y),int2(0),size-1);
        float4 sample=float4(field.read(uint2(at)));
        float delta=abs(dot(sample.zw,float2(65280,255))-z);
        float w=(x ? f.x : 1-f.x)*(y ? f.y : 1-f.y)*saturate(1-delta/max(6.0f,0.009f*z));
        blocked+=w*dot(sample.rg,float2(0.36,0.21));
        weight+=w;
    }
    return half(1-blocked/max(weight,0.16f));
}
#endif
fragment half4 fragmentShader(float4 pos [[position]], uint lane [[thread_index_in_quadgroup]],
                              constant LensUniforms &u [[buffer(0)]],
                              texture2d<half> image [[texture(0)]], depth2d<float> depth [[texture(2)]],
#ifdef CONTACTS
                              texture2d<half> contacts [[texture(4)]],
#endif
                              texture2d<half> clouds [[texture(3)]], sampler sky [[sampler(3)]]) {
    float2 px=u.viewport.xy, uv=pos.xy*px;
    half3 c=image.read(uint2(pos.xy)).rgb;
    if (u.effects.w>0.5) c=fxaa(image,uv,px,c);
    // Metal textures start at the top. The camera uses OpenGL clip space.
    float z=depth.read(uint2(pos.xy));
    float4 h=u.inverseVP*float4(targetUV(uv)*2-1,z*2-1,1);
    float3 world=h.xyz/h.w;
    float3 ray=world-u.eye.xyz;
    float dist=max(length(ray),1.0f);
    // Before dividing by w, h.w is reciprocal forward depth across a flat
    // focus plane. Limit the ten-tap disk to avoid sparse rings up close.
    float radius=min(u.effects.x*abs(1-u.eye.w*h.w),4.0f);
    float4 old=u.previousVP*float4(world,1);
    float2 motion=old.w>0 ? (targetUV(old.xy/old.w*0.5+0.5)-uv)*u.effects.y : float2(0);
    float speed=length(motion/px);
    if (speed>100) { motion=0; speed=0; }
    if (radius>0.5 || speed>0.75) {
        motion*=min(1.0f,24/max(speed,1.0f));
        radius*=smoothstep(0.5f,1.0f,radius);
        half3 sum=2.0h*c;
        for (int i=0;i<10;++i) {
            float2 offset=disk[i]*radius*float2(px.x,-px.y)+motion*(i*0.1-0.45);
            sum+=pixel(image,uv+offset);
        }
        c=sum/12.0h;
    }
#ifdef CONTACTS
    c*=visibility(contacts,uv,1/h.w);
#endif
    const half3 haze=half3(0.76h,0.84h,0.91h);
    float air=min(dist,40000.0f);
    float fog=u.effects.z*max(air-0.5*u.eye.w,0.0f)/6500;
    c=mix(haze,c,half(exp(-fog)));
    if (u.sun.w>0) {
        float jitter=fract(52.982*fract(dot(pos.xy,float2(0.06711,0.00584))));
        // Share only the low-frequency inscattering along neighbouring
        // rays. At depth edges march each pixel separately to avoid halos.
        bool share=quad_max(dist)-quad_min(dist)<0.01*quad_min(dist);
        int count=int(u.sun.w);
        int first=share ? lane*count/4 : 0;
        int last=share ? (lane+1)*count/4 : count;
        float stepSize=air/u.sun.w;
        float3 direction=ray/dist, step=direction*stepSize;
        half forward=half(saturate(dot(direction,u.sun.xyz)));
        forward*=forward;
        half3 lit=half3(0.66h,0.56h,0.41h)*(1.0h+forward*forward);
        float2 slope=u.sun.xy/u.sun.z;
        // The haze term telescopes to 1 - transmission. Integrate only
        // the cloud-weighted sunlight per step, then tint the whole ray.
        float trans=1, sunlight=0;
        for (int i=first;i<last;++i) {
            float3 p=u.eye.xyz+step*(i+jitter);
            float density=exp(-max(p.z-600,0.0f)/1650);
            float2 sheet=p.xy+slope*max(3500-p.z,0.0f);
            half shadow=clouds.sample(sky,sheet*float2(1,-1)/9600+u.viewport.zw,level(1)).a;
            float next=trans*exp(-density*stepSize*0.000085);
            sunlight+=(trans-next)*(1-shadow);
            trans=next;
        }
        if (share) {
            float2 part=float2(trans,sunlight);
            float2 a=quad_shuffle(part,0), b=quad_shuffle(part,1);
            float2 d=quad_shuffle(part,2), e=quad_shuffle(part,3);
            sunlight=a.y+a.x*(b.y+b.x*(d.y+d.x*e.y));
            trans=a.x*b.x*d.x*e.x;
        }
        c=c*half(trans)+0.44h*haze*half(1-trans)+lit*half(sunlight);
    }
    return half4(c,1);
}
