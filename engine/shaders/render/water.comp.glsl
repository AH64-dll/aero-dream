#version 460
// Water surfaces: heightfield intersection, refraction, depth colour, caustics, reflections, foam and underwater view.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/air.glsl"
#include "render/water.glsl"
#include "render/fog.glsl"
#include "render/air_noise.glsl"
#include "render/weather.glsl"
#include "render/night.glsl"
#ifdef RAYS
#include "render/trace.glsl"
#endif
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Waters waters; uint count; uint behind; uint to; uint motion; uint spray; float seconds; } push;

vec3 sky_at(Frame f, vec3 way, float level) {
    return sky_look(f, way, level).rgb * f.sky_light;
}

// Ripples too small to see blur what a rough sea mirrors, or clouds would lie on it as if cut out of paper.
float sky_blur(float rough) { return rough <= 0.0 ? 0.0 : clamp((log2(rough * 2.0 / 0.00307) - 0.6) * 0.25, 0.0, 1.5); }

vec3 sky_with_sun(Frame f, vec3 way, float rough) {
    vec4 s = sky_look(f, way, 0.0);
    return sky_look(f, way, sky_blur(rough)).rgb * f.sky_light + sun_look(f, way, s.a) + night_look(f, way, s.a, 0.002);
}

float smoke_shadow(Frame f, vec3 at, uvec2 pixel) {
    float sum = 0.0;
    for (uint n = 0u; n < f.air_count; n++) {
        Air a = Airs(f.airs).at[n];
        float near, far;
        if (!air_hit(a, at, f.sun, near, far)) continue;
        float gap = (far - near) / 10.0, first = dither(pixel, f.number);
        for (int i = 0; i < 10; i++) sum += air_thick(air_at(a, at + f.sun * (near + gap * (float(i) + first)))) * gap;
    }
    return exp(-sum);
}

// Reconstruct world position from a screen depth pixel.
vec3 world_at(Frame f, vec2 uv, float depth) {
    vec2 ndc = uv * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, max(depth, 1e-7), 1.0);
    return clip.xyz / clip.w;
}

// Outward normal of the closest vertical box wall for an open-sided water volume.
vec3 side_normal(Water w, vec3 p) {
    vec2 far = w.corner + vec2(w.size) * w.cell;
    float dx0 = abs(p.x - w.corner.x), dx1 = abs(far.x - p.x);
    float dz0 = abs(p.z - w.corner.y), dz1 = abs(far.y - p.z);
    float mx = min(dx0, dx1), mz = min(dz0, dz1);
    if (mx < mz) return dx0 < dx1 ? vec3(-1, 0, 0) : vec3(1, 0, 0);
    return dz0 < dz1 ? vec3(0, 0, -1) : vec3(0, 0, 1);
}

// Whether a point is above the water, or below what stands on a cliff over it.
bool is_out(Water w, vec3 p, vec4 s) {
    return p.y > s.x || s.y <= WATER_FILM || (w.edge > 0.0 && p.y < s.x - s.y - 0.08);
}

// Intersects ray `(from, way)` with water `w` up to `max_t`. Returns hit distance `< 0` if missed.
float intersect_water(Water w, vec3 from, vec3 way, float max_t, bool underwater, out bool is_side) {
    is_side = false;
    if (!underwater) {
        // It may come in through a side: of a tank behind no glass, or of a sea that ends.
        float first, last;
        if (!water_box_hit(w, w.low_y, w.surf_max + w.wave_amp, from, way, first, last) || first >= max_t) return -1.0;
        vec3 p = from + way * first;
        vec4 s = water_sample(w, p.xz);
        // Calm water is as high as its box: who comes in through the top doesn't come from the side.
        bool from_above = p.y > w.surf_max + w.wave_amp - 0.002;
        if (first > 0.0 && !from_above && s.y > WATER_FILM && p.y < s.x && p.y > s.x - s.y - 0.02) {
            is_side = true;
            return first;
        }
    }
    float pad = w.wave_amp + 0.06;
    float low_y = underwater ? (w.low_y - 0.1) : (w.surf_min - pad);
    float high_y = w.surf_max + pad;
    float t_near, t_far;
    if (!water_box_hit(w, low_y, high_y, from, way, t_near, t_far)) return -1.0;
    float t_end = min(t_far, max_t);
    if (t_end <= t_near) return -1.0;

    float t = t_near;
    vec3 p = from + way * t;
    vec4 s = water_sample(w, p.xz);
    bool outside = is_out(w, p, s);


    float prev_t = t;
    bool prev_out = outside;
    for (int i = 0; i < 72; i++) {
        if (t >= t_end) break;
        float diff = abs(p.y - s.x);
        float min_step = max(w.cell * 0.35, t * 0.012);
        float max_step = max(w.cell * 3.0, t * 0.08);
        float step_t = clamp(diff * 0.65 / (abs(way.y) + 1.2), min_step, max_step);
        if (s.y <= WATER_FILM) step_t = max(step_t, w.cell * 0.6);
        prev_t = t;
        prev_out = outside;
        t = min(t + step_t, t_end);
        p = from + way * t;
        s = water_sample(w, p.xz);
        outside = is_out(w, p, s);

        bool crossed = underwater ? (!prev_out && outside) : (prev_out && !outside);
        if (crossed) {
            float lo = prev_t, hi = t;
            for (int b = 0; b < 6; b++) {
                float mid = 0.5 * (lo + hi);
                vec3 mp = from + way * mid;
                vec4 ms = water_sample(w, mp.xz);
                bool m_out = is_out(w, mp, ms);
                if (m_out == prev_out) lo = mid; else hi = mid;
            }
            return underwater ? lo : hi;
        }
    }
    return -1.0;
}

// Light from everywhere hardly changes over 8x8 pixels, so they share it, and all help to find out: each asks one probe.
shared uint tile_first;
shared vec3 tile_at, tile_light;
shared vec4 tile_probes[32][3];
shared float tile_known[32];

// Every worker comes here, those without water with `wants` false. `at` is where it wants to know the light from above.
void share_light(Frame f, bool wants, vec3 at) {
    const vec3 up = vec3(0, 1, 0);
    uint me = gl_LocalInvocationIndex;
    if (me == 0u) tile_first = 64u;
    barrier();
    if (wants) atomicMin(tile_first, me);
    barrier();
    if (tile_first == me) tile_at = at;
    barrier();
    if (me < 32u) {
        Around one = Around(vec4(0), vec4(0), vec4(0), 0.0);
        uint grid = me / 8u;
        vec3 lifted;
        if (tile_first < 64u && f.rays != 0ul && around_inside(f, grid, tile_at, up, up, lifted) > 0.5) one = around_one(f, grid, me % 8u, tile_at, up, lifted, false);
        tile_probes[me][0] = one.r; tile_probes[me][1] = one.g; tile_probes[me][2] = one.b;
        tile_known[me] = one.known;
    }
    barrier();
    if (me == 0u && tile_first < 64u) {
        Around all = Around(vec4(0), vec4(0), vec4(0), 0.0);
        for (uint grid = 0u; grid < 4u; grid++) {
            Around sum = Around(vec4(0), vec4(0), vec4(0), 0.0);
            for (uint i = grid * 8u; i < grid * 8u + 8u; i++) sum = around_sum(sum, Around(tile_probes[i][0], tile_probes[i][1], tile_probes[i][2], tile_known[i]));
            sum = around_mean(sum);
            vec3 lifted;
            // The last steps of a grid mix with the next.
            float part = sum.known * (1.0 - all.known) * clamp((around_inside(f, grid, tile_at, up, up, lifted) - 0.5) * 0.5, 0.001, 1.0);
            all = around_sum(all, Around(sum.r * part, sum.g * part, sum.b * part, part));
        }
        tile_light = all.known > 0.0 ? arrives(all.r / all.known, all.g / all.known, all.b / all.known, up) : sky_at(f, up, 5.0);
    }
    barrier();
}

// What a path through water still needs: light from one ray. All paths share a single place that follows it, because
// that code is large. The colour is `base + take * light`.
struct Rest { vec3 base; vec3 take; vec3 from; vec3 way; float rough; };

// `clear` is above 0 inside water: how much of each colour a metre takes away. Beyond `reach` there is only `murk` then.
vec3 trace_reflection(Frame f, vec3 from, vec3 way, float reach, float rough, vec3 clear, vec3 murk, inout uint seed) {
    bool inside = clear.x + clear.y + clear.z > 0.0;
#ifdef RAYS
    if (f.rays != 0ul) {
        Hit hit;
        if (trace(f, from, way, reach, hit)) {
            vec3 came = lit(f, found(f, hit, from, way), way, seed, false);
            if (inside) {
                came = mix(murk, came, exp(-clear * hit.far));
            } else {
                came = fog_between(f, came, from, way, hit.far, false);
            }
            return came;
        }
        return inside ? murk * 0.7 : fog_between(f, sky_with_sun(f, way, rough), from, way, 1e5, true);
    }
#endif
    if (inside) return murk * 0.7;
    vec3 sky = sky_at(f, way, sky_blur(rough));
    Around known = around(f, from, vec3(0, 1, 0), way, false, chance(seed));
    if (known.known > 0.0) {
        vec3 env = arrives(known.r, known.g, known.b, way);
        float bright = luminance(env), whole = luminance(sky_at(f, way, 5.0));
        return mix(env, sky, clamp(bright / max(whole, 1e-5) * 1.5 - 0.5, 0.0, 1.0));
    }
    return sky;
}

float sun_visibility(Frame f, vec3 at, uvec2 pixel) {
    if (f.sun.y <= -0.05) return 0.0;
    float lit = smoothstep(-0.05, 0.02, f.sun.y);
#ifdef RAYS
    if (f.rays != 0ul) lit *= gets_through(f, at, f.sun, 500.0);
#endif
    if (f.air_count > 0u && lit > 0.0) lit *= smoke_shadow(f, at, pixel);
    return lit;
}

// How many steps the bent way under water is followed.
const int BENT_STEPS = 8;

// The bent way in the picture, which is a sum there too. `depths` says how far away a depth is.
struct Bent { vec4 start, along, bends; vec2 depths; float surface_t; };

vec4 bent_clip(Bent b, float t) { return b.start + b.along * t + b.bends * min(t * 0.45, 1.8); }
vec2 bent_uv(vec4 clip) { return clip.xy / max(clip.w, 1e-5) * 0.5 + 0.5; }

// How far the point after `t` metres is behind what the picture shows there. What stands before the water doesn't count.
float bent_gap(Frame f, Bent b, float t) {
    vec4 clip = bent_clip(b, t);
    float d = texelFetch(textures[f.depth], clamp(ivec2(bent_uv(clip) * f.size), ivec2(0), ivec2(f.size) - 1), 0).r;
    if (d <= 0.0) return -1.0;
    bool is_flat = f.flat_height > 0.0;
    float seen = is_flat ? (1.0 - d) * b.depths.x : b.depths.x / d, own = is_flat ? (1.0 - clip.z) * b.depths.x : clip.w * b.depths.y;
    return seen < b.surface_t + 0.01 ? 1e6 : own - seen;
}

// Follows the bent way until something is in front of it. `clear_to` is how far it was in sight.
bool bent_hit(Frame f, Bent b, float longest, out float clear_to, out bool is_lost) {
    float before = 0.0, now = 0.0;
    clear_to = 0.0;
    is_lost = false;
    for (int i = 1; i <= BENT_STEPS; i++) {
        float part = float(i) / float(BENT_STEPS);
        now = longest * part * part;
        float gap = bent_gap(f, b, now);
        if (gap > 0.0 && gap < 0.35 + (now - before)) {
            float lo = before, hi = now;
            for (int k = 0; k < 5; k++) {
                float mid = (lo + hi) * 0.5;
                if (bent_gap(f, b, mid) > 0.0) hi = mid; else lo = mid;
            }
            // Where the picture jumps from one thing to another, the way went by behind the nearer one.
            float over = bent_gap(f, b, hi);
            if (over < 0.02 + (hi - lo) * 1.5) {
                clear_to = hi;
                is_lost = false;
                return true;
            }
            is_lost = is_lost || over > 1e5;
        } else if (gap <= 0.0) {
            clear_to = now;
        } else if (gap > 1e5) {
            is_lost = true;
        }
        before = now;
    }
    return false;
}

// Flying water is drawn with half the pixels along each side. See spray.glsl.
const float COARSE = 2.0;

// Metres of flying water in front of a pixel, and what they are like. See spray.frag.
vec4 flying(ivec2 pixel) {
    pixel = clamp(pixel, ivec2(0), ivec2(push.frame.size) - 1);
    vec2 at = min((vec2(pixel) + 0.5) / COARSE, push.frame.size / COARSE - 0.5);
    return look_level(push.spray, SMOOTH_CLAMP, at / push.frame.size, 0.0);
}

// Puts the finished colour into the picture, with the water in the air in front of it.
void put(Frame f, ivec2 pixel, vec3 seen, vec3 from, vec3 way, float surface_t, uint seed) {
    vec4 all = push.spray == 0u ? vec4(0) : flying(pixel);
    if (all.x > 1e-5) {
        float white = clamp(all.y / all.x, 0.0, 1.0);
        vec2 uv = (vec2(pixel) + 0.5) / f.size;
        vec3 at = world_at(f, uv, all.z / all.x);
        float far = dot(at - from, way);
        if (far < surface_t + 0.4) {
            // Where it is thicker it bulges towards the eye.
            vec2 leans = vec2(flying(pixel - ivec2(2, 0)).x - flying(pixel + ivec2(2, 0)).x, flying(pixel - ivec2(0, 2)).x - flying(pixel + ivec2(0, 2)).x);
            vec3 right = normalize(cross(way, vec3(0, 1, 1e-4))), up = cross(right, way);
            float wide = far * 2.0 / f.size.y * 4.0;
            leans *= sign(dot(f.matrix * vec4(up, 0), vec4(0, 1, 0, 0))) * vec2(0, 1) + vec2(1, 0);
            vec3 n = normalize(right * leans.x + up * leans.y - way * max(wide, 1e-4) * 0.6);
            float sun = sun_visibility(f, at, uvec2(pixel)) * cloud_shade(f, at);
            vec3 amb = tile_light;
            // Thick clear water only bends and mirrors what is there. Drops throw light on, most of all forwards.
            float clear = 1.0 - exp(-all.x * (1.0 - white) * 60.0), cover = 1.0 - exp(-all.x * white * 14.0);
            float mirrors = 0.04 + 0.96 * pow(1.0 - max(dot(n, -way), 0.0), 4.0);
            vec3 back = reflect(way, n), half_way = normalize(f.sun - way);
            vec3 glass = seen * mix(vec3(1), vec3(0.72, 0.86, 0.9), clear) * (1.0 - mirrors) + sky_at(f, vec3(back.x, abs(back.y), back.z), 2.0) * mirrors + f.sun_color * (sun * 0.6 * pow(max(dot(n, half_way), 0.0), 60.0));
            n = normalize(n - way * 2.5);
            float ahead = pow(max(dot(way, f.sun), 0.0), 6.0), faces = 0.35 + 0.65 * max(dot(n, f.sun), 0.0);
            vec3 lit = vec3(0.9, 0.94, 0.97) * (amb * (0.75 + 0.25 * n.y) + f.sun_color * (sun * (faces + 1.6 * ahead) / PI));
            vec3 now = mix(mix(seen, glass, clear), lit, cover);
            float shown = 1.0 - (1.0 - clear) * (1.0 - cover);
            if (f.fog > 0.0) now = mix(seen, fog_over(f, now, uv + f.jitter / f.size, way, far, dither(uvec2(pixel), f.number)), shown);
            seen = now;
            if (shown > 0.3 && f.flat_height <= 0.0) {
                vec4 now_clip = f.steady * vec4(at, 1.0), before_clip = f.steady_before * vec4(at - vec3(0, all.w / all.x * push.seconds, 0), 1.0);
                imageStore(images[push.motion], pixel, vec4((now_clip.xy / now_clip.w - before_clip.xy / before_clip.w) * 0.5, 0.0, 0.0));
            }
        }
    }
    imageStore(images[push.to], pixel, vec4(min(seen, vec3(6e4)), 1.0));
}

// What a pixel looks at: something solid `reach` metres away at `scene_at`, or water `best_t` metres away.
struct View { vec2 uv; bool is_sky; vec3 scene_at; vec3 from; vec3 way; float reach; int under_idx; int best_idx; float best_t; bool best_side; };

View view_at(Frame f, ivec2 pixel) {
    vec2 uv = (vec2(pixel) + 0.5) / f.size;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    bool is_sky = depth <= 0.0;

    vec3 from = f.eye;
    vec3 scene_at = world_at(f, uv, depth);
    if (f.flat_height > 0.0) {
        vec4 start = f.inverse_matrix * vec4(uv * 2.0 - 1.0, 1.0, 1.0);
        from = start.xyz / start.w;
    }
    float reach = is_sky ? 1e5 : distance(scene_at, from);
    vec3 way = normalize(scene_at - from);
    if (is_sky && f.flat_height <= 0.0) {
        vec3 far_pt = world_at(f, uv, 1e-6);
        way = normalize(far_pt - from);
    }

    // Whether the eye is under water.
    int under_idx = -1;
    for (uint i = 0u; i < push.count; i++) {
        Water w = push.waters.at[i];
        if (water_inside_xz(w, from.xz)) {
            vec4 eye_s = water_sample(w, from.xz);
            if (eye_s.y > WATER_FILM && from.y < eye_s.x && from.y >= w.low_y - 0.1) {
                under_idx = int(i);
                break;
            }
        }
    }

    // Otherwise the closest water before anything solid.
    int best_idx = -1;
    float best_t = reach;
    bool best_side = false;
    if (under_idx < 0) {
        for (uint i = 0u; i < push.count; i++) {
            bool side = false;
            float t = intersect_water(push.waters.at[i], from, way, best_t, false, side);
            if (t > 0.0 && t < best_t) {
                best_t = t;
                best_idx = int(i);
                best_side = side;
            }
        }
    }
    return View(uv, is_sky, scene_at, from, way, reach, under_idx, best_idx, best_t, best_side);
}

void shade(Frame f, ivec2 pixel, View view) {
    vec2 uv = view.uv;
    vec3 scene_at = view.scene_at, from = view.from, way = view.way, behind = texelFetch(textures[push.behind], pixel, 0).rgb;
    float reach = view.reach, best_t = view.best_t;
    bool is_sky = view.is_sky, best_side = view.best_side;
    int under_idx = view.under_idx, best_idx = view.best_idx;
    uint seed = stir(uint(pixel.x) + uint(pixel.y) * 8192u) ^ stir(f.number * 9781u + 13u);

    vec3 through = vec3(1);
    Rest rest = Rest(vec3(0), vec3(0), from, way, 0.0);
    float reaches = 400.0, surface_t = reach;
    vec3 inside_absorb = vec3(0), inside_murk = vec3(0);

    // Underwater view: absorption, caustics on submerged surfaces, and Snell's window looking up.
    if (under_idx >= 0) {
        Water w = push.waters.at[uint(under_idx)];
        bool is_side = false;
        float hit_t = intersect_water(w, from, way, reach, true, is_side);
        vec3 absorb = water_absorb(w);
        vec3 amb = tile_light;
        vec3 scatter = w.color * (amb * 0.9 + f.sun_color * smoothstep(-0.05, 0.1, f.sun.y) * 0.12);
        if (hit_t > 0.0 && hit_t < reach) {
            // Looking up at the underside of the water surface.
            vec3 at = from + way * hit_t;
            vec2 flow_cell = look_level(w.flow_tex, SMOOTH_CLAMP, water_uv(w, at.xz), 0.0).rg;
            float lost;
            float px_size = max(hit_t * 2.0 / max(f.size.y, 1.0), 0.002);
            vec4 hs = water_sample(w, at.xz);
            vec3 n = water_normal(w, at.xz, flow_cell, hs.w, px_size, lost);
            vec3 under_n = -n;
            if (dot(under_n, -way) < 0.02) under_n = normalize(under_n - way * (0.02 - dot(under_n, -way)));
            vec3 out_way = refract(way, under_n, 1.333);
            vec3 refl_way = reflect(way, under_n);
            vec3 tr = exp(-absorb * max(hit_t, 0.0));
            rest.base = scatter * (1.0 - tr);
            rest.rough = 0.04;
            if (dot(out_way, out_way) > 1e-4) {
                float nv = max(dot(under_n, -way), 0.0);
                float fresnel = clamp(0.02 + 0.98 * pow(1.0 - nv, 5.0), 0.0, 1.0);
                rest.base += scatter * tr * fresnel;
                rest.take = tr * (1.0 - fresnel);
                rest.from = at + vec3(0, 0.03, 0);
                rest.way = normalize(out_way);
            } else {
                // Total internal reflection outside Snell's window: mirror the submerged scene underneath.
                rest.take = tr;
                rest.from = at - vec3(0, 0.03, 0);
                rest.way = normalize(refl_way);
                reaches = min(w.clear * 3.0, 24.0);
                inside_absorb = absorb;
                inside_murk = scatter;
            }
        } else {
            // Looking at submerged geometry (or open deep water).
            vec3 col = behind;
            if (!is_sky && f.sun.y > -0.02) {
                vec4 ws = water_sample(w, scene_at.xz);
                float sub_d = max(ws.x - scene_at.y, 0.0);
                vec3 sub_n = texelFetch(textures[f.normal], pixel, 0).xyz;
                float n_sun = max(dot(sub_n, f.sun), 0.0);
                if (sub_d > 0.01 && n_sun > 0.0) {
                    float sun_lit = smoothstep(-0.02, 0.12, f.sun.y) * cloud_shade(f, scene_at);
#ifdef RAYS
                    if (f.sun_seen != 0u) sun_lit *= texelFetch(textures[f.sun_seen], pixel, 0).r;
#endif
                    if (sun_lit > 0.001) {
                        vec2 c_xz = scene_at.xz + water_slant(f.sun) * sub_d;
                        vec2 drift = w.flow.xz + look_level(w.flow_tex, SMOOTH_CLAMP, water_uv(w, c_xz), 0.0).rg;
                        float caust = water_caustics(w, c_xz, drift, sub_d, max(reach * 2.0 / max(f.size.y, 1.0), 0.002));
                        vec3 alb = texelFetch(textures[f.color], pixel, 0).rgb;
                        alb *= alb;
                        float depth_fade = smoothstep(0.02, 0.25, sub_d) * exp(-sub_d * 0.5 / max(w.clear, 0.2));
                        col = max(col + alb * f.sun_color * (caust * n_sun * sun_lit * depth_fade / PI), col * 0.3);
                    }
                }
            }
            // The sea goes on beyond what is calculated of it.
            float dist = is_sky && w.open != 0u ? 1e3 : min(reach, w.clear * 6.0);
            vec3 tr = exp(-absorb * dist);
            rest.base = col * tr + scatter * (1.0 - tr);
        }
    } else {

    if (best_idx < 0) {
        // Sand that a wave has just left is dark.
        if (!is_sky) {
            for (uint i = 0u; i < push.count; i++) {
                Water w = push.waters.at[i];
                if (!water_inside_xz(w, scene_at.xz)) continue;
                vec4 s = look_level(w.height_tex, SMOOTH_CLAMP, water_uv(w, scene_at.xz), 0.0);
                if (s.z < 0.0 && abs(scene_at.y - w.base_y - s.x) < 0.5) behind *= 1.0 + 0.5 * max(s.z, -1.0);
            }
        }
        put(f, pixel, behind, from, way, reach, seed);
        return;
    }

    Water w = push.waters.at[uint(best_idx)];
    surface_t = best_t;
    vec3 at = from + way * best_t;
    vec2 w_uv = water_uv(w, at.xz);
    vec4 hs = water_sample(w, at.xz);
    vec2 flow_cell = look_level(w.flow_tex, SMOOTH_CLAMP, w_uv, 0.0).rg;
    vec2 drift = w.flow.xz + flow_cell;
    float px_size = f.flat_height > 0.0 ? (f.flat_height / max(f.size.y, 1.0)) : max(best_t * 2.0 / max(f.size.y, 1.0), 0.002);

    float lost = 0.0;
    vec3 n = best_side ? side_normal(w, at) : water_normal(w, at.xz, flow_cell, hs.w, px_size, lost);
    if (f.weather != 0ul && !best_side) {
        // Drops make rings, further away only a rougher surface.
        Weather falls = Weather(f.weather);
        float part = falls.rain > 0.0 ? falls.rain * exposed_at(falls, f.eye, at, 0.0, 0.0, 0.0) : 0.0;
        if (part > 0.0) {
            float near = exp(-best_t * 0.08);
            vec2 lean = rings(at.xz, f.time, part) * near;
            n = normalize(n + vec3(lean.x, 0, lean.y));
            lost += 0.004 * part * (1.0 - near);
        }
    }
    vec3 v = -way;
    // Keep normal facing the eye so reflections never dive below the horizon.
    if (dot(n, v) < 0.02) n = normalize(n + v * (0.02 - dot(n, v)));

    // Screen-space refraction with foreground occlusion guard.
    float raw_path = is_sky ? (w.clear * 5.0) : max(reach - best_t, 0.0);
    float leaves_near, leaves;
    bool in_box = water_box_hit(w, w.low_y - 0.1, w.surf_max + w.wave_amp + 0.06, from, way, leaves_near, leaves);
    if (in_box) raw_path = min(raw_path, max(leaves - best_t, 0.0));
    float longest = raw_path;
    vec3 refr_dir = refract(way, n, 0.75);
    vec2 use_uv = uv;
    float water_path = raw_path;
    vec3 sub_at = scene_at;
    bool sub_is_sky = is_sky;
    ivec2 sub_px = pixel;

    if (best_side) {
        // Seen from the side, things stand at any depth, and all shift alike: otherwise some would be there twice.
        float refr_dist = min(max(leaves - best_t, 0.0) * 0.25, 0.8);
        vec4 refr_clip = f.matrix * vec4(at + refr_dir * refr_dist, 1.0);
        vec2 refr_uv = (refr_clip.xy / max(refr_clip.w, 1e-5)) * 0.5 + 0.5;
        // What lies outside the picture isn't known. It bends less and less towards the sides.
        vec2 inside = min(uv, 1.0 - uv);
        refr_uv = clamp(mix(uv, refr_uv, smoothstep(0.0, 0.18, min(inside.x, inside.y))), vec2(0.002), vec2(0.998));
        if (all(greaterThan(refr_uv, vec2(0.001))) && all(lessThan(refr_uv, vec2(0.999))) && refr_clip.w > 0.0) {
            ivec2 rpx = clamp(ivec2(refr_uv * f.size), ivec2(0), ivec2(f.size) - 1);
            float rd = texelFetch(textures[f.depth], rpx, 0).r;
            if (rd <= 0.0) {
                use_uv = refr_uv;
                water_path = w.clear * 5.0;
                sub_is_sky = true;
                sub_px = rpx;
            } else {
                vec3 rat = world_at(f, (vec2(rpx) + 0.5) / f.size, rd);
                float rdist = distance(rat, from);
                if (rdist > best_t + 0.01) {
                    use_uv = refr_uv;
                    water_path = max(rdist - best_t, 0.0);
                    sub_at = rat;
                    sub_is_sky = false;
                    sub_px = rpx;
                }
            }
        }
    } else {
        // The bent way goes down step by step until something is in front of it. What is near the surface shifts less than
        // the ground, and nothing is there twice.
        longest = in_box ? max(leaves - best_t, 0.0) : raw_path;
        longest = min(longest, w.clear * 5.0);
        vec2 inside = min(uv, 1.0 - uv);
        vec3 bends = (refr_dir - way) * smoothstep(0.0, 0.18, min(inside.x, inside.y));
        float clear_to = 0.0;
        Bent b = Bent(f.matrix * vec4(at, 1), f.matrix * vec4(way, 0), f.matrix * vec4(bends, 0), vec2(0), best_t);
        // Along this way, metres from the eye are always as many times those straight ahead.
        float slant = best_t / max(b.start.w, 1e-5);
        b.depths = f.flat_height > 0.0 ? vec2(1.0 / length(vec3(f.matrix[0].z, f.matrix[1].z, f.matrix[2].z))) : vec2(f.near * slant, slant);
        vec4 whole = b.bends;
        bool is_lost, is_hit = bent_hit(f, b, longest, clear_to, is_lost);
        b.bends = whole * 2.0;
        bool is_near = is_lost || bent_gap(f, b, clear_to) > 1e5;
        b.bends = whole;
        if (is_near) {
            // Behind what stands before the water, such as the near edge of a pool, the picture knows nothing. Towards it
            // everything bends less and less: half as much as would just stay in sight.
            float lo = 0.0, hi = 2.0;
            for (int k = 0; k < 6; k++) {
                float mid = (lo + hi) * 0.5;
                b.bends = whole * mid;
                bent_hit(f, b, longest, clear_to, is_lost);
                if (is_lost) hi = mid; else lo = mid;
            }
            b.bends = whole * min(hi * 0.5, 1.0);
            is_hit = bent_hit(f, b, longest, clear_to, is_lost);
        }
        if (is_hit || clear_to > 0.0) {
            vec2 to = bent_uv(bent_clip(b, clear_to));
            ivec2 rpx = clamp(ivec2(to * f.size), ivec2(0), ivec2(f.size) - 1);
            float rd = texelFetch(textures[f.depth], rpx, 0).r;
            vec3 rat = rd > 0.0 ? world_at(f, (vec2(rpx) + 0.5) / f.size, rd) : vec3(0);
            if (rd <= 0.0 || distance(rat, from) > best_t + 0.01) {
                use_uv = clamp(to, vec2(0.002), vec2(0.998));
                sub_px = rpx;
                sub_is_sky = rd <= 0.0;
                sub_at = sub_is_sky ? scene_at : rat;
                water_path = sub_is_sky ? w.clear * 5.0 : distance(rat, at);
            }
        }
    }

    water_path = min(water_path, longest * 1.3);
    vec3 under_col = look_level(push.behind, SMOOTH_CLAMP, use_uv, 0.0).rgb;

    // Animated underwater caustics on submerged geometry.
    if (!sub_is_sky && f.sun.y > -0.02) {
        float sub_depth = max(hs.x - sub_at.y, 0.0);
        vec3 sub_n = texelFetch(textures[f.normal], sub_px, 0).xyz;
        float n_sun = max(dot(sub_n, f.sun), 0.0);
        if (sub_depth > 0.01 && n_sun > 0.0) {
            float sun_lit = smoothstep(-0.02, 0.12, f.sun.y) * cloud_shade(f, at);
#ifdef RAYS
            if (f.sun_seen != 0u) sun_lit *= texelFetch(textures[f.sun_seen], sub_px, 0).r;
#endif
            if (sun_lit > 0.001) {
                vec2 c_xz = sub_at.xz + water_slant(f.sun) * sub_depth;
                vec2 c_drift = w.flow.xz + look_level(w.flow_tex, SMOOTH_CLAMP, water_uv(w, c_xz), 0.0).rg;
                float caust = water_caustics(w, c_xz, c_drift, sub_depth, px_size);
                vec3 alb = texelFetch(textures[f.color], sub_px, 0).rgb;
                alb *= alb;
                float depth_fade = smoothstep(0.02, 0.22, sub_depth) * exp(-water_path * 0.5 / max(w.clear, 0.2));
                under_col = max(under_col + alb * f.sun_color * (caust * n_sun * sun_lit * depth_fade / PI), under_col * 0.3);
            }
        }
    }

    // Beer-Lambert depth absorption and underwater volume scattering.
    float sun_vis = sun_visibility(f, at + vec3(0, 0.025, 0), uvec2(pixel));
    vec3 amb = tile_light;
    vec3 absorb = water_absorb(w);
    vec3 tr = exp(-absorb * water_path);
    vec3 scatter = w.color * (amb * 0.85 + f.sun_color * sun_vis * 0.22);
    // Backlit turquoise wave-crest subsurface glow when looking toward the sun.
    if (sun_vis > 0.0) {
        float crest = clamp((hs.x - w.base_y) / max(w.wave_amp + 0.15, 0.15), 0.0, 1.0);
        float back_lit = pow(clamp(dot(-v, f.sun + n * 0.35), 0.0, 1.0), 4.0);
        scatter += w.color * f.sun_color * (sun_vis * (0.25 + 0.75 * crest) * back_lit * 1.8);
    }
    vec3 refracted = under_col * tr + scatter * (1.0 - tr);

    // Distance-aware micro-roughness so distant waves glitter naturally instead of aliasing.
    float water_rough = clamp(sqrt(0.0008 + sqrt(2.0 * lost)), 0.028, 0.45);
    vec3 refl_dir = reflect(way, n);
    // Waves too small to see lean towards the eye more often than away, and show higher parts of the sky.
    refl_dir = normalize(refl_dir + vec3(0, 1.6 * sqrt(lost), 0));
    if (!best_side && refl_dir.y < 0.005) {
        refl_dir = normalize(vec3(refl_dir.x, 0.005, refl_dir.z));
    }
    rest.from = at + n * 0.025;
    rest.way = refl_dir;
    // Without wind it is a mirror.
    rest.rough = max(water_rough * smoothstep(0.0, 0.25, w.wave_amp), sqrt(sqrt(2.0 * lost)));

    // Direct sun and nearby lamp specular highlights (including explosion flashes).
    vec3 spec = vec3(0.0);
    if (sun_vis > 0.0 && dot(n, f.sun) > 0.0) {
        spec += surface(n, v, f.sun, vec3(0.0), vec3(0.02), water_rough) * f.sun_color * sun_vis;
    }
    if (sun_vis > 0.0 && w.glints > 0.0 && !best_side) spec += f.sun_color * (sun_vis * w.glints * 6.0 * water_glints(w, at.xz, n, v, f.sun, px_size));
    vec3 lamp_diffuse = vec3(0.0);
    uvec2 near_lamps = lamps_near(f, at);
    for (uint i = 0u; i < near_lamps.y; i++) {
        vec3 l;
        float far;
        vec3 power = lamp_at(f.lights.at[f.cells.list.at[near_lamps.x + i]], at, l, far);
        if (power == vec3(0.0)) continue;
        float nl = max(dot(n, l), 0.0);
        if (nl <= 0.0) continue;
        spec += surface(n, v, l, vec3(0.0), vec3(0.02), max(water_rough, 0.05)) * power;
        lamp_diffuse += power * (nl / PI);
    }

    float nv = max(dot(n, v), 0.0);
    bool asked = is_asked(f, pixel);
    if (asked) {
        Told t = Told(f.told);
        t.at[10] = vec4(tr, water_path);
        t.at[11] = vec4(spec, best_t);
        t.at[12] = vec4(refracted, sub_is_sky ? -1.0 : max(hs.x - sub_at.y, 0.0));
    }
    float leans = sqrt(lost);
    float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0 * exp(-2.69 * leans)) / (1.0 + 22.7 * leans * sqrt(leans));
    fresnel *= w.mirror;
    vec3 water_col = refracted * (1.0 - fresnel) + spec;
    through = tr * (1.0 - fresnel);
    float take = fresnel;

    // Whitewater foam from simulation wakes/splashes plus shoreline contact foam.
    float shore = 0.0;
    if (!sub_is_sky && !best_side) {
        float sub_depth = max(hs.x - sub_at.y, 0.0);
        float near_edge = min(water_path, sub_depth * 1.4 + 0.02);
        float motion_act = clamp(0.55 * length(drift) + 0.9 * abs(hs.w) + 1.4 * w.wave_amp, 0.0, 1.0);
        // Waves break into foam where they slap against posts and walls, higher with each wave.
        float wall = (1.0 - abs(texelFetch(textures[f.normal], sub_px, 0).y)) * smoothstep(0.01, 0.06, w.wave_amp);
        float beat = 0.7 + 0.5 * water_noise(at.xz * 1.7 + w.time * 0.8);
        float reach_edge = mix(0.06, 0.2, motion_act) + 0.38 * wall * beat;
        shore = (1.0 - smoothstep(0.0, reach_edge, near_edge)) * max(mix(0.18, 0.85, motion_act), wall * 0.95);
    }
    float foam_raw = best_side ? 0.0 : clamp(max(hs.z, shore), 0.0, 1.0);
    if (foam_raw > 0.02) {
        float lacy = water_foam_pattern(at.xz, drift, w.time);
        // Fresh foam covers all of it. When it gets less, holes open until only threads are left.
        float open = 1.0 - clamp(foam_raw * 1.02, 0.0, 1.0);
        float foam = smoothstep(open - 0.02, open + 0.3, lacy) * smoothstep(0.02, 0.2, foam_raw);
        // Light goes from bubble to bubble, so it hardly matters where the sun is.
        vec3 foam_lit = vec3(0.86, 0.9, 0.94) * (amb * (0.7 + 0.3 * lacy) + f.sun_color * (sun_vis * mix(max(dot(n, f.sun), 0.0), smoothstep(-0.05, 0.3, f.sun.y), 0.35) / PI) + lamp_diffuse);
        float white = clamp(foam * 0.92, 0.0, 0.92);
        water_col = mix(water_col, foam_lit, white);
        take *= 1.0 - white;
    }

    water_col = land_ends(f, water_col, way, at);
    // Scene distance fog.
    if (f.fog > 0.0) {
        water_col = fog_over(f, water_col, uv + f.jitter / f.size, way, best_t, dither(uvec2(pixel), f.number));
        take *= exp(-fog_sum(f, from.y, at.y, best_t));
    }

    // Smooth feathering right where shallow water meets dry ground or solid hulls.
    float edge_alpha = best_side ? 1.0 : (smoothstep(WATER_FILM, 0.028, hs.y) * smoothstep(0.0, 0.022, raw_path));
    rest.base = mix(behind, water_col, edge_alpha);
    rest.take = vec3(take * edge_alpha);

    // Reproject water surface motion so TAA tracks waves cleanly as the camera moves.
    if (edge_alpha > 0.35) {
        vec4 now_clip = f.steady * vec4(at, 1.0), before_clip = f.steady_before * vec4(at, 1.0);
        vec2 motion = f.flat_height > 0.0 ? vec2(0.0) : (now_clip.xy / now_clip.w - before_clip.xy / before_clip.w) * 0.5;
        imageStore(images[push.motion], pixel, vec4(motion, 0.0, 0.0));
    }
    }

    vec3 seen = rest.base, came = vec3(0);
    if (rest.take.x + rest.take.y + rest.take.z > 0.0) {
        came = trace_reflection(f, rest.from, rest.way, reaches, rest.rough, inside_absorb, inside_murk, seed);
        seen += rest.take * came;
    }
    if (is_asked(f, pixel)) Told(f.told).at[13] = vec4(rest.take * came, luminance(rest.take));
    // Of all parts, only these two have anything of water. The others look as if there was none.
    if (f.part == PART_MIRROR) seen = rest.take * came;
    if (f.part == PART_THROUGH) seen = through;
    put(f, pixel, seen, from, way, surface_t, seed);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    bool is_shown = all(lessThan(pixel, ivec2(f.size))), wants = false;
    View view;
    vec3 at = f.eye;
    if (is_shown) {
        view = view_at(f, pixel);
        wants = view.under_idx >= 0 || view.best_idx >= 0;
        if (view.best_idx >= 0) at = view.from + view.way * view.best_t + vec3(0, 0.05, 0);
        if (push.spray != 0u && !wants) {
            vec4 drops = flying(pixel);
            wants = drops.x > 1e-5;
            if (wants) at = world_at(f, view.uv, drops.z / drops.x);
        }
    }
    share_light(f, wants, at);
    if (is_shown) shade(f, pixel, view);
}
