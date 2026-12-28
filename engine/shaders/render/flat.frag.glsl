#version 460
#include "render/flat.glsl"
#include "render/bsdf.glsl"
#include "render/fog.glsl"
#include "render/shown.glsl"
#ifdef RAYS
#include "render/around.glsl"
#include "render/trace.glsl"
#endif
layout(location = 0) in vec2 uv;
layout(location = 1) flat in uint number;
layout(location = 2) in vec3 light;
layout(location = 0) out vec4 result;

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
    } else if ((q.how & PAINTED) != 0u) {
        // Panels have no smaller copies of themselves, so from afar several pixels are looked at for one.
        vec2 step = max(abs(dFdx(uv)), abs(dFdy(uv)));
        vec2 size = vec2(textureSize(textures[nonuniformEXT(q.image)], 0));
        int most = int(clamp(ceil(max(step.x * size.x, step.y * size.y) * 0.7), 1.0, 4.0));
        c = vec4(0);
        for (int y = 0; y < most; y++) for (int x = 0; x < most; x++) {
            vec2 off = (vec2(x, y) + 0.5) / float(most) - 0.5;
            c += look_level(q.image, SMOOTH_CLAMP, uv + off * step, 0.0);
        }
        c = vec4(c.rgb / max(c.a, 1e-4), c.a / float(most * most)) * q.color;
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
        // At the border of a solid thing, the rest of the pixel shows what is behind it.
        if (f.flat_height > 0.0 ? own < solid - 1e-5 : own < solid * 0.995) {
            // Some sky is mixed in already. It has to go rather than the thin border's own colour stay.
            float cover = texelFetch(textures[f.cover], ivec2(gl_FragCoord.xy), 0).r;
            c.a *= 1.0 - cover * cover * cover;
        }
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
                vec3 more = lamp_at(lamp, at, l, far) * (0.6 / PI);
#ifdef RAYS
                // What a sprite stands in or on doesn't shade it.
                if (f.rays != 0ul && luminance(more) > 1e-3) more *= gets_through(f, at + l * 0.05, l, max(far - 0.1, 0.0));
#endif
                lamps += more;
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
