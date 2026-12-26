#include "render/picked.glsl"
// Which pixels follow what they mirror.
const float MIRROR_SHARED = 0.15;   // rougher ones share a ray among 4 pixels

// Whether a pixel shares its ray: where the mirrored picture is blurred, and where so little of it is seen that nobody
// misses its finest lines.
bool mirror_shared(Frame f, ivec2 pixel, float rough, float facing) {
    if (rough > MIRROR_SHARED) return true;
    vec4 color = texelFetch(textures[f.color], pixel, 0);
    float shine = mix(0.04, luminance(color.rgb * color.rgb), color.a);
    return shine + (1.0 - shine) * pow(1.0 - clamp(facing, 0.0, 1.0), 5.0) < 0.08;
}
