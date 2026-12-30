#version 460
#include "render/flat.glsl"
#include "render/bsdf.glsl"
#include "render/shown.glsl"
// The same pictures as in flat.frag.glsl.
layout(location = 0) in vec2 uv;
layout(location = 1) flat in uint image;
layout(location = 2) flat in vec4 color;
layout(location = 5) flat in uint how;
layout(location = 0) out vec4 result;

void main() {
    vec2 size = vec2(textureSize(textures[nonuniformEXT(image)], 0)), at = uv;
    if ((how & SHARP) != 0u) {
        vec2 p = uv * size, seam = floor(p + 0.5);
        at = (seam + clamp((p - seam) / max(fwidth(uv) * size, vec2(1e-5)), -0.5, 0.5)) / size;
    }
    vec4 c = textureGrad(sampler2D(textures[nonuniformEXT(image)], samplers[SMOOTH_CLAMP]), at, dFdx(uv), dFdy(uv));
    c = vec4(to_screen(c.rgb), c.a) * color;
    result = vec4(c.rgb * c.a, c.a);
}
