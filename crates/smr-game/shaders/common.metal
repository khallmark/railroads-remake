#include <metal_stdlib>
using namespace metal;

// The engine sends tightly packed floats. Metal float3 has a 16-byte stride.
float3 v3(constant float *p) { return float3(p[0], p[1], p[2]); }
float4 v4(constant float *p) { return float4(v3(p), p[3]); }
float4x4 matrix4(constant float *p) { return float4x4(v4(p), v4(p+4), v4(p+8), v4(p+12)); }
float4 clip(float4 p) { p.z = (p.z + p.w)*0.5; return p; }
float2 targetUV(float2 p) { return float2(p.x, 1-p.y); }
float2 octa(float3 n) {
    n /= dot(abs(n), float3(1)) + 1e-6;
    if (n.z < 0) n.xy = (1-abs(n.yx))*select(float2(-1), float2(1), n.xy >= 0);
    return n.xy*(255.0/512.0)+0.5;
}
float3 lin(float3 c) { return c*(c*(c*0.305306011+0.682171111)+0.012522878); }
struct Vertex {
    float3 pos [[attribute(0)]];
    float2 uv [[attribute(1)]];
    float4 color [[attribute(2)]];
    float4 normal [[attribute(3)]];
};
#define MAPS(N) array<texture2d<float>,N> tex [[texture(0)]], array<sampler,N> smp [[sampler(0)]]
#define READ(k,uv) tex[k].sample(smp[k],uv)

// Repeating, mipmapped materials only. If even the longest axis of
// the footprint is shorter than one texel, magnification only needs a
// bilinear read of level zero. For the UV Jacobian J in texels, both
// eigenvalues of J^T J are below one iff I - J^T J is positive definite.
// Keep the branch quad-uniform for implicit derivatives on the AF path.
float4 surfaceSample(texture2d<float> image, sampler surface, float2 uv) {
    float2 size=float2(image.get_width(),image.get_height());
    float2 dx=dfdx(uv)*size, dy=dfdy(uv)*size;
    float a=dot(dx,dx), b=dot(dy,dy), c=dot(dx,dy);
    if (quad_all(a<1 && (1-a)*(1-b)>c*c)) {
        constexpr sampler mag(coord::normalized,address::repeat,filter::linear);
        return image.sample(mag,uv,level(0));
    }
    return image.sample(surface,uv);
}

// Match World::scenery_visibility and the clear color beyond the map.
float3 landscape(float3 rgb, float2 p, constant float *bounds) {
    float2 f=smoothstep(float2(bounds[0]),float2(bounds[1]),abs(p));
    return mix(rgb,float3(176,195,198)/255,1-(1-f.x)*(1-f.y));
}
