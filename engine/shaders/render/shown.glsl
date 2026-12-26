// Colours as a screen shows them, and the light that makes them.
// The light that `finish.comp` turns into this colour of the screen: its steps backwards.
vec3 shown_as(vec3 c) {
    c = pow(clamp(c, 0.0, 0.985), vec3(1.0 / 2.2));
    const mat3 into = mat3(0.842479062, 0.0423282423, 0.0423756950, 0.0784335999, 0.878468636, 0.0784336, 0.0792237451, 0.0791661274, 0.879142973);
    const mat3 out_of = mat3(1.19687900, -0.0528968517, -0.0529716355, -0.0980208811, 1.15190312, -0.0980434501, -0.0990297440, -0.0989611768, 1.15107367);
    c = into * c;
    float grey = luminance(c);
    vec3 y = pow(max(grey + (c - grey) / 1.12, vec3(0)), vec3(1.0 / 1.18)), r = sqrt(y);
    // A guess, and then Newton's steps to where the curve has this height.
    vec3 x = clamp(((((6.9297 * r - 17.6014) * r + 17.7767) * r - 9.0446) * r + 2.9934) * r - 0.0971, vec3(0), vec3(1));
    for (int i = 0; i < 2; i++) {
        vec3 f = (((((15.5 * x - 40.14) * x + 31.96) * x - 6.868) * x + 0.4298) * x + 0.1191) * x - 0.00232;
        vec3 d = ((((93.0 * x - 200.7) * x + 127.84) * x - 20.604) * x + 0.8596) * x + 0.1191;
        x = clamp(x - (f - y) / max(d, vec3(0.05)), vec3(0), vec3(1));
    }
    return out_of * exp2(x * 16.5 - 12.47393);
}

vec3 to_light(vec3 c) { return mix(c / 12.92, pow(max((c + 0.055) / 1.055, vec3(0)), vec3(2.4)), step(vec3(0.04045), c)); }
vec3 to_screen(vec3 c) { return mix(c * 12.92, 1.055 * pow(max(c, vec3(0)), vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c)); }
