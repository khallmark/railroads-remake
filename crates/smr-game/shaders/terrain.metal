// GroundUniforms in scene3d.rs
struct Surface {
    float4 pos [[position]];
    float3 world, normal;
    float4 first;
    float2 last;
};
vertex Surface vertexShader(Vertex a [[stage_in]], constant float *u [[buffer(0)]]) {
    return {clip(matrix4(u)*float4(a.pos,1)), a.pos, normalize(a.normal.xyz), a.color/255, a.uv};
}
#ifdef HIDE
fragment float4 fragmentShader() { return 0; }
#else
#ifdef BUMPS
#define TINT 9
#else
#define TINT 6
#endif
fragment float4 fragmentShader(Surface f [[stage_in]], constant float *u [[buffer(0)]], MAPS(TINT+2)) {
    float3 p=f.world, view=normalize(v3(u+32)-p), sun=v3(u+35);
    float3 sum=0;
#ifdef BUMPS
    float2 bumps=0;
    float4 pair=0;
    bool havePair=false;
    // The submerged ground uses its geometric normal.
    bool dry=quad_any(p.z>585.6);
#endif
    float total=0;
    // Keep texture indices static. Adjacent layers share a packed normal
    // map, and only need a second fetch when their projections differ.
    #pragma clang loop unroll(full)
    for (int i=0; i<6; ++i) {
        if (i>=int(u[51])) break;
        // Keep texture gradients defined on the entire pixel quad. Most
        // triangles have zero weight in several slots of their tile.
        float blend=i<4 ? f.first[i] : f.last[i-4];
#ifdef BUMPS
        if (i%2==0) havePair=false;
#endif
        if (!quad_any(blend!=0)) continue;
        float mode=u[45+i];
        float2 uv=(mode<0.5 ? float2(p.x,-p.y) : mode<1.5 ? p.xz : p.yz)*u[38];
        float4 layer=surfaceSample(tex[i],smp[0],uv);
        float a=layer.a*layer.a;
        float weight=blend*a*a;
        sum+=(layer.rgb*layer.rgb)*weight;
        total+=weight;
#ifdef BUMPS
        if (dry) {
            if (!havePair || mode!=u[44+i]) pair=surfaceSample(tex[6+i/2],smp[0],uv);
            havePair=true;
            bumps+=(i%2==0 ? pair.xy : pair.zw)*weight;
        }
#endif
    }
    float3 n=normalize(f.normal);
#ifdef BUMPS
    if (p.z>585.6 && total>0.0001) {
        float2 xy=2*bumps/total-1;
        n=xy.x*normalize(cross(n,float3(0,1,0)))+xy.y*normalize(cross(n,float3(1,0,0)))+
          sqrt(max(1-dot(xy,xy),0.0f))*n;
    }
#endif
    float shift=max(dot(n,sun),0.0f)-max(dot(n,float3(0.484275,-0.279596,0.829038)),0.0f);
    float2 atlas=float2(tex[TINT].get_width(),tex[TINT].get_height());
    float grid=atlas.y;
    float2 lightUV=(float2(grid,0)+(atlas.x-grid)*octa(n))/atlas;
    float3 light=pow(READ(TINT,lightUV).rgb,float3(2))*1.5*(1+0.65*shift)+1.6*pow(saturate(dot(normalize(n),normalize(view+sun))),8.0);
    float3 c=sum*light/max(total,0.0001f);
    if (p.z>585.6) {
        float2 shade=(matrix4(u+16)*float4(p,1)).xy*0.5+0.5;
        float4 s=READ(TINT+1,targetUV(shade));
        c.b+=s.a;
        c*=s.rgb;
    }
    float2 mapUV=clamp(p.xy*float2(1,-1)/64+grid*0.5,0.5,grid-0.5)/atlas;
    c*=pow(READ(TINT,mapUV).rgb,float3(2));
    if (p.z<585.6) {
        float depth=saturate((585.6-p.z)*rsqrt(max(view.z,0.01f))/500);
        float part=pow(depth,0.2);
        c=mix(c,mix(v3(u+39)*v3(u+39),v3(u+42)*v3(u+42),part),min(part,5*depth));
    }
    return float4(landscape(sqrt(c),p.xy,u+52),1);
}
#endif
