// Short world-space rays from the visible surfaces of the main camera.
#include <metal_raytracing>
using namespace metal::raytracing;
struct Corner { float2 xy [[attribute(0)]]; };
vertex float4 vertexShader(Corner a [[stage_in]]) {
    return float4(a.xy,0,1);
}
struct ContactUniforms {
    float4x4 back;
    float4 sun;
    float4 pixel; // inverse sizes of visibility field and original depth
};

float4 surface(int2 at, depth2d<float> depth, constant ContactUniforms &u) {
    int2 p=clamp(at,int2(0),int2(depth.get_width(),depth.get_height())-1);
    float2 uv=targetUV((float2(p)+0.5)*u.pixel.zw);
    float4 h=u.back*float4(uv*2-1,depth.read(uint2(p))*2-1,1);
    return float4(h.xyz,1)/h.w;
}

// Prefer the shorter derivative at silhouettes. Screen Y increases down.
float3 edge(float3 a,float3 b) { return dot(a,a)<dot(b,b) ? a : b; }
fragment float4 fragmentShader(float4 position [[position]], constant ContactUniforms &u [[buffer(0)]],
    primitive_acceleration_structure scene [[buffer(1)]], depth2d<float> depth [[texture(0)]]) {
    int2 p=int2(position.xy*u.pixel.xy/u.pixel.zw);
    float4 center=surface(p,depth,u);
    if (center.w>50000) return float4(0,0,1,1);
    float3 at=center.xyz;
    float3 dx=edge(surface(p+int2(1,0),depth,u).xyz-at,at-surface(p-int2(1,0),depth,u).xyz);
    float3 dy=edge(surface(p+int2(0,1),depth,u).xyz-at,at-surface(p-int2(0,1),depth,u).xyz);
    float3 n=cross(dy,dx);
    n=dot(n,n)>1e-8 ? normalize(n) : float3(0,0,1);
    float3 origin=at+n*clamp(center.w*0.0005f,0.6f,4.0f);

    intersector<triangle_data> query;
    query.assume_geometry_type(geometry_type::triangle);
    float ao=0, shadow=0;
    uint mask=uint(u.sun.w);
    if (mask & 1) {
        // Fixed hemisphere samples avoid temporal shimmer when the view stops.
        float3 x=normalize(cross(abs(n.z)<0.95 ? float3(0,0,1) : float3(1,0,0),n));
        float3 y=cross(n,x);
        for (int i=0;i<4;++i) {
            float3 tangent=i<2 ? x : y;
            float3 dir=n*0.6f+tangent*((i&1) ? 0.8f : -0.8f);
            auto hit=query.intersect(ray(origin,dir,0.5f,190.0f),scene);
            if (hit.type==intersection_type::triangle) ao+=0.25f*(1-hit.distance/190.0f);
        }
    }
    if ((mask & 2) && dot(n,u.sun.xyz)>0) {
        query.accept_any_intersection(true);
        auto hit=query.intersect(ray(origin,u.sun.xyz,0.5f,1600.0f),scene);
        if (hit.type==intersection_type::triangle) shadow=1;
    }
    // Preserve axial depth to within one world unit in the two UNORM channels.
    float z=round(center.w);
    return float4(ao,shadow,floor(z/256)/255,fmod(z,256.0f)/255);
}
