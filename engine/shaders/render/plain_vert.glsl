// Corners that the processor has turned already.
#include "render/plain.glsl"
layout(location = 0) out vec4 place_glow;
layout(location = 1) out vec4 normal_smooth;
layout(location = 2) out vec4 color;
layout(location = 3) out vec3 lamps;
layout(location = 4) out vec3 in_shade;
layout(location = 5) out vec3 in_still;
#ifdef PICTURED
layout(location = 6) out vec2 uv;
layout(location = 7) flat out uint image;
#endif

void main() {
    Corner c = push.corners.at[gl_VertexIndex];
    Lit l = push.lit;
    gl_Position = c.clip;
    vec2 xy = unpackSnorm2x16(c.normal_xy);
    vec3 n = vec3(xy, unpackSnorm2x16(c.normal_z_glow).x);
    vec4 tone = unpackUnorm4x8(c.tone), lamp = unpackUnorm4x8(c.lamp);
    place_glow = vec4(c.at, float(c.normal_z_glow >> 16) / 256.0);
    normal_smooth = vec4(n, lamp.a);
    color = vec4(tone.rgb * tone.rgb, tone.a);
    lamps = lamp.rgb * lamp.rgb * LAMP_MOST;
    vec4 off = vec4(c.at + n * l.shade_off, 1);
    in_shade = vec3(dot(l.shade_x, off), dot(l.shade_y, off), dot(l.shade_z, off));
    in_still = vec3(dot(l.still_x, off), dot(l.still_y, off), dot(l.still_z, off));
#ifdef PICTURED
    uv = c.uv;
    image = c.image;
#endif
}
