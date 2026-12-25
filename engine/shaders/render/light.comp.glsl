#version 460
// All light that reaches the eye from each pixel's surface.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; } push;

vec3 sky_from(vec3 way, float level) {
    Frame f = push.frame;
    return textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(way), level).rgb;
}

// Light that a surface sends to the eye for light from `to_light`: matt and mirrored parts.
vec3 surface(vec3 n, vec3 v, vec3 l, vec3 matt, vec3 shine, float rough) {
    float nl = clamp(dot(n, l), 0.0, 1.0), nv = max(dot(n, v), 1e-3);
    if (nl <= 0.0) return vec3(0);
    vec3 h = normalize(v + l);
    float nh = clamp(dot(n, h), 0.0, 1.0), lh = clamp(dot(l, h), 0.0, 1.0);
    float a = rough * rough, a2 = a * a;
    float d = a2 / (PI * pow((nh * a2 - nh) * nh + 1.0, 2.0));
    float g = 0.5 / max(nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2), 1e-5);
    vec3 fresnel = shine + (1.0 - shine) * pow(1.0 - lh, 5.0);
    return (matt / PI * (1.0 - fresnel) + fresnel * d * g) * nl;
}

// Each cascade has a quarter of the shadow image.
vec2 quarter(vec2 uv, uint i) {
    return (clamp(uv, vec2(0.0005), vec2(0.9995)) + vec2(i & 1u, i >> 1)) * 0.5;
}

float sun_shadow(vec3 at, vec3 normal, uvec2 pixel) {
    Frame f = push.frame;
    float turned = dither(pixel, f.number);
    for (uint i = 0u; i < 4u; i++) {
        vec4 cascade = f.cascades[i];
        // Lifts the point off its own surface by about a texel.
        vec3 lifted = at + normal * cascade.y * (1.0 + 1.5 * (1.0 - abs(dot(normal, f.sun))));
        vec4 clip = f.views.at[i + 1u].matrix * vec4(lifted, 1);
        vec3 p = vec3(clip.xy * 0.5 + 0.5, clip.z);
        float border = 0.01 + 0.03 * turned;
        if (any(lessThan(p, vec3(border, border, 0))) || any(greaterThan(p, vec3(1.0 - border, 1.0 - border, 1)))) continue;
        float texel = 1.0 / 2048.0;
        // Finds how far away the things are that cast the shadow. Far ones make it softer.
        float sum = 0.0, count = 0.0;
        // Metres per unit of depth: the matrix covers 2 * reach.
        float deep = 1.0 / length(vec3(f.views.at[i + 1u].matrix[0].z, f.views.at[i + 1u].matrix[1].z, f.views.at[i + 1u].matrix[2].z));
        float search = clamp(f.sun_size * 12.0 / cascade.x, texel * 2.0, 0.02);
        for (uint j = 0u; j < 8u; j++) {
            float d = look_level(f.shadows, SHARP_CLAMP, quarter(p.xy + disc(j, 8u, turned) * search, i), 0.0).r;
            if (d > p.z) { sum += d; count += 1.0; }
        }
        if (count == 0.0) return 1.0;
        float gap = max(sum / count - p.z, 0.0) * deep;
        float soft = clamp(gap * f.sun_size * 2.0 / cascade.x, texel * 1.2, 0.03);
        float lit = 0.0;
        for (uint j = 0u; j < 12u; j++) {
            vec2 uv = quarter(p.xy + disc(j, 12u, turned) * soft, i);
            lit += textureLod(sampler2DShadow(textures[f.shadows], samplers_shadow[SHADOW]), vec3(uv, p.z), 0.0);
        }
        return lit / 12.0;
    }
    return 1.0;
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 clip = f.inverse_matrix * vec4(ndc, max(depth, 1e-7), 1);
    vec3 at = clip.xyz / clip.w;
    vec3 v = normalize(f.eye - at);
    if (f.flat_height > 0.0) {
        vec4 behind = f.inverse_matrix * vec4(ndc, max(depth, 1e-7) + 0.1, 1);
        v = normalize(behind.xyz / behind.w - at);
    }
    vec3 result;
    if (depth <= 0.0) {
        result = sky_from(-v, 0.0);
        float toward = dot(-v, f.sun);
        float edge = cos(max(f.sun_size, 0.004));
        result += f.sun_color * 12.0 * smoothstep(edge - 0.000004, edge + 0.000008, toward) * smoothstep(-0.01, 0.02, f.sun.y) * (1.0 - f.clouds);
    } else {
        vec4 color = texelFetch(textures[f.color], pixel, 0);
        vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
        vec4 glow = texelFetch(textures[f.glow], pixel, 0);
        vec3 n = normal_rough.xyz;
        float rough = normal_rough.w, metal = color.a;
        vec3 matt = color.rgb * (1.0 - metal), shine = mix(vec3(0.04), color.rgb, metal);
        float open = texelFetch(textures[f.dark], pixel, 0).r;
        result = glow.rgb;

        if (dot(n, f.sun) > 0.0 && f.sun.y > -0.05) {
            float lit = sun_shadow(at, n, uvec2(pixel));
            result += lit * surface(n, v, f.sun, matt, shine, rough) * f.sun_color * smoothstep(-0.05, 0.02, f.sun.y);
        }
        for (uint i = 0u; i < f.light_count; i++) {
            Light light = f.lights.at[i];
            vec3 to = light.position - at;
            float far2 = dot(to, to);
            if (far2 > light.reach * light.reach) continue;
            vec3 l = to / sqrt(max(far2, 1e-6));
            float part = far2 / (light.reach * light.reach);
            float fades = pow(clamp(1.0 - part * part, 0.0, 1.0), 2.0) / max(far2, light.size * light.size + 1e-4);
            if (light.cone > -1.0) fades *= smoothstep(light.cone, mix(light.cone, 1.0, 0.15), dot(-l, light.forward));
            if (fades > 0.0) result += surface(n, v, l, matt, shine, rough) * light.color * fades;
        }
        // Light from the whole sky, as far as it is open.
        vec3 around = sky_from(n, 5.0) * 0.6 + sky_from(normalize(n + vec3(0, 0.6, 0)), 5.0) * 0.4;
        // Bright surfaces send light into their own corners.
        vec3 albedo = matt + shine * 0.4;
        vec3 opened = max(vec3(open), ((open * (2.0404 * albedo - 0.3324) + (-4.7951 * albedo + 0.6417)) * open + (2.7552 * albedo + 0.6903)) * open);
        result += matt * around * opened * f.sky_light;
        float nv = max(dot(n, v), 1e-3);
        vec3 r = reflect(-v, n);
        vec4 e = rough * vec4(-1, -0.0275, -0.572, 0.022) + vec4(1, 0.0425, 1.04, -0.04);
        float e4 = min(e.x * e.x, exp2(-9.28 * nv)) * e.x + e.y;
        vec2 env = vec2(-1.04, 1.04) * e4 + e.zw;
        float shine_open = clamp(pow(nv + open, exp2(-16.0 * rough - 1.0)) - 1.0 + open, 0.0, 1.0);
        result += (shine * env.x + env.y) * sky_from(r, rough * 6.0) * shine_open * f.sky_light;
        if (f.fog > 0.0) {
            float seen = exp(-distance(at, f.eye) * f.fog);
            result = mix(f.fog_color * luminance(sky_from(vec3(0, 1, 0), 5.0)) * 1.5, result, seen);
        }
    }
    imageStore(images[push.to], pixel, vec4(min(result, vec3(6e4)), 1));
}
