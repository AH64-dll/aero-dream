#version 460
// Joins this frame with those before it: smooth edges, less noise, and sharp pictures from fewer pixels.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uint also; uint depth; uint cover; uint cover_before; } push;

vec3 to_y(vec3 c) { return vec3(dot(c, vec3(0.25, 0.5, 0.25)), dot(c, vec3(0.5, 0, -0.5)), dot(c, vec3(-0.25, 0.5, -0.25))); }
vec3 from_y(vec3 c) { return vec3(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z); }

// Sharper than straight mixing, from 5 samples.
vec3 old(vec2 uv, vec2 size) {
    uint h = push.frame.history;
    vec2 at = uv * size, middle = floor(at - 0.5) + 0.5, t = at - middle;
    vec2 w0 = t * (-0.5 + t * (1.0 - 0.5 * t)), w1 = 1.0 + t * t * (-2.5 + 1.5 * t);
    vec2 w2 = t * (0.5 + t * (2.0 - 1.5 * t)), w3 = t * t * (-0.5 + 0.5 * t);
    vec2 w12 = w1 + w2, p0 = (middle - 1.0) / size, p3 = (middle + 2.0) / size, p12 = (middle + w2 / w12) / size;
    vec4 sum = vec4(look_level(h, SMOOTH_CLAMP, vec2(p12.x, p0.y), 0.0).rgb, 1) * (w12.x * w0.y);
    sum += vec4(look_level(h, SMOOTH_CLAMP, vec2(p0.x, p12.y), 0.0).rgb, 1) * (w0.x * w12.y);
    sum += vec4(look_level(h, SMOOTH_CLAMP, p12, 0.0).rgb, 1) * (w12.x * w12.y);
    sum += vec4(look_level(h, SMOOTH_CLAMP, vec2(p3.x, p12.y), 0.0).rgb, 1) * (w3.x * w12.y);
    sum += vec4(look_level(h, SMOOTH_CLAMP, vec2(p12.x, p3.y), 0.0).rgb, 1) * (w12.x * w3.y);
    return max(sum.rgb / sum.a, vec3(0));
}

vec3 known(vec2 uv, vec2 size) {
#ifdef SIMPLE
    // What didn't move comes from one pixel, where both are the same.
    vec2 off = abs(fract(uv * size) - 0.5);
    if (max(off.x, off.y) < 0.02) return look_level(push.frame.history, SMOOTH_CLAMP, uv, 0.0).rgb;
#endif
    return old(uv, size);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    float eye = eye_now(f);
    vec2 uv = (vec2(pixel) + 0.5) / f.output_size;
    // Where this output pixel is among the pixels that were drawn, whose centres were moved.
    vec2 at = uv * f.size - f.jitter;
    ivec2 middle = ivec2(floor(at));
    ivec2 end = ivec2(f.size) - 1;
    vec3 sum = vec3(0), mean = vec3(0), square = vec3(0);
    float weights = 0.0, nearest = -1.0, closest = 0.0, cover = 0.0, least = 1.0;
    ivec2 front = middle;
    float narrow = f.output_size.x / f.size.x;
#ifdef SIMPLE
    const float COUNT = 5.0;
    const ivec2 beside[5] = ivec2[5](ivec2(0), ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1));
    {
        for (int i = 0; i < 5; i++) {
            int x = beside[i].x, y = beside[i].y;
#else
    const float COUNT = 9.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
#endif
            ivec2 p = clamp(middle + ivec2(x, y), ivec2(0), end);
            vec3 c = to_y(calm(texelFetch(textures[f.light], p, 0).rgb, eye));
            vec2 off = (vec2(middle + ivec2(x, y)) + 0.5 - at) * narrow;
            float w = exp(-2.29 * dot(off, off));
            sum += c * w;
            weights += w;
            closest = max(closest, w);
            mean += c;
            square += c * c;
            float d = texelFetch(textures[f.depth], p, 0).r;
            if (d > nearest) { nearest = d; front = p; }
            if (d > 0.0) cover += w; else least = 0.0;
        }
    }
    vec3 now = sum / max(weights, 1e-5);
    mean /= COUNT;
    vec3 spread = sqrt(max(square / COUNT - mean * mean, vec3(0)));
    // The movement of what is in front, so that edges move with it.
    vec2 motion = texelFetch(textures[f.motion], front, 0).xy;
    vec2 before = uv - motion;
    vec3 result = now;
    float count = 1.0;
    // How much of this pixel is something solid, and not sky.
    cover = nearest <= 0.0 ? 0.0 : least > 0.0 ? 1.0 : cover / max(weights, 1e-5);
    if ((f.flags & (FIRST_FRAME | FRESH)) == 0u && all(greaterThan(before, vec2(0))) && all(lessThan(before, vec2(1)))) {
        vec3 history = to_y(calm(known(before, f.output_size), eye));
        float moved = length(motion * f.output_size);
        // What isn't near today's colours is old news. A still picture may keep more.
        vec3 room = spread * mix(1.6, 1.0, clamp(moved * 0.5, 0.0, 1.0)) + 0.002;
        vec3 off = (history - mean) / room;
        float over = max(max(abs(off.x), abs(off.y)), abs(off.z));
        if (over > 1.0) history = mean + (history - mean) / over;
        count = min(look_level(f.history, SHARP_CLAMP, before, 0.0).a + closest, mix(16.0, 7.0, clamp(moved * 0.25, 0.0, 1.0)));
        if (over > 1.0) count = min(count, 12.0);
        float part = clamp(closest / max(count, 1e-3), 0.03, 1.0);
        result = mix(history, now, part);
        if (push.cover_before != 0u && nearest > 0.0 && least < 1.0) cover = mix(look_level(push.cover_before, SMOOTH_CLAMP, before, 0.0).r, cover, part);
    }
    vec4 joined = vec4(excite(clamp(from_y(result), vec3(0), vec3(0.9999)), eye), count);
    imageStore(images[push.to], pixel, joined);
    // Sprites and particles go on top of a copy, so that later frames don't remember them.
    if (push.also != 0u) {
        imageStore(images[push.also], pixel, joined);
        imageStore(images[push.cover], pixel, vec4(cover));
        imageStore(images[push.depth], pixel, vec4(texelFetch(textures[f.depth], clamp(middle, ivec2(0), end), 0).r));
    }
}
