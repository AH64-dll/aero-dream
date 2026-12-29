#version 460
// Light that clear air scatters towards us, for every direction, in one small image. clouds.comp puts clouds in front.
#include "render/frame.glsl"
#include "render/sky_air.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uvec2 size; uint none; vec3 tint; } push;

void main() {
    Frame f = push.frame;
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    vec3 way = sky_direction((vec2(p) + 0.5) / vec2(push.size));
    vec3 from = vec3(0, GROUND + 200.0, 0);
    vec3 look = way;
    // Below the horizon it is the ground's light, which fills shadows from below.
    bool below = way.y < 0.0;
    if (below) look = normalize(vec3(way.x, 0.002, way.z));
    float far = leaves(from, look, TOP);
    float angle = dot(look, f.sun);
    float rayleigh = 3.0 / (16.0 * PI) * (1.0 + angle * angle);
    const float g = 0.8;
    float mie = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + angle * angle) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * angle, 1.5));
    vec3 sum = vec3(0), sky = vec3(0);
    float last = 0.0;
    const int STEPS = 24;
    for (int i = 0; i < STEPS; i++) {
        float next = far * pow(float(i + 1) / float(STEPS), 2.0);
        float mid = (last + next) * 0.5, wide = next - last;
        last = next;
        vec3 at = from + look * mid;
        vec3 dense = thickness(length(at) - GROUND);
        vec3 through = lost(sum + dense * wide * 0.5);
        sum += dense * wide;
        vec3 sun = to_sun(at, f.sun);
        // Light that was scattered more than once comes from everywhere, and what is lost on its way is made up for by more
        // of it: so the horizon is pale, not brown.
        vec3 again = pow(through, vec3(0.35)) * mix(vec3(1), pow(sun, vec3(0.3)), 0.6) * (RAYLEIGH * dense.x + MIE * dense.y) * 0.033 * smoothstep(-0.15, 0.25, f.sun.y);
        sky += wide * (through * sun * (RAYLEIGH * dense.x * rayleigh + MIE * dense.y * mie) + again);
    }
    // The tint goes where the air is dark and blue: the horizon keeps some of its white.
    vec3 color = sky * f.sun_above * push.tint;
    // Night isn't black.
    color += vec3(0.0006, 0.0009, 0.0018) * 40.0;
    if (below) {
        vec3 ground = vec3(0.16, 0.15, 0.13);
        vec3 sun = to_sun(from, f.sun) * f.sun_above * max(f.sun.y, 0.0);
        vec3 lit = ground / PI * sun + color * ground;
        // Ground that is far away lies behind so much air that one sees the air.
        color = mix(color, lit, smoothstep(0.06, 0.55, -way.y));
    }
    imageStore(images[push.to], ivec2(p), vec4(min(color * SKY_SHINE, vec3(6e4)), 1));
}
