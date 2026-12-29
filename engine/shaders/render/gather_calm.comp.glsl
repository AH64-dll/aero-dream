#version 460
// Takes the noise out of gathered light: joins each pixel with its past, and with neighbours on the same surface.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came, lean, old_came, old_lean, to_came, to_lean; } push;

const float LONGEST = 40.0;

void main() {
    Frame f = push.frame;
    ivec2 small = ivec2(gl_GlobalInvocationID.xy), pixel = small * 2, end = (ivec2(f.size) + 1) / 2;
    if (any(greaterThanEqual(small, end))) return;
    vec4 came = texelFetch(textures[push.came], small, 0), lean = texelFetch(textures[push.lean], small, 0);
    float far = came.a;
    if (far <= 0.0) {
        imageStore(images[push.to_came], small, vec4(0));
        imageStore(images[push.to_lean], small, vec4(0));
        return;
    }
    vec2 motion = texelFetch(textures[f.motion], pixel, 0).xy;
    vec2 at = ((vec2(pixel) + 0.5) / f.size - motion) * f.size_before * 0.5 - 0.25;
    ivec2 base = ivec2(floor(at));
    vec2 share = at - vec2(base);
    bool soft = is_soft(f, pixel);
    vec4 old_came = vec4(0), old_lean = vec4(0);
    float sum = 0.0;
    if ((f.flags & FIRST_FRAME) == 0u) {
        for (int i = 0; i < 4; i++) {
            ivec2 step = ivec2(i & 1, i >> 1), p = base + step;
            if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, (ivec2(f.size_before) + 1) / 2))) continue;
            vec4 c = texelFetch(textures[push.old_came], p, 0);
            if (abs(c.a - far) > (soft ? 0.25 : 0.08) * far) continue;
            vec2 w2 = mix(1.0 - share, share, vec2(step));
            float w = w2.x * w2.y;
            old_came += c * w;
            old_lean += texelFetch(textures[push.old_lean], p, 0) * w;
            sum += w;
        }
    }
    float count = 0.0;
    if (sum > 0.05) {
        old_came /= sum;
        old_lean /= sum;
        count = old_lean.a;
    }
    // The plane that this pixel's surface lies in, to tell who is a neighbour on it.
    vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz;
    vec4 clip = f.inverse_matrix * vec4((vec2(pixel) + 0.5) / f.size * 2.0 - 1.0, 1.0 / far, 1);
    vec3 here = clip.xyz / clip.w;
    float wide = f.flat_height > 0.0 ? f.flat_height : distance(here, f.eye);
    float radius = max(34.0 / (1.0 + count * 0.35), soft ? 12.0 : 5.0) * clamp(f.size.y / 1080.0, 0.7, 2.0) + 1.0;
    float turned = dither(uvec2(small), f.number + 11u);
    float weights = 1.0;
    if (spare_near(f, small) != small) {
        // It has no ray in this frame. The next pixel's stands in where no others are found.
        weights = 1e-3;
        ivec2 next = min(spare_near(f, small), end - 1);
        came = texelFetch(textures[push.came], next, 0) * weights;
        lean = texelFetch(textures[push.lean], next, 0) * weights;
    }
    vec4 sum_came = came, sum_lean = lean;
    for (uint i = 0u; i < 12u; i++) {
        ivec2 p = spare_near(f, small + ivec2(round(disc(i, 12u, turned) * radius)));
        if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, end))) continue;
        vec4 c = texelFetch(textures[push.came], p, 0);
        if (c.a <= 0.0) continue;
        vec4 there = f.inverse_matrix * vec4((vec2(p * 2) + 0.5) / f.size * 2.0 - 1.0, 1.0 / c.a, 1);
        float off = abs(dot(there.xyz / there.w - here, n)) / (wide * 0.006 + 0.01);
        float facing = dot(texelFetch(textures[f.normal], p * 2, 0).xyz, n);
        float w = exp(-off) * smoothstep(0.7, 0.95, facing);
        // Bits of ground between blades have nobody else to ask.
        if (is_soft(f, p * 2)) w = max(soft ? 0.0 : w, soft_joined(there.xyz / there.w - here, facing, wide) * (soft ? 1.0 : 0.3 * smoothstep(0.3, 0.7, facing)));
        else if (soft) w = 0.0;
        sum_came += c * w;
        sum_lean += texelFetch(textures[push.lean], p, 0) * w;
        weights += w;
    }
    vec3 now = sum_came.rgb / weights;
    vec3 now_lean = sum_lean.xyz / weights;
    // Once there is enough past to know better, a sudden flash is held back.
    if (count > 4.0) {
        float most = luminance(old_came.rgb) * 4.0 + 0.01, bright = luminance(now);
        if (bright > most) {
            float k = mix(1.0, most / bright, 0.8);
            now *= k;
            now_lean *= k;
        }
    }
    float change = abs(luminance(now) - luminance(old_came.rgb)) / max(max(luminance(now), luminance(old_came.rgb)), 1e-5);
    if (weights > 6.0 && change > 0.75) count *= 0.8;
    count = min(count, LONGEST - 1.0);
    float knows = count < 1.0 ? 1.0 : min(weights, 1.0), part = knows / (count + 1.0);
    imageStore(images[push.to_came], small, vec4(mix(old_came.rgb, now, part), far));
    imageStore(images[push.to_lean], small, vec4(mix(old_lean.xyz, now_lean, part), count + knows));
}
