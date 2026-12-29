#version 460
// The last look at gathered light, for this picture only: neighbours on the same surface that agree.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came, lean, to_came, to_lean, step; } push;

void main() {
    Frame f = push.frame;
    ivec2 small = ivec2(gl_GlobalInvocationID.xy), end = (ivec2(f.size) + 1) / 2;
    if (any(greaterThanEqual(small, end))) return;
    vec4 came = texelFetch(textures[push.came], small, 0), lean = texelFetch(textures[push.lean], small, 0);
    if (came.a > 0.0) {
        vec3 n = texelFetch(textures[f.normal], small * 2, 0).xyz;
        vec4 clip = f.inverse_matrix * vec4((vec2(small * 2) + 0.5) / f.size * 2.0 - 1.0, 1.0 / came.a, 1);
        vec3 here = clip.xyz / clip.w;
        float wide = f.flat_height > 0.0 ? f.flat_height : distance(here, f.eye);
        const ivec2 AROUND[8] = ivec2[8](ivec2(-1, -1), ivec2(0, -1), ivec2(1, -1), ivec2(-1, 0), ivec2(1, 0), ivec2(-1, 1), ivec2(0, 1), ivec2(1, 1));
        bool soft = is_soft(f, small * 2);
        vec3 colors[9], leans[9];
        float same[9];
        colors[8] = came.rgb;
        leans[8] = lean.xyz;
        same[8] = 1.0;
        float mean = luminance(came.rgb), square = mean * mean, count = 1.0;
        for (int i = 0; i < 8; i++) {
            ivec2 p = clamp(small + AROUND[i] * int(push.step), ivec2(0), end - 1);
            vec4 c = texelFetch(textures[push.came], p, 0);
            vec4 there = f.inverse_matrix * vec4((vec2(p * 2) + 0.5) / f.size * 2.0 - 1.0, 1.0 / max(c.a, 1e-6), 1);
            float gap = abs(dot(there.xyz / there.w - here, n)) / (wide * 0.004 + 0.006);
            float facing = max(dot(texelFetch(textures[f.normal], p * 2, 0).xyz, n), 0.0);
            same[i] = c.a <= 0.0 ? 0.0 : (AROUND[i].x == 0 || AROUND[i].y == 0 ? 0.7 : 0.5) * exp(-gap) * pow(facing, 16.0);
            if (c.a > 0.0 && is_soft(f, p * 2)) same[i] = max(soft ? 0.0 : same[i], soft_joined(there.xyz / there.w - here, facing, wide) * (soft ? 1.0 : 0.3 * smoothstep(0.3, 0.7, facing)));
            else if (soft) same[i] = 0.0;
            colors[i] = c.rgb;
            leans[i] = texelFetch(textures[push.lean], p, 0).xyz;
            float l = luminance(c.rgb);
            mean += l * same[i];
            square += l * l * same[i];
            count += same[i];
        }
        // What is far from the others' middle, compared with how much they differ, is noise more than light.
        mean /= count;
        float usual = 1.2 * sqrt(max(square / count - mean * mean, 0.0)) + 0.03 * mean + 1e-6;
        vec3 sum = vec3(0), sum_lean = vec3(0);
        float weights = 0.0;
        for (int i = 0; i < 9; i++) {
            float off = (luminance(colors[i]) - mean) / usual, w = same[i] * exp(-off * off);
            sum += colors[i] * w;
            sum_lean += leans[i] * w;
            weights += w;
        }
        came.rgb = sum / max(weights, 1e-6);
        lean.xyz = sum_lean / max(weights, 1e-6);
    }
    imageStore(images[push.to_came], small, came);
    imageStore(images[push.to_lean], small, lean);
}
