#version 460
// Pictures that look drawn: light in a few even steps, and lines around things and along their edges.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; float bands; float line; vec3 ink; } push;

vec3 where_is(Frame f, ivec2 pixel, float depth) {
    vec4 clip = f.inverse_matrix * vec4((vec2(pixel) + 0.5) / f.size * 2.0 - 1.0, max(depth, 1e-7), 1);
    return clip.xyz / clip.w;
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy), end = ivec2(f.size) - 1;
    if (any(greaterThan(pixel, end))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 seen = imageLoad(images[push.to], pixel);
    vec3 c = seen.rgb;
    vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz, at = where_is(f, pixel, depth);
    if (push.bands > 0.0 && depth > 0.0) {
        vec3 color = texelFetch(textures[f.color], pixel, 0).rgb, glow = texelFetch(textures[f.glow], pixel, 0).rgb;
        color *= color;
        // The light on it, apart from its own colour, against that on open ground. Exposure must not count: it follows
        // the picture, and the picture would follow it.
        float light = max(luminance(c - glow), 0.0) / max(luminance(color), 0.02) + 1e-7;
        vec3 above = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(vec3(0, 1, 0)), 5.0).rgb;
        float open = luminance(f.sun_color) * smoothstep(-0.05, 0.02, f.sun.y) * max(f.sun.y, 0.1) / PI + luminance(above) * f.sky_light + 1e-6;
        // As the eye counts: each step is so many times as bright as the next.
        float each = 4.5 / push.bands, y = log2(light / open) / each + 0.5, low = floor(y);
        float drawn = (low + smoothstep(0.94, 1.0, y - low)) * each;
        c = glow + max(c - glow, vec3(0)) * (open * exp2(drawn) / light);
    }
    if (push.line > 0.0) {
        float wide = push.line * f.size.y / 1000.0, share = min(wide, 1.0);
        float reach = max(wide * 0.5, 0.5), most = 0.0;
        float far = f.flat_height > 0.0 ? f.flat_height : distance(at, f.eye);
        for (int i = 0; i < 8; i++) {
            float turn = float(i) * 0.785398;
            ivec2 p = clamp(pixel + ivec2(round(vec2(cos(turn), sin(turn)) * (reach + 0.5))), ivec2(0), end);
            float other = texelFetch(textures[f.depth], p, 0).r;
            if (depth <= 0.0) {
                // The line around what stands before the sky is on the thing itself.
                continue;
            }
            // Whatever is behind the plane of this surface has a border here.
            vec3 there = where_is(f, p, other);
            float off = dot(at - there, n), edge = other <= 0.0 ? 1.0 : smoothstep(0.02, 0.04, off / far) * step(other, depth * 1.0001);
            if (other > 0.0) {
                vec3 m = texelFetch(textures[f.normal], p, 0).xyz;
                edge = max(edge, smoothstep(0.75, 0.5, dot(n, m)) * step(abs(distance(at, there)), far * 0.05));
            }
            most = max(most, edge);
        }
        c = mix(c, push.ink / max(exposed(f.meter.light, f.exposure), 1e-6), most * share);
    }
    imageStore(images[push.to], pixel, vec4(min(c, vec3(6e4)), seen.a));
}
