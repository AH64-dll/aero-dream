#version 460
#include "render/trail.glsl"
#include "render/fog.glsl"
#include "render/shown.glsl"
layout(location = 0) in vec3 at;
layout(location = 0) out vec4 result;

void main() {
    Frame f = push.frame;
    float solid = texelFetch(textures[f.depth], ivec2(gl_FragCoord.xy / f.output_size * f.size), 0).r;
    float own = gl_FragCoord.z;
    if (f.flat_height > 0.0 ? own < solid - 1e-5 : own < solid * 0.995) discard;
    float left = clamp(1.0 - at.y, 0.0, 1.0), border = min(at.x, 1.0 - at.x) * 2.0;
    float a = push.color.a * at.z * left * sqrt(left) * smoothstep(0.0, 0.7, border);
    if (a <= 0.002) discard;
    // Colours above 1 shine, and most of all where it is fresh.
    vec3 c = push.color.rgb;
    float most = max(max(c.r, c.g), max(c.b, 1.0));
    c = shown_as(to_light(c / most)) * mix(1.0, most * most, left * left) / exposed(f.meter.light, f.exposure);
    if (f.fog > 0.0 && f.flat_height <= 0.0) {
        vec4 clip = f.inverse_matrix * vec4((gl_FragCoord.xy / f.output_size - f.jitter / f.size) * 2.0 - 1.0, own, 1);
        vec3 to = clip.xyz / clip.w - f.eye;
        float far = length(to);
        c = fog_over(f, c, gl_FragCoord.xy / f.output_size, to / max(far, 1e-4), far, dither(uvec2(gl_FragCoord.xy), f.number));
    }
    result = vec4(c * a, a);
}
