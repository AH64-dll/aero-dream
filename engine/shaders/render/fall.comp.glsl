#version 460
// Rain and snow in the air, on the finished picture. A few shells around the eye each show the drops that cross them.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/air_noise.glsl"
#include "render/weather.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; } push;

const uint SHELLS = 6u;

// Light in the open air there, from all sides and lamps.
vec3 air_light(Frame f, vec3 at, float turned) {
    vec3 light = sky_look(f, vec3(0, 1, 0), 6.0).rgb * f.sky_light + f.sun_color * 0.02;
    uvec2 near = lamps_near(f, at);
    for (uint i = 0u; i < min(near.y, 12u); i++) {
        vec3 l;
        float far;
        light += lamp_at(f.lights.at[f.cells.list.at[near.x + i]], at, l, far) / (2.0 * PI);
    }
    return light;
}

void main() {
    Frame f = push.frame;
    Weather w = Weather(f.weather);
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    vec2 uv = (vec2(pixel) + 0.5) / f.output_size;
    float depth = texelFetch(textures[f.depth], min(ivec2(uv * f.size), ivec2(f.size) - 1), 0).r;
    vec4 clip = f.inverse_matrix * vec4(uv * 2.0 - 1.0, max(depth, 1e-6), 1);
    vec3 way = clip.xyz / clip.w - f.eye;
    float reach = length(way), turned = dither(uvec2(pixel), f.number);
    way /= reach;
    if (depth <= 0.0) reach = 1e5;
    // Metres that a pixel covers a metre away.
    vec4 next = f.inverse_matrix * vec4(uv * 2.0 - 1.0 + vec2(0, 2.0 / f.output_size.y), max(depth, 1e-6), 1);
    float pixel_wide = length(normalize(next.xyz / next.w - f.eye) - way);

    bool is_snow = w.snow > w.rain;
    float amount = max(w.rain, w.snow), speed = length(w.fall);
    vec3 down = w.fall / speed, a, b;
    sides(down, a, b);
    // Across the way that a drop falls, only what is beside the look matters, unless one looks along it.
    vec2 ahead = vec2(dot(way, a), dot(way, b));
    float along = dot(way, down);
    ahead = length(ahead) > 1e-3 ? normalize(ahead) : vec2(1, 0);
    vec3 seen = imageLoad(images[push.to], pixel).rgb, light = vec3(-1);

    // Far away it is a veil.
    float veil = (1.0 - exp(-min(reach, 400.0) * amount * (is_snow ? 0.005 : 0.0025)));
    if (veil > 0.002) {
        // Not under roofs, but over things that stand on the ground.
        float open = 0.0;
        for (int i = 0; i < 4; i++) open += 0.25 * exposed_at(w, f.eye, f.eye + way * min(reach, 30.0) * (0.2 + 0.25 * float(i)) + vec3(0, 1.5, 0), 0.0, 0.0, 0.0);
        veil *= open;
        vec3 grey = sky_look(f, normalize(vec3(way.x, max(way.y, 0.05) + 0.05, way.z)), 5.0).rgb * f.sky_light;
        seen = mix(seen, grey, veil * 0.8);
    }
    for (uint i = SHELLS; i-- > 0u;) {
        float far = 0.9 * pow(1.85, float(i));
        if (far > reach) continue;
        vec3 at = f.eye + way * far;
        float cell = far * (is_snow ? 0.045 : 0.02) + 0.01, tall = is_snow ? cell : max(cell * 16.0, 0.4);
        vec2 q = vec2(dot(at, a), dot(at, b));
        float drop_down = dot(at, down) - f.time * speed;
        if (is_snow) q += vec2(sin(f.time * 0.9 + at.y * 1.7 + float(i)), cos(f.time * 0.7 + at.y * 1.3)) * 0.05;
        ivec2 place = ivec2(floor(q / cell));
        float phase = bits(ivec3(place, int(i)), 31u), run = drop_down / tall + phase;
        ivec3 which = ivec3(place, int(floor(run)) * 8 + int(i));
        if (bits(which, 32u) > amount) continue;
        vec2 off = q - (vec2(place) + 0.25 + 0.5 * vec2(bits(which, 33u), bits(which, 34u))) * cell;
        float aside = dot(off, vec2(-ahead.y, ahead.x)), deep = dot(off, ahead) * along;
        float size = is_snow ? 0.0025 + 0.003 * bits(which, 35u) : 0.0011;
        // Thinner than a pixel, it is a paler pixel.
        float wide = max(size, pixel_wide * far * 0.75);
        float beside = sqrt(aside * aside + deep * deep);
        float height = (fract(run) - 0.5) * tall;
        float part;
        if (is_snow) {
            height -= (bits(which, 36u) - 0.5) * tall * 0.5;
            part = 1.0 - smoothstep(0.4 * wide, 1.4 * wide, sqrt(beside * beside + height * height));
            part *= min(size * size / (wide * wide) * 2.0, 1.0) * 0.9;
        } else {
            float length_ = speed * 0.018;
            part = (1.0 - smoothstep(0.3 * wide, 1.3 * wide, beside)) * (1.0 - smoothstep(0.25, 0.5, abs(height) / length_));
            part *= min(size / wide, 1.0) * 0.35;
        }
        if (part < 0.004 || exposed_at(w, f.eye, at, 0.0, 0.0, 0.0) <= 0.0) continue;
        if (light.x < 0.0) light = air_light(f, at, turned);
        // A drop shows the whole sky, small.
        seen = mix(seen, light * (is_snow ? 0.9 : 1.15), part);
    }
    imageStore(images[push.to], pixel, vec4(seen, 1));
}
