// Sunlight that waves throw up at walls and ceilings, where it runs about as a net of bright lines. Needs frame.glsl and water.glsl.
// Whether anything is in its way is asked with two rays where there are any, and only where such light can be at all.

// How much of the sun's light gets to `at` over water, on a surface that faces `n`.
float water_light(Frame f, vec3 at, vec3 n, uvec2 pixel) {
    // As if there were a second sun below, seen in the water.
    vec3 below = vec3(f.sun.x, -f.sun.y, f.sun.z);
    float faces = dot(n, below), sum = 0.0;
    // From afar nobody sees the net, and things that face up only get it from the side. Cards that save rays stop nearer.
    bool spares = (f.flags & SPARE) != 0u;
    float seen = 1.0 - smoothstep(spares ? 9.0 : 18.0, spares ? 14.0 : 26.0, distance(at, f.eye));
    if (faces < 0.04 || seen <= 0.0) return 0.0;
    for (uint i = 0u; i < f.water_count; i++) {
        Water w = Waters(f.waters).at[i];
        float high = at.y - w.base_y;
        if (w.net <= 0.0 || high < 0.02 || high > 6.0) continue;
        vec2 from = at.xz + f.sun.xz * (high / f.sun.y);
        if (!water_inside_xz(w, from)) continue;
        vec4 there = water_sample(w, from);
        high = at.y - there.x;
        if (there.y < 0.02 || high < 0.02) continue;
        vec3 leaves = vec3(from.x, there.x + 0.03, from.y);
#ifdef RAYS
        bool is_hidden = false;
        // Cards that save rays believe that the sun shines on the water there.
        int rays = spares ? 1 : 2;
        for (int j = 0; j < rays && !is_hidden; j++) {
            vec3 way = j == 0 ? below : f.sun;
            rayQueryEXT ray;
            rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsTerminateOnFirstHitEXT | gl_RayFlagsCullNoOpaqueEXT, 1u,
                j == 0 ? at + n * 0.02 : leaves, 0.0, way, j == 0 ? max(high / f.sun.y - 0.1, 0.0) : 200.0);
            rayQueryProceedEXT(ray);
            is_hidden = rayQueryGetIntersectionTypeEXT(ray, true) != gl_RayQueryCommittedIntersectionNoneEXT;
        }
        if (is_hidden) continue;
        float sun = 1.0;
#else
        float sun = sun_shadow(leaves, vec3(0, 1, 0), pixel);
        if (sun <= 0.0) continue;
#endif
        // Waves turn what they mirror by more than what they let through, so the net is as wide as in deeper water.
        vec2 drift = w.flow.xz + look_level(w.flow_tex, SMOOTH_CLAMP, water_uv(w, from), 0.0).rg;
        float net = water_caustics(w, from, drift, clamp(1.4 * high, 0.5, 4.0), max(distance(at, f.eye) * 2.0 / f.size.y, 0.002));
        // Little is mirrored by a high sun, and more in water that shall have a stronger net than nature's.
        float part = (0.02 + 0.98 * pow(1.0 - f.sun.y, 5.0)) * (1.0 + max(w.net - 1.0, 0.0));
        sum += sun * part * (1.0 + net) * seen * smoothstep(6.0, 4.0, high) * exp(-0.12 * high);
    }
    return sum * faces;
}
