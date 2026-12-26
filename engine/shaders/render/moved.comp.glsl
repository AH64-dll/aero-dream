#version 460
// How fast things move on the screen, for motion blur: the fastest in each square of 32 pixels, and then the fastest
// of nine squares, since what comes from the next square reaches into this one.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint from; uint to; float longer; uint pad; } push;

const float LONGEST = 32.0;

void main() {
    Frame f = push.frame;
    ivec2 square = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(square, (ivec2(f.output_size) + 31) / 32))) return;
    vec2 fastest = vec2(0);
    float most = 0.0;
    if (push.from != 0u) {
        ivec2 end = textureSize(textures[push.from], 0) - 1;
        for (int i = 0; i < 9; i++) {
            vec2 v = texelFetch(textures[push.from], clamp(square + ivec2(i % 3, i / 3) - 1, ivec2(0), end), 0).xy;
            if (dot(v, v) > most) { most = dot(v, v); fastest = v; }
        }
    } else {
        vec2 narrow = f.size / f.output_size;
        ivec2 least = ivec2(floor(vec2(square * 32) * narrow)), end = min(ivec2(ceil(vec2(square * 32 + 32) * narrow)), ivec2(f.size));
        // Every second pixel each way, others in the next frame.
        for (int y = least.y + int(f.number & 1u); y < end.y; y += 2) {
            for (int x = least.x + int(f.number >> 1 & 1u); x < end.x; x += 2) {
                vec2 v = texelFetch(textures[f.motion], ivec2(x, y), 0).xy * f.output_size;
                if (dot(v, v) > most) { most = dot(v, v); fastest = v; }
            }
        }
        fastest *= push.longer;
        fastest *= min(1.0, LONGEST / max(length(fastest), 1e-3));
    }
    imageStore(images[push.to], square, vec4(fastest, 0, 0));
}
