// Water on the way of a ray, for mirrors and for what is behind glass. Simpler than water.comp, which draws what the eye
// sees itself. Needs trace.glsl, around.glsl and water.glsl.

// How much of each colour gets through the water up to `far`, and what water adds to it.
struct Wet { vec3 stays; vec3 adds; };

Wet waters_between(Frame f, vec3 from, vec3 way, float far, inout uint seed) {
    Wet all = Wet(vec3(1), vec3(0));
    for (uint i = 0u; i < f.water_count; i++) {
        Water w = Waters(f.waters).at[i];
        float first, last;
        if (!water_box_hit(w, w.low_y, w.surf_max + w.wave_amp + 0.02, from, way, first, last)) continue;
        last = min(last, far);
        if (last <= first) continue;
        vec3 p = from + way * first;
        vec4 s = water_sample(w, p.xz);
        bool is_above = p.y > s.x || s.y <= WATER_FILM;
        // Where it meets the surface, which is nearly a plane.
        float t = (s.x - from.y) / (abs(way.y) < 1e-4 ? 1e-4 : way.y);
        for (int j = 0; j < 2; j++) {
            s = water_sample(w, (from + way * clamp(t, first, last)).xz);
            t = (s.x - from.y) / (abs(way.y) < 1e-4 ? 1e-4 : way.y);
        }
        bool meets = t > first && t < last;
        if (is_above && (!meets || way.y >= 0.0 || s.y <= WATER_FILM)) continue;
        float begins = is_above ? t : first, ends = !is_above && meets && way.y > 0.0 ? t : last;
        vec3 at = from + way * begins, above = vec3(at.x, s.x + 0.03, at.z);

        Around known = around(f, above, vec3(0, 1, 0), vec3(0, 1, 0), true, chance(seed));
        vec3 light = known.known > 0.0 ? arrives(known.r, known.g, known.b, vec3(0, 1, 0)) : sky_seen(f, vec3(0, 1, 0), 5.0);
        float sun = f.sun.y > -0.05 ? smoothstep(-0.05, 0.02, f.sun.y) * gets_through(f, above, f.sun, 500.0) * cloud_shade(f, at) : 0.0;
        vec3 murk = w.color * (light * 0.85 + f.sun_color * (sun * 0.22));
        vec3 stays = exp(-water_absorb(w) * (ends - begins)), adds = murk * (1.0 - stays);
        // The net of light that waves throw on what is below them.
        vec3 end = from + way * ends;
        if (sun > 0.0 && ends > far - 0.02 - far * 1e-4 && end.y < s.x) {
            float deep = s.x - end.y;
            vec2 hit = end.xz + water_slant(f.sun) * deep;
            stays *= 1.0 + 0.7 * sun * water_caustics(w, hit, w.flow.xz, deep, max(distance(end, f.eye) * 2.0 / f.size.y, 0.002)) * smoothstep(0.02, 0.22, deep);
        }
        if (is_above) {
            float lost;
            vec3 n = water_normal(w, at.xz, vec2(0), s.w, max(distance(at, f.eye) * 2.0 / f.size.y, 0.002), lost);
            float mirrors = 0.02 + 0.98 * pow(1.0 - max(-dot(way, n), 0.0), 5.0);
            vec3 back = reflect(way, n);
            back.y = max(back.y, 0.01);
            stays *= 1.0 - mirrors;
            adds = adds * (1.0 - mirrors) + sky_seen(f, normalize(back), 1.0) * mirrors;
        }
        all.adds += all.stays * adds;
        all.stays *= stays;
    }
    return all;
}
