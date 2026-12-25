// Leaves holes where a material has them. Thin things let some pixels through, others in each frame.
#include "render/frame.glsl"
layout(push_constant, scalar) uniform Push { Frame frame; uint64_t list; uint view; } push;
#ifndef ONLY_DEPTH
layout(location = 0) perprimitiveEXT flat in uvec2 owner;
layout(location = 0) out uvec2 result;
#endif
layout(location = 1) perprimitiveEXT flat in uint material;
layout(location = 2) in vec3 uv_alpha;

void main() {
    Material m = push.frame.materials.at[material];
    float alpha = m.color.a * uv_alpha.z;
    if (m.image != 0u) alpha *= texture(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), uv_alpha.xy * m.repeat).a;
    float least = (m.flags & THIN) != 0u ? dither(uvec2(gl_FragCoord.xy), push.frame.number) : m.cutoff;
    if (alpha <= least) discard;
#ifndef ONLY_DEPTH
    result = owner;
#endif
}
