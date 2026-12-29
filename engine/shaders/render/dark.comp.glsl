#version 460
// How much of the open sky each pixel sees past what is near it.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uint none; } push;

// The simple one works on every second pixel, and with fewer steps.
#ifdef SIMPLE
const int EACH = 2, WAYS = 2, STEPS = 3;
#else
const int EACH = 1, WAYS = 3, STEPS = 5;
#endif

vec3 where(vec2 uv, out float depth) {
    Frame f = push.frame;
    depth = textureLod(sampler2D(textures[f.depth], samplers[SHARP_CLAMP]), min(uv, 1.0 - 0.5 / f.size) * f.size / vec2(textureSize(textures[f.depth], 0)), 0.0).r;
    vec4 p = f.inverse_matrix * vec4(uv * 2.0 - 1.0, max(depth, 1e-7), 1);
    return p.xyz / p.w;
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    ivec2 own = min(pixel * EACH, ivec2(f.size) - 1);
    if (any(greaterThanEqual(pixel * EACH, ivec2(f.size)))) return;
    vec2 uv = (vec2(own) + 0.5) / f.size;
    float depth;
    vec3 at = where(uv, depth);
    if (depth <= 0.0 || push.none != 0u) {
        imageStore(images[push.to], pixel, vec4(1));
        return;
    }
    vec3 normal = texelFetch(textures[f.normal], own, 0).xyz;
    vec3 to_eye = normalize(f.eye - at);
    float reach = 1.2;
    vec4 clip = f.matrix * vec4(at, 1);
    // The reach on the screen, in parts of its height.
    float wide = min(reach / clip.w * abs(f.steady[1].y) + 0.0, 0.25);
    if (f.flat_height > 0.0) wide = reach / f.flat_height;
    wide = max(wide * 0.5, 4.0 / f.size.y);
    float turned = dither(uvec2(pixel), f.number);
    float shift = dither(uvec2(pixel.yx) + 37u, f.number);
    float open = 0.0;
    for (int i = 0; i < WAYS; i++) {
        float a = (float(i) + turned) * PI / float(WAYS);
        vec2 way = vec2(cos(a), sin(a));
        vec2 step = way * wide * vec2(f.size.y / f.size.x, 1.0);
        // The slice through the eye and this direction.
        vec4 there = f.inverse_matrix * vec4((uv + step * 0.01) * 2.0 - 1.0, max(depth, 1e-7), 1);
        vec3 along = there.xyz / there.w - at;
        along = normalize(along - to_eye * dot(along, to_eye));
        vec3 side = cross(along, to_eye);
        vec3 flatn = normal - side * dot(normal, side);
        float size = max(length(flatn), 1e-4);
        float bend = sign(dot(along, flatn)) * acos(clamp(dot(flatn, to_eye) / size, -1.0, 1.0));
        float highest[2] = float[2](cos(bend + PI * 0.5), cos(bend - PI * 0.5));
        for (int half_way = 0; half_way < 2; half_way++) {
            float s = half_way == 0 ? 1.0 : -1.0;
            for (int j = 0; j < STEPS; j++) {
                float t = pow((float(j) + shift) / float(STEPS), 1.6) + 1.5 / (wide * f.size.y) * 0.5;
                vec2 near = uv + s * step * t;
                if (any(lessThan(near, vec2(0))) || any(greaterThan(near, vec2(1)))) break;
                float d;
                vec3 to = where(near, d) - at;
                float far = length(to);
                float seen = dot(to, to_eye) / max(far, 1e-4);
                float fades = clamp(1.0 - far / reach, 0.0, 1.0);
                float floor_ = half_way == 0 ? cos(bend + PI * 0.5) : cos(bend - PI * 0.5);
                highest[half_way] = max(highest[half_way], mix(floor_, seen, sqrt(fades)));
            }
        }
        float h0 = min(acos(clamp(highest[0], -1.0, 1.0)), PI * 0.5 + bend);
        float h1 = max(-acos(clamp(highest[1], -1.0, 1.0)), bend - PI * 0.5);
        h0 = bend + min(h0 - bend, PI * 0.5);
        h1 = bend + max(h1 - bend, -PI * 0.5);
        float inner = 0.25 * (-cos(2.0 * h0 - bend) + cos(bend) + 2.0 * h0 * sin(bend))
            + 0.25 * (-cos(2.0 * h1 - bend) + cos(bend) + 2.0 * h1 * sin(bend));
        open += size * inner;
    }
    imageStore(images[push.to], pixel, vec4(clamp(open / float(WAYS), 0.0, 1.0)));
}
