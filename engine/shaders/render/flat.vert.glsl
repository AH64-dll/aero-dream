#version 460
#include "render/flat.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#ifdef RAYS
#include "render/trace.glsl"
#endif
layout(location = 0) out vec2 out_uv;
layout(location = 1) flat out uint out_number;
layout(location = 2) out vec3 out_light;    // of the sun and the sky, on a lit picture

vec3 light_at(vec3 p) {
    Frame f = push.frame;
    vec3 to_eye = normalize(f.eye - p);
    // Pictures have no shape of their own, so light from any side counts nearly the same.
    vec3 light = f.sun_color * (0.6 / PI * smoothstep(-0.05, 0.02, f.sun.y));
#ifdef RAYS
    if (f.sun.y > -0.05 && f.rays != 0ul) light *= gets_through(f, p, f.sun, 1000.0);
#endif
    Around known = around(f, p, to_eye, to_eye, false, 0.5);
    if (known.known > 0.0) return light + arrives(known.r, known.g, known.b, to_eye);
    vec3 up = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(vec3(0, 1, 0)), 5.0).rgb;
    vec3 side = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(to_eye), 5.0).rgb;
    return light + (up + side) * 0.5 * f.sky_light;
}

void main() {
    Flat q = push.flats.at[gl_InstanceIndex];
    uint i = uint(gl_VertexIndex);
    vec2 at = vec2(i == 1u || i == 2u || i == 4u ? 1.0 : 0.0, i == 2u || i == 4u || i == 5u ? 1.0 : 0.0);
    vec3 p = q.corner + q.across * at.x + q.down * at.y;
    out_uv = mix(q.uv.xy, q.uv.zw, at);
    out_number = uint(gl_InstanceIndex);
    // Corners often lie in the ground or in a wall.
    out_light = (q.how & LIT) != 0u ? light_at(q.corner + q.across * mix(0.2, 0.8, at.x) + q.down * mix(0.2, 0.8, at.y)) : vec3(0);
    gl_Position = (q.how & ON_SCREEN) != 0u ? vec4(p.xy * 2.0 - 1.0, 1, 1) : push.frame.steady * vec4(p, 1);
}
