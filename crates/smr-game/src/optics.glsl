#version 150
uniform sampler2D Texture, Depth, Clouds;
uniform mat4 back, last;
uniform vec4 eye, sun, effects, viewport;
out vec4 frag;

vec3 sampleAt(vec2 uv) {
    return texture(Texture, clamp(uv, viewport.xy * 0.5, 1.0 - viewport.xy * 0.5)).rgb;
}

float luma(vec3 c) { return dot(c, vec3(0.299, 0.587, 0.114)); }

// FXAA: estimate edge direction from the diagonal luminance gradient,
// then limit the filter footprint to the neighbourhood's contrast range.
vec3 smoothEdge(vec2 uv, vec3 c) {
    vec2 px = viewport.xy;
    float a = luma(sampleAt(uv-px));
    float b = luma(sampleAt(uv+vec2(px.x,-px.y)));
    float d = luma(sampleAt(uv+vec2(-px.x,px.y)));
    float e = luma(sampleAt(uv+px));
    float lo = min(luma(c),min(min(a,b),min(d,e)));
    float hi = max(luma(c),max(max(a,b),max(d,e)));
    if (hi-lo < max(0.04, hi*0.12)) return c;
    vec2 dir = vec2(d+e-a-b,a+d-b-e);
    float bias = max(0.008,(a+b+d+e)*0.03125);
    vec2 stepUV = px*clamp(dir/(min(abs(dir.x),abs(dir.y))+bias),-8.0,8.0);
    vec3 narrow = 0.5*(sampleAt(uv-stepUV/6.0)+sampleAt(uv+stepUV/6.0));
    vec3 wide = 0.5*narrow+0.25*(sampleAt(uv-stepUV*0.5)+sampleAt(uv+stepUV*0.5));
    return luma(wide)<lo || luma(wide)>hi ? narrow : wide;
}

void main() {
    vec2 uv = gl_FragCoord.xy*viewport.xy;
    vec3 color = sampleAt(uv);
    if (effects.w>0.5) color = smoothEdge(uv,color);
    float z = texture(Depth,uv).r;
    vec4 world = back*vec4(uv*2.0-1.0,z*2.0-1.0,1.0);
    // Inverse projection gives reciprocal forward depth before the divide.
    // Match the ten-tap disk limit in the Metal shader.
    float radius = min(effects.x*abs(1.0-eye.w*world.w),4.0);
    world /= world.w;
    vec3 ray = world.xyz-eye.xyz;
    float dist = max(length(ray),1.0);
    // Reproject static geometry for camera velocity, rejecting camera cuts.
    vec4 old = last*world;
    vec2 motion = old.w>0.0 ? (old.xy/old.w*0.5+0.5-uv)*effects.y : vec2(0.0);
    float pixels = length(motion/viewport.xy);
    if (pixels>100.0) motion = vec2(0.0);
    else motion *= min(1.0,24.0/max(1.0,pixels));
    if (radius>0.5 || length(motion/viewport.xy)>0.75) {
        // Ease in subpixel blur so crossing the sampling threshold never pops.
        radius *= smoothstep(0.5,1.0,radius);
        vec3 sum = 2.0*color;
        for (int i=0; i<10; ++i) {
            float f = (float(i)+0.5)*0.1;
            float angle = float(i)*2.399963;
            vec2 disk = vec2(cos(angle),sin(angle))*sqrt(f)*radius;
            sum += sampleAt(uv+disk*viewport.xy+motion*(f-0.5));
        }
        color = sum/12.0;
    }
    vec3 haze = vec3(0.76,0.84,0.91);
    float lengthInAir = min(dist,40000.0);
    float optical = effects.z * max(lengthInAir-0.5*eye.w,0.0)/6500.0;
    color = mix(color,haze,1.0-exp(-optical));
    if (sun.w>0.0) {
        // March towards the visible surface. Project each sample onto the
        // same cloud sheet as the terrain shadows and integrate scattering.
        float jitter = fract(52.982*fract(dot(gl_FragCoord.xy,vec2(0.06711,0.00584))));
        float stepSize = lengthInAir/sun.w;
        vec3 direction = ray/dist;
        float forward = pow(max(dot(direction,sun.xyz),0.0),4.0);
        float transmission = 1.0;
        vec3 scatter = vec3(0.0);
        for(int i=0; i<int(sun.w); ++i) {
            vec3 p = eye.xyz + direction*(float(i)+jitter)*stepSize;
            float density = exp(-max(p.z-600.0,0.0)/1650.0);
            vec2 sheet = p.xy + sun.xy*max(3500.0-p.z,0.0)/sun.z;
            float cloud = textureLod(Clouds,sheet*vec2(1.0,-1.0)/9600.0+viewport.zw,1.0).a;
            float opacity = 1.0-exp(-density*stepSize*0.000085);
            vec3 source = 0.44*haze + vec3(0.66,0.56,0.41)*(1.0-cloud)*(1.0+forward);
            scatter += transmission*opacity*source;
            transmission *= 1.0-opacity;
        }
        color = color*transmission+scatter;
    }
    frag = vec4(color,1.0);
}
