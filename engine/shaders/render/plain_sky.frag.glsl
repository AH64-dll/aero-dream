#version 460
// The sky behind everything: a small map of it, and the sun itself.
#include "render/plain.glsl"
#include "render/plain_fog.glsl"
layout(location = 0) in vec3 way;
layout(location = 0) out vec4 seen;
void main() {
    Frame f = push.frame;
    Lit l = push.lit;
    vec3 d = normalize(way);
    vec4 sky = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_inside(sky_uv(d), 256.0), 0.0);
    vec3 c = sky.rgb * f.sky_light + sun_look(f, d, sky.a);
    // Low down one looks through all the fog there is.
    if (l.fog > 0.0) c = plain_fog(l, c, l.eye.y + max(d.y, 0.0) * 4000.0, d, 4000.0);
    seen = vec4(c, 1);
}
