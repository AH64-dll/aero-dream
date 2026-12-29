// Leaves holes where a material has them. Thin things let some pixels through, others in each frame.
#include "render/frame.glsl"
layout(push_constant, scalar) uniform Push { Frame frame; uint64_t list; uint view; } push;
#ifndef ONLY_DEPTH
#ifdef MESH_SHADER
layout(location = 0) perprimitiveEXT flat in uvec2 owner;
#else
layout(location = 0) flat in uvec2 owner;
#endif
layout(location = 0) out uvec2 result;
#endif
#ifdef MESH_SHADER
layout(location = 1) perprimitiveEXT flat in uint material;
#else
layout(location = 1) flat in uint material;
#endif
layout(location = 2) in vec3 uv_alpha;

// Shadows of leaves lie many upon each other, and are never looked at closely.
#ifdef ONLY_DEPTH
#define HOW PLAIN_REPEAT
#else
#define HOW SMOOTH_REPEAT
#endif

void main() {
    Material m = push.frame.materials.at[material];
    float alpha = m.color.a * uv_alpha.z;
    bool is_glass = is_sieve(push.frame, m);
    // What is rough shows less of what is behind it. The light that it keeps back makes a faint shadow.
#ifdef ONLY_DEPTH
    if (is_glass) alpha *= 0.2;
#else
    if (is_glass) alpha *= mix(0.3, 0.75, clamp(m.roughness * 1.5, 0.0, 1.0));
#endif
    if (m.image != 0u) alpha *= texture(sampler2D(textures[nonuniformEXT(m.image)], samplers[HOW]), uv_alpha.xy * m.repeat).a;
    if (((m.flags >> 8u) & 255u) == FALLING) alpha *= falling(uv_alpha.xy, push.frame.leaf_time).x;
    if (((m.flags >> 8u) & 255u) == LIGHT_NET) alpha *= light_net(uv_alpha.xy, push.frame.leaf_time);
    float least = (m.flags & THIN) != 0u || is_glass ? dither(uvec2(gl_FragCoord.xy), push.frame.number) : m.cutoff;
    if (alpha <= least) discard;
#ifndef ONLY_DEPTH
    result = owner;
#endif
}
