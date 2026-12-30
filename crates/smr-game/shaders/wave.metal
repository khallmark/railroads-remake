struct Wave { float4 pos [[position]]; float2 uv, shift; float strength; };
vertex Wave vertexShader(Vertex a [[stage_in]], constant float *u [[buffer(0)]]) {
    float4 k=a.color/255;
    float phase=k.r*100, size=k.a*k.b;
    float t=0.15*u[16]/max(k.g,0.004f)+phase;
    float move=250*k.g*(sin(t)-0.6);
    float3 dir=a.normal.xyz;
    float3 p=a.pos+700*size*(a.uv.x-0.5)*cross(dir,float3(0,0,1))+
             (move-460*size*a.uv.y)*dir+float3(0,0,max(move,0.0f)*0.2);
    return {clip(matrix4(u)*float4(p,1)), a.uv, float2(0.03*(u[16]+phase),0), (cos(t-0.8)+0.1)*k.a*0.65};
}
fragment float4 fragmentShader(Wave f [[stage_in]], MAPS(1)) {
    float foam=0.7*(READ(0,f.uv+f.shift).r+READ(0,f.uv-f.shift).g);
    return float4(1,1,1,saturate(f.strength*foam*READ(0,f.uv).b));
}
