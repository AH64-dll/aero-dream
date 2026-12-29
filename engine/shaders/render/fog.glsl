// Fog: what air takes from light, and the light that it sends instead. Near the eye a volume knows where the sun and
// lamps reach it, see fog.comp. Matches crates/aero-render/src/draw.rs. Needs frame.glsl and bsdf.glsl.
const float FOG_FAR = 160.0;    // metres in front of the eye that the volume covers
const float FOG_BEND = 5.0;     // how much thinner its near layers are

// Which part of the volume lies in front of a depth in metres, and back.
float fog_layer(float z) { return log2(1.0 + z * (exp2(FOG_BEND) - 1.0) / FOG_FAR) / FOG_BEND; }
float fog_depth(float part) { return FOG_FAR * (exp2(part * FOG_BEND) - 1.0) / (exp2(FOG_BEND) - 1.0); }

// The part that a metre takes at a height. Above 0 it gets thinner, and below it is all the same.
float fog_thick(Frame f, float y) { return f.fog * exp(-max(y, 0.0) * f.fog_thins); }

// How thick all of it is between two heights that are `far` metres apart along a ray.
float fog_sum(Frame f, float a, float b, float far) {
    if (f.fog_thins <= 0.0) return f.fog * far;
    if (abs(b - a) < 0.05) return fog_thick(f, 0.5 * (a + b)) * far;
    float up_a = a <= 0.0 ? a : (1.0 - exp(-a * f.fog_thins)) / f.fog_thins;
    float up_b = b <= 0.0 ? b : (1.0 - exp(-b * f.fog_thins)) / f.fog_thins;
    return f.fog * far * max((up_b - up_a) / (b - a), 0.0);
}

float fog_phase(float g, float c) { return (1.0 - g * g) / (4.0 * PI * pow(max(1.0 + g * g - 2.0 * g * c, 1e-3), 1.5)); }

// Fog's own light under an open sky.
vec3 fog_open(Frame f) {
    vec3 up = sky_look(f, vec3(0, 1, 0), 5.0).rgb;
    return f.fog_color * (luminance(up) * 1.5 * f.sky_light);
}
// And what it sends on where the sun shines on it, most of it forwards. A little more than once scattered, since light
// that was scattered twice is missing.
vec3 fog_sunny(Frame f, vec3 way) {
    float c = dot(way, f.sun);
    return f.fog_color * f.sun_color * (mix(fog_phase(0.0, c), fog_phase(0.72, c), 0.4) * 1.5 * smoothstep(-0.05, 0.02, f.sun.y));
}

// Fog from one point to another, without knowing about shadows.
vec3 fog_between(Frame f, vec3 light, vec3 from, vec3 way, float far, bool sunny) {
    if (f.fog <= 0.0) return light;
    vec3 own = fog_open(f);
    if (sunny) own += fog_sunny(f, way);
    return mix(own, light, exp(-fog_sum(f, from.y, from.y + way.y * far, far)));
}

// Ground ends somewhere, and air hides that: the last part of the way there turns into the sky behind it.
vec3 land_ends(Frame f, vec3 light, vec3 way, vec3 at) {
    if (f.land_ends <= 0.0 || f.flat_height > 0.0) return light;
    float gone = smoothstep(0.5, 0.97, distance(at.xz, f.eye.xz) / f.land_ends);
    if (gone <= 0.0) return light;
    // First it takes the colour of the air in front of it, and only at the very end what is behind: clouds don't shine through hills.
    vec3 air = sky_look(f, normalize(vec3(way.x, min(way.y, 0.03), way.z)), 4.0).rgb;
    return mix(light, mix(air, sky_look(f, way, 0.0).rgb, smoothstep(0.75, 1.0, gone)), gone);
}

// Fog in front of what a pixel shows. `uv` is where it is on the steady screen, and the sky is `far` away too.
vec3 fog_over(Frame f, vec3 light, vec2 uv, vec3 way, float far, float turned) {
    if (f.fog <= 0.0) return light;
    if (f.fog_air == 0u) return fog_between(f, light, f.eye, way, far, false);
    vec4 middle = f.steady * vec4(f.eye + way, 1.0);
    float ahead = middle.w, z = far * ahead;   // depth for a metre along the ray
    float end = FOG_FAR / ahead;
    if (far > end) {
        // Beyond the volume the sun shines everywhere.
        vec3 from = f.eye + way * end;
        light = mix(fog_open(f) + fog_sunny(f, way), light, exp(-fog_sum(f, from.y, from.y + way.y * (far - end), far - end)));
        z = FOG_FAR;
    }
    vec3 size = vec3(textureSize(texture_volumes[f.fog_air], 0));
    float layer = fog_layer(z) * size.z;
    // Moved a little for each pixel, which hides the volume's coarse cells.
    vec2 off = (vec2(turned, fract(turned * 7.31 + 0.37)) - 0.5) / size.xy;
    vec4 air = textureLod(sampler3D(texture_volumes[f.fog_air], samplers[SMOOTH_CLAMP]), vec3(uv + off, (layer - 0.5) / size.z), 0.0);
    if (layer < 1.0) air = mix(vec4(0, 0, 0, 1), air, layer);
    return light * air.a + air.rgb;
}
