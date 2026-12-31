// All light on a surface at once: the sun in even steps, sky and ground around it, lamps, and air in front.
#include "render/plain.glsl"
#include "render/plain_fog.glsl"
layout(location = 0) in vec4 place_glow;
layout(location = 1) in vec4 normal_smooth;
layout(location = 2) in vec4 color;
layout(location = 3) in vec3 lamps;
layout(location = 4) in vec3 in_shade;
layout(location = 5) in vec3 in_still;
layout(location = 6) in vec2 uv;
layout(location = 7) flat in uint image;
layout(location = 0) out vec4 seen;

float shadow(uint map, vec3 at) {
    return textureLod(sampler2DShadow(textures[map], samplers_shadow[SHADOW]), at, 0.0);
}

// Matches `spot` in paint_light.rs.
float mirrored(float cos_, float smooth_, float gloss) {
    float rough = (1.0 - smooth_) * (1.0 - smooth_), tight = 2.0 / max(rough * rough, 0.002);
    return pow(max(cos_, 1e-6), tight - 2.0) * tight * (0.04 / 8.0) * clamp((gloss - 0.02) * 20.0, 0.0, 1.0);
}

void main() {
    Lit l = push.lit;
    vec4 tone = color;
#ifdef PICTURED
    if (image != 0u) {
        vec4 p = texture(sampler2D(textures[nonuniformEXT(image)], samplers[PLAIN_REPEAT]), uv);
        tone.rgb *= p.rgb;
#ifdef CLEAR
        tone.a *= p.a;
#else
        if (p.a < 0.5) discard;
#endif
    }
#else
    if (image != 0u) {
        // One of the game's surfaces.
        vec3 much = texture(sampler2D(textures[nonuniformEXT(image)], samplers[SMOOTH_REPEAT]), uv).rgb * (255.0 / 128.0);
        tone.rgb *= much * much;
    }
#endif
    vec3 n = normalize(normal_smooth.xyz), to_eye = l.eye - place_glow.xyz;
    if (!gl_FrontFacing) n = -n;
    float far = length(to_eye), smooth_ = normal_smooth.w;
    vec3 v = to_eye / far;
    float faces = dot(n, l.sun), open = 0.0;
    if (faces > 0.0) {
        // Beyond the map nothing is in the shade.
        vec2 a = abs(in_shade.xy - 0.5), b = abs(in_still.xy - 0.5);
        open = max(b.x, b.y) < 0.498 ? shadow(l.still, in_still) : 1.0;
        if (max(a.x, a.y) < 0.498) open = min(open, shadow(l.shade, in_shade));
    }
    vec3 around = (mix(l.side, n.y > 0.0 ? l.up : l.down, abs(n.y)) + l.along_x * n.x + l.along_z * n.z) * mix(0.72, 1.0, open);
    vec3 light = l.sun_color * (max(faces, 0.0) * open) + around + lamps;
    if (l.bands > 0.0) {
        // As the eye counts: each step is so many times as bright as the next. Matches drawn.comp.
        float each = 4.5 / l.bands, own = luminance(light) + 1e-7;
        float y = log2(own / l.open) / each + 0.5, low = floor(y);
        light *= l.open * exp2((low + smoothstep(0.9, 1.0, y - low)) * each) / own;
    }
    vec3 c = tone.rgb * (light + place_glow.w);
    // What is smooth mirrors the sun as one spot, and the sky along its rim.
    float gloss = smooth_ * smooth_;
    float spot = max(dot(n, normalize(l.sun + v)), 0.0), rim = 1.0 - max(dot(n, v), 0.0);
    if (l.bands > 0.0) spot = smoothstep(0.35, 0.5, pow(spot, exp2(3.0 + 7.0 * smooth_))) * gloss * (0.03 + 0.5 * gloss);
    else spot = mirrored(spot, smooth_, gloss) * min(faces * 3.0, 1.0);
    c += l.sun_color * (spot * open);
    rim *= rim;
    c += l.up * (rim * rim * (0.05 + 0.35 * gloss));
#ifdef CLEAR
    float solid = clamp(tone.a + rim * rim * gloss, 0.0, 1.0);
    seen = vec4(plain_fog(l, c, place_glow.y, -v, far) * solid, solid);
#else
    seen = vec4(plain_fog(l, c, place_glow.y, -v, far), 1);
#endif
}
