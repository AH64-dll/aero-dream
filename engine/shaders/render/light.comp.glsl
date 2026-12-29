#version 460
// All light that reaches the eye from each pixel's surface.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/air.glsl"
#include "render/fog.glsl"
#include "render/night.glsl"
#include "render/water.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; } push;

// How much sunlight gets through the smoke on its way to a point.
float through_smoke(vec3 at, uvec2 pixel) {
    Frame f = push.frame;
    float sum = 0.0;
    for (uint n = 0u; n < f.air_count; n++) {
        Air a = Airs(f.airs).at[n];
        float near, far;
        if (!air_hit(a, at, f.sun, near, far)) continue;
        float gap = (far - near) / 12.0, first = dither(pixel, f.number);
        for (int i = 0; i < 12; i++) sum += air_thick(air_at(a, at + f.sun * (near + gap * (float(i) + first)))) * gap;
    }
    return exp(-sum);
}

vec3 sky_from(vec3 way, float level) {
    Frame f = push.frame;
    return sky_look(f, way, level).rgb;
}

#ifndef RAYS
// Each cascade has a quarter of the shadow image, and uses more of it the larger the picture is.
vec2 quarter(vec2 uv, uint i) {
    return (clamp(uv, vec2(0.001), vec2(0.999)) * push.frame.cascades[i].z + vec2(i & 1u, i >> 1)) * 0.5;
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
        float texel = cascade.y / cascade.x;
#ifdef SIMPLE
        float some = 0.0;
        for (uint j = 0u; j < 4u; j++) {
            vec2 uv = quarter(p.xy + disc(j, 4u, turned) * texel * 1.6, i);
            some += textureLod(sampler2DShadow(textures[f.shadows], samplers_shadow[SHADOW]), vec3(uv, p.z), 0.0);
        }
        return some * 0.25;
#else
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
#endif
    }
    return 1.0;
}
#endif

#ifndef RAYS
// How much of the sun comes out on the far side of a waxy thing: what is nearer to the sun tells how thick it is.
float sun_through(vec3 at, vec3 normal, uvec2 pixel, float waxy) {
    Frame f = push.frame;
    float turned = dither(pixel, f.number);
    for (uint i = 0u; i < 4u; i++) {
        vec4 cascade = f.cascades[i];
        vec4 clip = f.views.at[i + 1u].matrix * vec4(at - normal * cascade.y, 1);
        vec3 p = vec3(clip.xy * 0.5 + 0.5, clip.z);
        if (any(lessThan(p, vec3(0.03, 0.03, 0))) || any(greaterThan(p, vec3(0.97, 0.97, 1)))) continue;
        float deep = 1.0 / length(vec3(f.views.at[i + 1u].matrix[0].z, f.views.at[i + 1u].matrix[1].z, f.views.at[i + 1u].matrix[2].z));
        float sum = 0.0;
        for (uint j = 0u; j < 8u; j++) {
            float d = look_level(f.shadows, SHARP_CLAMP, quarter(p.xy + disc(j, 8u, turned) * 1.5 * cascade.y / cascade.x, i), 0.0).r;
            sum += wanders(max((d - p.z) * deep - cascade.y * 2.0, 0.0), waxy);
        }
        return sum / 8.0;
    }
    return 0.0;
}
#endif

#ifdef RAYS
// How much of the sun a pixel sees. Where that is only a part, few rays have told so, and neighbours on the same
// surface know more. Sharp borders of shadows stay sharp.
float sun_seen(Frame f, ivec2 pixel, vec3 n, float depth) {
    float own = texelFetch(textures[f.sun_seen], pixel, 0).r;
    if (own <= 0.004 || own >= 0.996) {
        bool is_soft = false;
        for (int i = 0; i < 4; i++) {
            float off = abs(texelFetch(textures[f.sun_seen], clamp(pixel + ivec2(i < 2 ? i * 4 - 2 : 0, i < 2 ? 0 : i * 4 - 10), ivec2(0), ivec2(f.size) - 1), 0).r - own);
            is_soft = is_soft || (off > 0.004 && off < 0.4);
        }
        if (!is_soft) return own;
    }
    const ivec2 around[12] = ivec2[12](ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1), ivec2(1, 1), ivec2(-1, 1), ivec2(1, -1), ivec2(-1, -1),
        ivec2(2, 0), ivec2(-2, 0), ivec2(0, 2), ivec2(0, -2));
    float sum = own, weights = 1.0;
    for (int i = 0; i < 12; i++) {
        ivec2 p = clamp(pixel + around[i], ivec2(0), ivec2(f.size) - 1);
        float other = texelFetch(textures[f.depth], p, 0).r;
        if (abs(other - depth) > 0.02 * depth || dot(texelFetch(textures[f.normal], p, 0).xyz, n) < 0.95) continue;
        float w = i < 4 ? 0.8 : i < 8 ? 0.6 : 0.4;
        sum += texelFetch(textures[f.sun_seen], p, 0).r * w;
        weights += w;
    }
    return sum / weights;
}
#endif

#ifndef RAYS
// What is seen that way without rays: things stand on the ground all around, so low down there is lit land and no bright
// line of sky. That land is nearly grey, as nobody knows here whether it is grass, stone or a floor.
vec3 around(vec3 way, float level) {
    Frame f = push.frame;
    vec3 land = (sky_from(vec3(0, 1, 0), 6.0) * f.sky_light + f.sun_color * (max(f.sun.y, 0.0) / PI)) * vec3(0.135, 0.135, 0.12);
    return mix(land, sky_from(way, level) * f.sky_light, smoothstep(-0.04, 0.22, way.y));
}

// Light from the whole half of the world that a surface faces: half of a wall's comes from the ground. A normal plus the
// points of a ball gives ways that are as many as each counts.
vec3 sky_around(vec3 n) {
    vec3 sum = vec3(0), own = n * 1.02;
    for (int i = 0; i < 3; i++) {
        vec3 s = vec3(i == 0, i == 1, i == 2);
        sum += around(normalize(own + s), 6.0) + around(normalize(own - s), 6.0);
    }
    return sum / 6.0;
}

// How much of the sky a pixel sees past what is near it.
float dark_at(Frame f, ivec2 pixel) {
#ifdef SIMPLE
    // Half as large, and in a corner of its image if fewer pixels are drawn.
    vec2 size = vec2(textureSize(textures[f.dark], 0)), end = floor((f.size + 1.0) * 0.5) - 0.5;
    return look_level(f.dark, SMOOTH_CLAMP, min((vec2(pixel) + 0.5) * 0.5 + 0.25, end) / size, 0.0).r;
#else
    return texelFetch(textures[f.dark], pixel, 0).r;
#endif
}
#endif

// What a mirror sees: the sky as far as light arrives from there, and otherwise what is known of the surroundings.
vec3 under(vec3 sky, vec3 there, vec3 r) {
    float bright = luminance(there), whole = luminance(sky_from(r, 5.0)) * push.frame.sky_light;
    return mix(there, sky, clamp(bright / max(whole, 1e-5) * 1.5 - 0.5, 0.0, 1.0));
}

// Gathered light from the nearest pixels on the same surface that have it, for a matt surface and towards `r`.
bool gathered(Frame f, ivec2 pixel, vec3 at, vec3 n, vec3 r, out vec3 from_all, out vec3 mirror) {
    from_all = mirror = vec3(0);
#ifndef RAYS
    return false;
#else
    vec2 where = (vec2(pixel) + 0.5) * 0.5 - 0.25;
    ivec2 base = ivec2(floor(where)), end = (ivec2(f.size) + 1) / 2;
    vec2 share = where - vec2(base);
    float wide = f.flat_height > 0.0 ? f.flat_height : distance(at, f.eye), sum = 0.0;
    vec3 lean = vec3(0), normal = vec3(0);
    bool soft = is_soft(f, pixel);
    for (int i = 0; i < 4; i++) {
        ivec2 step = ivec2(i & 1, i >> 1), p = clamp(base + step, ivec2(0), end - 1);
        vec4 c = texelFetch(textures[f.gathered], p, 0);
        if (c.a <= 0.0) continue;
        vec4 there = f.inverse_matrix * vec4((vec2(p * 2) + 0.5) / f.size * 2.0 - 1.0, 1.0 / c.a, 1);
        vec3 other = texelFetch(textures[f.normal], p * 2, 0).xyz;
        vec2 w2 = mix(1.0 - share, share, vec2(step));
        float w = (w2.x * w2.y + 0.02) * exp(-abs(dot(there.xyz / there.w - at, n)) / (wide * 0.004 + 0.004)) * pow(max(dot(other, n), 0.0), 8.0) + 1e-6;
        if (soft) w = (w2.x * w2.y + 0.02) * (is_soft(f, p * 2) ? soft_joined(there.xyz / there.w - at, dot(other, n), wide) : 0.0) + 1e-6;
        from_all += c.rgb * w;
        lean += texelFetch(textures[f.gathered_lean], p, 0).xyz * w;
        normal += other * w;
        sum += w;
    }
    if (sum <= 0.0) return false;
    from_all /= sum;
    lean /= sum * max(luminance(from_all), 1e-6);
    normal /= sum;
    // Turned to this pixel's own normal, for what is smaller than two pixels.
    mirror = from_all * clamp(1.0 + 1.5 * dot(lean, r - normal), 0.05, 2.5);
    from_all *= clamp(1.0 + 1.5 * dot(lean, n - normal), 0.3, 2.0);
    return true;
#endif
}

// One of the things that make up a surface's looks, instead of all of it.
vec3 part_of(Frame f, ivec2 pixel, vec4 color, vec3 n, float rough, vec3 at, float nv, vec4 glow, float lit, vec3 by_sun, vec3 lamps, vec3 by_all, vec3 by_mirror) {
    switch (f.part) {
        case PART_COLOR: return color.rgb;
        case PART_NORMAL: return n * 0.5 + 0.5;
        case PART_ROUGH: return vec3(rough);
        case PART_METAL: return vec3(color.a);
        // Half white at 20 metres, so that near things and hills both have steps between them.
        case PART_FAR: { float far = distance(at, f.eye); return vec3(far / (far + 20.0)); }
        case PART_OPEN: {
            float open = glow.a;
#ifndef RAYS
            open *= dark_at(f, pixel);
#endif
            return vec3(open);
        }
        case PART_SHADOW: return vec3(lit);
        case PART_THROUGH: {
            uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
            float clear = owner == 0u ? 0.0 : f.materials.at[f.instances.at[owner - 1u].material].clear;
            return vec3(clear * (1.0 - (0.04 + 0.96 * pow(1.0 - nv, 5.0))));
        }
        case PART_LIGHT: return by_sun + lamps + by_all;
        case PART_SUN: return by_sun;
        case PART_LAMPS: return lamps;
        case PART_AROUND: return by_all;
        case PART_MIRROR: return by_mirror;
        case PART_GLOW: return glow.rgb;
        default: return vec3(0);
    }
}

#ifndef LEAN
#include "render/water_light.glsl"
#endif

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
    // Each kind of light by itself, for who wants to know why a picture looks as it does.
    bool asked = is_asked(f, pixel), alone = is_alone(f);
    vec3 result, by_sun = vec3(0), lamps = vec3(0), by_all = vec3(0), by_mirror = vec3(0);
    float lit = 0.0;
    if (depth <= 0.0) {
        vec4 sky = sky_look(f, -v, 0.0);
        result = sky.rgb * f.sky_light + sun_look(f, -v, sky.a);
        if (f.night > 0.0) {
            vec4 beside = f.inverse_matrix * vec4(ndc + vec2(2.0 / f.size.x, 0), 1e-7, 1);
            result += night_look(f, -v, sky.a, distance(normalize(beside.xyz / beside.w - f.eye), -v));
        }
    } else {
        vec4 color = texelFetch(textures[f.color], pixel, 0);
        color.rgb *= color.rgb;
        vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
        vec4 glow = texelFetch(textures[f.glow], pixel, 0);
        vec3 n = normal_rough.xyz;
        float rough = normal_rough.w, metal = color.a;
        if (f.part == PART_LIGHT) color = vec4(vec3(0.18), 0.0);
        vec3 matt = color.rgb * (1.0 - metal), shine = mix(vec3(0.04), color.rgb, metal);
        // The normals of leaves follow the crown, so some are seen from behind. Those mirror nothing.
        float faces = smoothstep(-0.25, 0.1, dot(n, v));
        shine *= faces;
        Rich rich = rich_at(f, pixel);
        if (f.part == PART_LIGHT) { shine = vec3(0); rich = Rich(0.0, 0.0, 0.0, 0.0, false); }
        // Other leaves are in the way of most of what a leaf would mirror.
        if (rich.is_leaf) shine *= 0.3;
        bool is_rich = rich.coat + rich.fuzz + rich.waxy > 0.0;

        if ((dot(n, f.sun) > 0.0 || rich.waxy > 0.0) && f.sun.y > -0.05) {
            #ifdef RAYS
            lit = sun_seen(f, pixel, n, depth);
#else
            lit = dot(n, f.sun) > 0.0 ? sun_shadow(at, n, uvec2(pixel)) : sun_through(at, n, uvec2(pixel), rich.waxy);
#endif
            if (f.air_count > 0u && lit > 0.0) lit *= through_smoke(at, uvec2(pixel));
            float clouded = cloud_shade(f, at);
            by_sun = lit * (is_rich ? surface_rich(n, v, f.sun, matt, shine, rough, rich) : surface(n, v, f.sun, matt, shine, rough)) * f.sun_color * (smoothstep(-0.05, 0.02, f.sun.y) * clouded);
            lit *= clouded;
        }
#ifndef LEAN
        if (f.water_count > 0u && f.sun.y > 0.1 && !rich.is_leaf) by_sun += matt * f.sun_color * (water_light(f, at, n, uvec2(pixel)) / PI);
#endif
        uvec2 near = lamps_near(f, at);
        for (uint i = 0u; i < near.y; i++) {
            vec3 l;
            float far;
            vec3 power = lamp_at(f.lights.at[f.cells.list.at[near.x + i]], at, l, far);
            if (power != vec3(0)) lamps += (is_rich ? surface_rich(n, v, l, matt, shine, rough, rich) : surface(n, v, l, matt, shine, rough)) * power;
        }
#ifdef RAYS
        if (lamps != vec3(0)) {
            // The part of it that isn't in shadow.
            vec3 came = texelFetch(textures[f.lamps], pixel, 0).rgb, whole = texelFetch(textures[f.lamps_whole], pixel, 0).rgb;
            lamps *= clamp(came / max(whole, vec3(1e-6)), vec3(0), vec3(1));
        }
#endif

        // Light from everywhere else.
        float nv = max(dot(n, v), 1e-3);
        vec3 r = reflect(-v, n);
        vec3 from_all, mirror;
        float shine_open = 1.0;
        // What the coat mirrors, and how much of the light it keeps from the layer below.
        vec3 on_coat = vec3(0);
        float kept = rich.coat * mirrored(vec3(0.04), rich.coat_rough, nv).r;
        if (!gathered(f, pixel, at, n, r, from_all, mirror)) {
            from_all = (sky_from(n, 5.0) * 0.6 + sky_from(normalize(n + vec3(0, 0.6, 0)), 5.0) * 0.4) * f.sky_light;
            mirror = sky_from(r, rough * 6.0) * f.sky_light;
#ifndef RAYS
            // Where the sun doesn't come, something hides a part of the sky as well.
            float hidden = mix(0.68, 1.0, lit);
            from_all = sky_around(n) * hidden;
            mirror = around(r, rough * 6.0) * hidden;
            // Rough ones mirror all that is around, and not the bright line where the sky begins.
            mirror = mix(mirror, from_all, smoothstep(MIRROR_START, MIRROR_END, rough));
            // Bright surfaces send light into their own corners.
            float open = dark_at(f, pixel);
            vec3 albedo = matt + shine * 0.4;
            from_all *= max(vec3(open), ((open * (2.0404 * albedo - 0.3324) + (-4.7951 * albedo + 0.6417)) * open + (2.7552 * albedo + 0.6903)) * open);
            shine_open = clamp(pow(nv + open, exp2(-16.0 * rough - 1.0)) - 1.0 + open, 0.0, 1.0);
#endif
        } else {
            mirror = under(sky_from(r, rough * 6.0) * f.sky_light, mirror, r);
        }
        if (rich.coat > 0.0) {
#ifdef RAYS
            on_coat = texelFetch(textures[f.mirror], pixel, 0).rgb;
#else
            on_coat = around(r, rich.coat_rough * 6.0) * shine_open;
#endif
        }
#ifdef RAYS
        else if (rough < MIRROR_END) {
            float part = smoothstep(MIRROR_START, MIRROR_END, rough);
            mirror = mix(texelFetch(textures[f.mirror], pixel, 0).rgb, mirror * shine_open, part);
            shine_open = 1.0;
        }
#endif
        // Its own image knows of corners that are too small for rays.
        by_all = matt * from_all * glow.a;
        if (rich.fuzz > 0.0) {
            by_all += sqrt(matt) * from_all * (glow.a * rich.fuzz * 0.7 * pow(1.0 - nv, 3.0));
            shine *= 1.0 - 0.7 * rich.fuzz;
        }
        shine_open *= clamp(pow(nv + glow.a, exp2(-16.0 * rough - 1.0)) - 1.0 + glow.a, 0.0, 1.0);
        by_all *= 1.0 - kept;
        by_mirror = mirrored(shine, rough, nv) * mirror * (shine_open * faces * (1.0 - kept)) + on_coat * kept;
        result = glow.rgb + by_sun + lamps + by_all + by_mirror;
        if (asked) {
            Told t = Told(f.told);
            uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
            t.at[0] = vec4(at, distance(at, f.eye));
            t.at[1] = vec4(n, rough);
            t.at[2] = vec4(color.rgb, metal);
            t.at[3] = vec4(by_sun, lit);
            t.at[4] = vec4(lamps, float(near.y));
            t.at[5] = vec4(by_all, glow.a);
            t.at[6] = vec4(by_mirror, nv);
            t.at[7] = vec4(glow.rgb, uintBitsToFloat(owner));
            t.at[8] = vec4(result, 1);
            float clear = owner == 0u ? 0.0 : f.materials.at[f.instances.at[owner - 1u].material].clear;
            t.at[9] = vec4(clear, rich.coat, rich.fuzz, rich.waxy);
        }
        if (alone) result = part_of(f, pixel, color, n, rough, at, nv, glow, lit, by_sun, lamps, by_all, by_mirror);
    }
    if (alone && depth <= 0.0) result = vec3(f.part == PART_FAR ? 1.0 : 0.0);
    if (depth > 0.0 && !alone) result = land_ends(f, result, -v, at);
    if (f.fog > 0.0 && !alone) {
        float far = depth > 0.0 ? distance(at, f.eye) : 1e5;
        // Flat pictures have no fog in front of what is empty.
        if (depth > 0.0 || f.flat_height <= 0.0) result = fog_over(f, result, (vec2(pixel) + 0.5 + f.jitter) / f.size, -v, far, dither(uvec2(pixel), f.number));
    }
    imageStore(images[push.to], pixel, vec4(min(result, vec3(6e4)), 1));
}
