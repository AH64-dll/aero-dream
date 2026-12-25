#version 460
// What a real lens and shutter do: things blur that are out of focus, or that move while the shutter is open.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push {
    Frame frame;
    uint from;
    uint to;
    float focus;        // one over the metres to what is sharp, or 0 if everything is
    float wide;         // pixels that something far away blurs to, times metres of the focus
    float shutter;      // part of a frame in which light comes in
} push;

// Half the width of the disc that a point turns into, in pixels. `near` is one over its distance.
float disc_of(float near, float most) {
    return min(abs(near - push.focus) * push.wide, most);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    vec2 uv = (vec2(pixel) + 0.5) / f.output_size;
    vec4 own = texelFetch(textures[push.from], pixel, 0);
    ivec2 end = ivec2(f.size) - 1;
    float turned = dither(uvec2(pixel), f.number);

    // Of what is here, and of the fastest thing nearby, whose blur may reach this pixel.
    float longest = f.output_size.y * 0.04;
    vec2 speed = texelFetch(textures[f.motion], min(ivec2(uv * f.size), end), 0).xy * f.output_size * push.shutter;
    vec2 line = speed;
    if (push.shutter > 0.0) {
        for (uint i = 0u; i < 8u; i++) {
            vec2 at = uv + disc(i, 8u, turned) * longest * 0.5 / f.output_size;
            ivec2 p = clamp(ivec2(at * f.size), ivec2(0), end);
            vec2 v = texelFetch(textures[f.motion], p, 0).xy * f.output_size * push.shutter;
            if (dot(v, v) > dot(line, line)) line = v;
        }
    }
    float length_of = length(line), own_speed = min(length(speed), longest);
    if (length_of > longest) {
        line *= longest / length_of;
        length_of = longest;
    }

    float depth = texelFetch(textures[f.depth], min(ivec2(uv * f.size), end), 0).r;
    float most = push.focus > 0.0 ? f.output_size.y * 0.022 : 0.0;
    float own_disc = push.focus > 0.0 ? disc_of(depth / f.near, most) : 0.0;
    if (length_of < 1.0 && most == 0.0) {
        imageStore(images[push.to], pixel, own);
        return;
    }

    uint count = most > 0.0 ? 48u : clamp(uint(length_of), 4u, 16u);
    vec3 sum = own.rgb;
    float total = 1.0;
    for (uint i = 0u; i < count; i++) {
        vec2 away = most > 0.0 ? disc(i, count, turned) * most : vec2(0);
        // Another order than that of the disc, so that both are covered evenly.
        float along = fract(float(i) * 0.61803399 + turned) - 0.5;
        if (most == 0.0) along = (float(i) + turned) / float(count) - 0.5;
        vec2 at = uv + (away + line * along) / f.output_size;
        if (any(lessThan(at, vec2(0))) || any(greaterThan(at, vec2(1)))) continue;
        ivec2 p = min(ivec2(at * f.size), end);
        float there = texelFetch(textures[f.depth], p, 0).r;
        bool is_behind = there < depth * 0.98;
        float part = 1.0;
        if (most > 0.0) {
            // Something behind this point can't blur over it by more than the point itself is blurred.
            float size = disc_of(there / f.near, most);
            if (is_behind) size = min(size, own_disc * 2.0);
            float r = length(away);
            part = smoothstep(r - 1.0, r + 1.0, size + 0.5);
        }
        if (length_of >= 1.0) {
            float v = min(length(texelFetch(textures[f.motion], p, 0).xy * f.output_size) * push.shutter, longest);
            float r = abs(along) * length_of * 2.0;
            part *= smoothstep(r - 1.0, r + 1.0, (is_behind ? own_speed : max(v, own_speed)) + 0.5);
        }
        vec3 c = look_level(push.from, SMOOTH_CLAMP, at, 0.0).rgb;
        sum += mix(sum / total, c, part);
        total += 1.0;
    }
    imageStore(images[push.to], pixel, vec4(sum / total, own.a));
}
