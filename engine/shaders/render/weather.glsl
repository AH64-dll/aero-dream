// Rain and snow. Matches crates/aero-render/src/weather.rs. Needs frame.glsl and air_noise.glsl.
layout(buffer_reference, scalar) readonly buffer Weather {
    float rain;         // what falls now
    float snow;
    float wet;          // what lies on the ground
    float white;
    vec3 fall;          // metres per second
    uint above;         // a map of the height of what is highest at each place around the eye, or 0
};
const int ABOVE = 512;              // cells along each side of the map, which goes on at its other side
const float ABOVE_CELL = 0.25;      // metres

float highest(Weather w, vec2 xz) { return texelFetch(textures[w.above], ivec2(floor(xz / ABOVE_CELL)) & (ABOVE - 1), 0).r; }

// 1 where the map no longer reaches: it goes around, so places further off would read those of others.
float beyond(vec2 from_eye) { return smoothstep(0.80, 0.94, max(abs(from_eye.x), abs(from_eye.y)) / (float(ABOVE) * ABOVE_CELL * 0.5)); }

// How much of what falls gets to a point: nothing under a roof. Softer over so many metres.
float exposed_at(Weather w, vec3 eye, vec3 at, float steep, float soft, float turned) {
    if (w.above == 0u) return 1.0;
    float far = beyond(at.xz - eye.xz), open = 0.0;
    if (far >= 1.0) return 1.0;
    float room = 0.12 + steep * (soft + ABOVE_CELL * 0.75);
    for (uint i = 0u; i < 4u; i++) open += step(highest(w, at.xz + disc(i, 4u, turned) * soft), at.y + room) * 0.25;
    return mix(open, 1.0, far);
}

float rough_lumps(vec2 p, uint seed) {
    return lumps(vec3(p, 0.5), seed) * 0.55 + lumps(vec3(p * 2.7, 1.5), seed) * 0.3 + lumps(vec3(p * 7.1, 2.5), seed) * 0.15;
}

// How rings around fallen drops lean the surface of still water.
vec2 rings(vec2 xz, float time, float amount) {
    vec2 lean = vec2(0);
    for (uint layer = 0u; layer < 3u; layer++) {
        vec2 p = xz / 0.22 + vec2(0.37, 0.71) * float(layer);
        ivec2 cell = ivec2(floor(p));
        float beat = time * 1.6 + bits(ivec3(cell, int(layer)), 11u), age = fract(beat);
        ivec3 which = ivec3(cell, int(floor(beat)) * 4 + int(layer));
        if (bits(which, 12u) > amount) continue;
        vec2 off = p - vec2(cell) - 0.35 - 0.3 * vec2(bits(which, 13u), bits(which, 14u));
        float r = length(off), front = age * 0.36, near = (r - front) * 26.0;
        lean += off / max(r, 1e-3) * sin(near) * exp(-near * near * 0.12) * (1.0 - age) * (1.0 - age) * smoothstep(0.36, 0.3, r);
    }
    return lean * 0.45;
}
