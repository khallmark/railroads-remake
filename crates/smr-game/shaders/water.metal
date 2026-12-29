// WaterUniforms in scene3d.rs
struct Water { float4 pos [[position]]; float4 seen; float3 p; float below; };
vertex Water vertexShader(Vertex a [[stage_in]], constant float *u [[buffer(0)]]) {
    float4 seen=matrix4(u)*float4(a.pos,1);
    return {clip(seen),seen,a.pos,a.normal.w};
}
fragment float4 fragmentShader(Water f [[stage_in]], constant float *u [[buffer(0)]], MAPS(8)) {
    float3 p=f.p;
    float2 uv=p.xy*float2(1,-1)/1920;
    if (u[54]>0.5) {
        float4 t=READ(3,uv);
        return float4(landscape(t.rgb+t.a*t.a,p.xy,u+55)*0.7,0.7);
    }
    float3 n=mix(READ(0,uv),READ(1,uv),u[51]).rgb*2-1;
    float depth=saturate(f.below/550);
    n.z*=4-3*depth;
    n=normalize(n);
    float3 v=normalize(v3(u+48)-p), r=reflect(-v,n);
    r.z=abs(r.z);
    float4 sky=READ(2,octa(r));
    float fresnel=1-saturate(dot(v,n));
    float k=min(mix(0.1f,0.7f,fresnel*fresnel),1.5f*sqrt(depth));
    float2 shift=0.35*n.xy*sqrt(depth);
    float2 shade=(matrix4(u+16)*float4(p,1)).xy*0.5+0.5;
    float3 s=mix(lin(READ(4,targetUV(shade+0.4*shift)).rgb),float3(1),0.4);
    float2 over=p.xy-v.xy/max(v.z,0.05f)*(3500-p.z)+11100*shift;
    float4 cloud=READ(5,float2(u[52],u[53])+over*float2(1,-1)/9600);
    float thick=cloud.a*cloud.a;
    float3 air=mix(lin(sky.rgb),lin(cloud.rgb)*thick,0.9*thick);
    float4 q=matrix4(u+32)*float4(p,1);
    float4 by=READ(6,targetUV(q.xy/q.w*0.5+0.5+shift));
    air=mix(air,lin(by.rgb),0.9*by.a);
    float3 bed=lin(READ(7,targetUV(f.seen.xy/f.seen.w*0.5+0.5+shift)).rgb);
    float3 c=mix(bed,air,k)+min(sky.a,15*depth)*float3(0.992,0.814,0.46);
    return float4(landscape(sqrt(saturate(c*s)),p.xy,u+55),1);
}
