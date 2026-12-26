#version 460
#include "render/flat.glsl"
#include "render/bsdf.glsl"
#include "render/fog.glsl"
layout(location = 0) in vec2 uv;
layout(location = 1) flat in uint number;
layout(location = 2) in vec3 light;
layout(location = 0) out vec4 result;

// The light that `finish.comp` turns into this colour of the screen: its steps backwards.
vec3 shown_as(vec3 c) {
    c = pow(clamp(c, 0.0, 0.985), vec3(1.0 / 2.2));
    const mat3 into = mat3(0.842479062, 0.0423282423, 0.0423756950, 0.0784335999, 0.878468636, 0.0784336, 0.0792237451, 0.0791661274, 0.879142973);
    const mat3 out_of = mat3(1.19687900, -0.0528968517, -0.0529716355, -0.0980208811, 1.15190312, -0.0980434501, -0.0990297440, -0.0989611768, 1.15107367);
    c = into * c;
    float grey = luminance(c);
    vec3 y = pow(max(grey + (c - grey) / 1.12, vec3(0)), vec3(1.0 / 1.18)), r = sqrt(y);
    // A guess, and then Newton's steps to where the curve has this height.
    vec3 x = clamp(((((6.9297 * r - 17.6014) * r + 17.7767) * r - 9.0446) * r + 2.9934) * r - 0.0971, vec3(0), vec3(1));
    for (int i = 0; i < 2; i++) {
        vec3 f = (((((15.5 * x - 40.14) * x + 31.96) * x - 6.868) * x + 0.4298) * x + 0.1191) * x - 0.00232;
        vec3 d = ((((93.0 * x - 200.7) * x + 127.84) * x - 20.604) * x + 0.8596) * x + 0.1191;
        x = clamp(x - (f - y) / max(d, vec3(0.05)), vec3(0), vec3(1));
    }
    return out_of * exp2(x * 16.5 - 12.47393);
}

vec3 to_light(vec3 c) { return mix(c / 12.92, pow(max((c + 0.055) / 1.055, vec3(0)), vec3(2.4)), step(vec3(0.04045), c)); }
vec3 to_screen(vec3 c) { return mix(c * 12.92, 1.055 * pow(max(c, vec3(0)), vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c)); }

void main() {
    Flat q = push.flats.at[number];
    Frame f = push.frame;
    vec2 wide = fwidth(uv);
    vec4 c;
    if ((q.how & LETTER) != 0u) {
        float d = look_level(q.image, SMOOTH_CLAMP, uv, 0.0).r;
        float blur = max(fwidth(d) * 0.7, 0.004);
        float inside = smoothstep(0.5 - blur, 0.5 + blur, d);
        float around = q.soft > 0.0 ? smoothstep(0.5 - q.soft - blur, 0.5 - q.soft + blur, d) * q.edge.a : 0.0;
        float a = max(inside, around);
        c = vec4(mix(q.edge.rgb, q.color.rgb, inside / max(a, 1e-4)), a * q.color.a);
    } else {
        vec2 size = vec2(textureSize(textures[nonuniformEXT(q.image)], 0)), at = uv;
        if ((q.how & SHARP) != 0u) {
            // Whole pixels stay square, and only their borders are mixed.
            vec2 p = uv * size, seam = floor(p + 0.5);
            at = (seam + clamp((p - seam) / max(wide * size, vec2(1e-5)), -0.5, 0.5)) / size;
        }
        c = textureGrad(sampler2D(textures[nonuniformEXT(q.image)], samplers[SMOOTH_CLAMP]), at, dFdx(uv), dFdy(uv));
        c = vec4(to_screen(c.rgb), c.a) * q.color;
    }
    if ((q.how & ON_SCREEN) == 0u) {
        // Hidden behind solid things. Those were drawn with fewer pixels, perhaps.
        float solid = texelFetch(textures[f.depth], ivec2(gl_FragCoord.xy / f.output_size * f.size), 0).r;
        float own = gl_FragCoord.z;
        if (f.flat_height > 0.0 ? own < solid - 1e-5 : own < solid * 0.995) discard;
    }
    if (c.a <= 0.002) discard;
    if ((q.how & ON_SCREEN) == 0u) {
        // Colours above 1 shine.
        float most = max(max(c.r, c.g), max(c.b, 1.0));
        vec4 clip = f.inverse_matrix * vec4((gl_FragCoord.xy / f.output_size - f.jitter / f.size) * 2.0 - 1.0, gl_FragCoord.z, 1);
        vec3 at = clip.xyz / clip.w;
        if ((q.how & LIT) != 0u) {
            vec3 lamps = vec3(0);
            uvec2 near = lamps_near(f, at);
            for (uint i = 0u; i < near.y; i++) {
                vec3 l;
                float far;
                Light lamp = f.lights.at[f.cells.list.at[near.x + i]];
                // A lamp often lies in the same plane as the picture that it shines on.
                lamp.size = max(lamp.size, 0.4);
                lamps += lamp_at(lamp, at, l, far) * (0.6 / PI);
            }
            c.rgb = to_light(c.rgb / most) * most * most * (light + lamps);
        } else {
            c.rgb = shown_as(to_light(c.rgb / most)) * most * most / exposed(f.meter.light, f.exposure);
        }
        // Pictures stand in the fog, but words are there to be read.
        if (f.fog > 0.0 && f.flat_height <= 0.0 && (q.how & LETTER) == 0u) {
            vec2 where = gl_FragCoord.xy / f.output_size;
            vec3 to = at - f.eye;
            float far = length(to);
            c.rgb = fog_over(f, c.rgb, where, to / max(far, 1e-4), far, dither(uvec2(gl_FragCoord.xy), f.number));
        }
    }
    result = vec4(c.rgb * c.a, c.a);
}
