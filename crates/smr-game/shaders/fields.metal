struct Grain { float4 corner [[attribute(0)]]; float4 clump [[attribute(1)]]; };
struct Stalk { float4 pos [[position]]; float2 uv, shade; };
vertex Stalk vertexShader(Grain a [[stage_in]], constant float *u [[buffer(0)]]) {
    float4 s=sin((a.clump.x+a.clump.y)*float4(0.23566477,0.14140001,0.70700002,0.35350001)+u[38]*float4(4,2.6,3.4,4.6));
    float3 sway=float3(dot(float4(1,0.5,0,0.5),s),s.z,0)*(1-a.corner.w);
    float4 p=float4(a.clump.xyz+a.corner.x*v3(u+32)+a.corner.y*v3(u+35)+sway,1);
    return {clip(matrix4(u)*p),float2(a.clump.w+a.corner.z,a.corner.w),targetUV((matrix4(u+16)*p).xy*0.5+0.5)};
}
fragment float4 fragmentShader(Stalk f [[stage_in]], constant float *u [[buffer(0)]], MAPS(2)) {
    float4 t=READ(0,f.uv);
    if (t.a*255<u[39]) discard_fragment();
    return float4(t.rgb*float3(255,225,168)*READ(1,f.shade).rgb*(246.0/65025.0),1-(1-t.a)*(1-t.a));
}
