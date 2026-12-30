// Macroquad puts Projection, Model and _Time before the material's uniforms.
// The first two texture slots are reserved for the input and screen textures.
struct Quad { float4 pos [[position]]; float2 uv, still; float4 color; };
vertex Quad vertexShader(Vertex a [[stage_in]], constant float *u [[buffer(0)]]) {
    return {clip(matrix4(u)*matrix4(u+16)*float4(a.pos,1)),a.uv,a.normal.xy,a.color/255};
}
#ifdef SHADOW
fragment float4 fragmentShader(Quad f [[stage_in]], constant float *u [[buffer(0)]], MAPS(6)) {
    float3 p=float3(f.uv*2-1,1);
    float cloud=READ(5,float2(dot(v3(u+36),p),dot(v3(u+39),p))).a;
    float moving=mix(READ(3,targetUV(f.uv)).a,cloud,cloud);
    float3 at=v3(u+42);
    float lit=1-saturate(READ(2,targetUV(at.xy+f.uv*at.z)).a+moving)*0.55;
    float3 s=saturate(lit+0.55*READ(4,f.uv).rgb);
    return float4(pow(s,float3(1.5,1.5,1)),0.05*(1-s.r));
}
#elif defined(HALL)
fragment float4 fragmentShader(Quad f [[stage_in]], MAPS(4)) {
    float s=0;
    for (int i=0;i<4;++i) for (int j=0;j<4;++j)
        s+=READ(2,targetUV(f.uv+(float2(i,j)-1.5)/1024)).a;
    return float4(float3(saturate(1-0.55*s/16+0.55*READ(3,f.uv).r)),1);
}
#elif defined(GLOW)
fragment float4 fragmentShader(Quad f [[stage_in]], constant float *u [[buffer(0)]], MAPS(3)) {
    float4 c=READ(0,f.uv)*f.color;
    return float4(c.rgb+READ(2,f.still).rgb*u[36],c.a);
}
#else
fragment float4 fragmentShader(Quad f [[stage_in]], MAPS(1)) {
    return float4(READ(0,f.uv).rgb,0);
}
#endif
