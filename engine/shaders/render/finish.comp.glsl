#version 460
// From light to a picture for a screen: exposure, bloom, tones and colours.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Meter meter; uint to; float seconds; float rows; float colors; float sparkle; float flare; float even; } push;

// The largest level that the glow has.
#ifdef SIMPLE
const float FIRST = 1.0;
#else
const float FIRST = 0.0;
#endif

// Keeps colours in very bright light, and bends into white as film does.
vec3 tones(vec3 c) {
    const mat3 into = mat3(0.842479062, 0.0423282423, 0.0423756950, 0.0784335999, 0.878468636, 0.0784336, 0.0792237451, 0.0791661274, 0.879142973);
    const mat3 out_of = mat3(1.19687900, -0.0528968517, -0.0529716355, -0.0980208811, 1.15190312, -0.0980434501, -0.0990297440, -0.0989611768, 1.15107367);
    c = into * c;
    c = clamp((log2(max(c, vec3(1e-10))) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 c2 = c * c, c4 = c2 * c2;
    c = 15.5 * c4 * c2 - 40.14 * c4 * c + 31.96 * c4 - 6.868 * c2 * c + 0.4298 * c2 + 0.1191 * c - 0.00232;
    // A little more punch than the plain curve.
    c = pow(max(c, vec3(0)), vec3(1.18));
    float grey = luminance(c);
    c = max(grey + (c - grey) * 1.12, vec3(0));
    c = out_of * c;
    return pow(max(c, vec3(0)), vec3(2.2));
}

// The light of a pixel, or of a whole large one.
vec3 light_at(Frame f, ivec2 pixel, float large) {
    ivec2 end = ivec2(f.output_size) - 1;
    if (large <= 1.0) return texelFetch(textures[f.resolved], clamp(pixel, ivec2(0), end), 0).rgb;
    vec3 sum = vec3(0);
    for (int i = 0; i < 9; i++) {
        vec2 o = (vec2(i % 3, i / 3) - 1.0) * large * 0.33;
        sum += texelFetch(textures[f.resolved], clamp(pixel + ivec2(round(o)), ivec2(0), end), 0).rgb;
    }
    return sum / 9.0;
}

// Four thin rays from what is much brighter than white.
vec3 stars(Frame f, ivec2 pixel, float large, float eye) {
    float gap = max(large, f.output_size.y / 540.0);
    vec3 sum = vec3(0);
    for (int way = 0; way < 4; way++) {
        ivec2 o = way == 0 ? ivec2(1, 0) : way == 1 ? ivec2(-1, 0) : way == 2 ? ivec2(0, 1) : ivec2(0, -1);
        for (int i = 1; i <= 7; i++) {
            vec3 c = min(texelFetch(textures[f.resolved], clamp(pixel + ivec2(vec2(o) * gap * float(i)), ivec2(0), ivec2(f.output_size) - 1), 0).rgb * eye, vec3(40.0));
            sum += c * smoothstep(5.0, 12.0, luminance(c)) * exp2(-float(i) * 0.95);
        }
    }
    return sum * 0.35 / eye;
}

// The sun in the glass of a lens: a wide glow, and round spots on the line through the middle of the picture.
vec3 flares(Frame f, vec2 uv, float eye) {
    vec4 clip = f.steady * vec4(f.sun, 0.0);
    if (clip.w <= 0.0) return vec3(0);
    vec2 sun = clip.xy / clip.w * 0.5 + 0.5, tall = vec2(f.output_size.x / f.output_size.y, 1.0);
    vec2 off = max(abs(sun - 0.5) - 0.5, vec2(0));
    float open = 0.0;
    for (int i = 0; i < 9; i++) {
        vec2 at = clamp(sun + (vec2(i % 3, i / 3) - 1.0) * 0.008, vec2(0.001), vec2(0.999));
        open += texelFetch(textures[f.depth], ivec2(at * f.size), 0).r <= 0.0 ? 1.0 / 9.0 : 0.0;
    }
    open *= sky_look(f, f.sun, 0.0).a * smoothstep(0.35, 0.0, max(off.x, off.y)) * smoothstep(-0.01, 0.03, f.sun.y) * (f.night > 0.0 ? 0.0 : 1.0);
    if (open <= 0.0) return vec3(0);
    float far = length((uv - sun) * tall);
    vec3 sum = vec3(1.0, 0.98, 0.94) * (0.9 * exp(-far * far * 700.0) * 6.0 + 0.012 / (far * far + 0.02));
    const vec4 spots[6] = vec4[6](vec4(0.45, 0.035, 0.05, 0.35), vec4(0.62, 0.014, 0.25, 0.9), vec4(0.78, 0.008, 0.9, 1.0), vec4(1.35, 0.03, 0.2, 0.5), vec4(1.7, 0.07, 0.04, 0.2), vec4(2.1, 0.018, 0.3, 0.6));
    for (int i = 0; i < 6; i++) {
        float d = length((uv - mix(sun, vec2(0.5), spots[i].x)) * tall) / spots[i].y;
        float disc = (1.0 - smoothstep(0.75, 1.05, d)) * (0.5 + 0.5 * d * d);
        sum += vec3(spots[i].z * 0.5, spots[i].z * 0.5 + spots[i].w * 0.5, 1.0) * disc * 0.16;
    }
    return sum * open / eye;
}

// How much brighter or darker a place becomes when the light around it is evened out. Only what is about as bright counts
// as around it, or the frame of a window would glow.
float evened(Frame f, vec2 uv, float own, float middle) {
    float here = log2(max(own, 1e-4)), sum = 0.0, all = 0.0, tall = f.output_size.x / f.output_size.y;
    for (int i = 0; i < 24; i++) {
        float far = sqrt((float(i) + 0.5) / 24.0), turn = float(i) * 2.399963;
        vec2 at = uv + vec2(cos(turn) / tall, sin(turn)) * far * 0.16;
        float there = log2(max(luminance(look_level(f.bloom, SMOOTH_CLAMP, clamp(at, 0.002, 0.998), 1.5).rgb), 1e-4));
        float w = exp(-(there - here) * (there - here) * 0.35) + 0.004;
        sum += there * w;
        all += w;
    }
    // Its own light counts a little, and nothing changes by more than four stops.
    float base = mix(sum / all, here, 0.12);
    return exp2(clamp((middle - base) * push.even, -4.0, 4.0));
}

vec3 for_screens(vec3 c) { return mix(c * 12.92, 1.055 * pow(max(c, vec3(0)), vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c)); }

// How bright a place comes out on the screen, as a colour: what is lost in black is blue and what burns out is red.
// Grey is where eyes see most.
vec3 zone(float shown) {
    const float ends[6] = float[6](0.002, 0.015, 0.08, 0.4, 0.75, 0.93);
    const vec3 colors[7] = vec3[7](vec3(0.05, 0.05, 0.75), vec3(0.1, 0.45, 0.9), vec3(0.15, 0.6, 0.35), vec3(0.5), vec3(0.95, 0.85, 0.25), vec3(1.0, 0.5, 0.05), vec3(0.95, 0.05, 0.1));
    int i = 0;
    while (i < 6 && shown > ends[i]) i++;
    // Its own steps stay to be seen, so that one knows what is what.
    float low = i == 0 ? 0.0 : ends[i - 1], high = i == 6 ? 1.0 : ends[i];
    return colors[i] * (0.75 + 0.25 * clamp((shown - low) / (high - low), 0.0, 1.0));
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    if (is_alone(f)) {
        // Numbers come out as they are, and light as bright as in the whole picture.
        vec3 c = texelFetch(textures[f.resolved], pixel, 0).rgb;
        if (f.part > PART_THROUGH) c = for_screens(tones(c * exposed(push.meter.light, f.exposure)));
        else if (f.part == PART_COLOR) c = for_screens(c);
        imageStore(images[push.to], pixel, vec4(clamp(c, 0.0, 1.0), 1));
        return;
    }
    ivec2 own = pixel;
    float large = 1.0;
    if (push.rows > 0.0) {
        large = max(f.output_size.y / push.rows, 1.0);
        pixel = min(ivec2((floor((vec2(pixel) + 0.5) / large) + 0.5) * large), ivec2(f.output_size) - 1);
    }
    vec2 uv = (vec2(pixel) + 0.5) / f.output_size;
    vec3 c = light_at(f, pixel, large);
    // Gives back the detail that joining frames has softened.
    vec3 around = vec3(0);
    ivec2 end = ivec2(f.output_size) - 1;
    for (int i = 0; i < 4; i++) {
        ivec2 o = ivec2(i < 2 ? i * 2 - 1 : 0, i < 2 ? 0 : i * 2 - 5);
        around += large > 1.0 ? c : texelFetch(textures[f.resolved], clamp(pixel + o, ivec2(0), end), 0).rgb;
    }
    around *= 0.25;
    float a = luminance(c), b = luminance(around);
    float more = clamp((a - b) / max(min(a, b), 1e-3) * 0.35, -0.12, 0.12);
    c *= 1.0 + more;
    c = mix(c, look_level(f.bloom, SMOOTH_CLAMP, uv, FIRST).rgb, f.bloom_part * 0.35);
    float eye = exposed(push.meter.light, f.exposure);
    if (push.even > 0.0) eye *= evened(f, uv, luminance(c), push.meter.light);
    if (push.sparkle > 0.0) c += stars(f, pixel, large, eye) * push.sparkle;
    if (push.flare > 0.0) c += flares(f, uv, eye) * push.flare;
    c *= eye;
    c *= mix(vec3(1), f.warmth > 0.0 ? vec3(1.12, 1.0, 0.82) : vec3(0.86, 0.98, 1.16), abs(f.warmth));
    vec2 from_middle = (uv - 0.5) * vec2(f.output_size.x / f.output_size.y, 1.0);
    c *= mix(1.0, 1.0 / pow(1.0 + dot(from_middle, from_middle), 2.0), f.vignette);
    c = tones(c);
    c = pow(c / 0.18, vec3(f.contrast)) * 0.18;
    c = max(mix(vec3(luminance(c)), c, f.saturation), vec3(0));
    if (is_asked(f, own)) {
        Told t = Told(f.told);
        t.at[14] = vec4(clamp(for_screens(c), 0.0, 1.0) * f.fade, eye);
        t.at[15] = vec4(push.meter.light, texelFetch(textures[f.resolved], pixel, 0).rgb);
    }
    if (f.part == PART_BRIGHT) {
        imageStore(images[push.to], own, vec4(zone(luminance(c)), 1));
        return;
    }
    c = for_screens(c);
    float n = dither(uvec2(pixel), f.number) - 0.5;
    c += n * f.grain * 0.12 + n / 255.0;
    if (push.colors > 1.0) {
        const float order[16] = float[16](0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.);
        ivec2 at = ivec2((vec2(own) + 0.5) / large) & 3;
        c = floor(c * (push.colors - 1.0) + (order[at.x + at.y * 4] + 0.5) / 16.0) / (push.colors - 1.0);
    }
    imageStore(images[push.to], own, vec4(clamp(c, 0.0, 1.0) * f.fade, 1));
}
