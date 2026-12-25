//! Bindless single-pipeline vertex-pulling GLSL shaders for `aero-draw`.

pub const DRAW_VERT_GLSL: &str = r#"#version 460
#include "aero.glsl"

struct Item {
    vec4 rect;
    vec4 clip;
    vec4 color;
    vec4 color2;
    vec4 border_color;
    vec4 uv;
    vec4 radii;
    vec4 extra;
    vec4 xform;
    uvec4 meta;
};

layout(buffer_reference, scalar) readonly buffer Items { Item v[]; };
layout(push_constant, scalar) uniform Push {
    Items items;
    vec2 inv_viewport;
    uint depth_tex;
    uint pad;
} pc;

layout(location = 0) out vec2 out_px;
layout(location = 1) flat out uint out_idx;

void main() {
    uint idx = uint(gl_InstanceIndex);
    Item it = pc.items.v[idx];
    uint vid = uint(gl_VertexIndex);
    // Two CCW triangles covering [0,1]x[0,1].
    vec2 corners[6] = vec2[6](
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
        vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)
    );
    vec2 c = corners[vid];
    uint k = it.meta.x & 0xffu;
    float rot = it.xform.x;
    float sx = max(it.xform.y, 1e-4);
    float sy = max(it.xform.z, 1e-4);
    vec2 half_sz = it.rect.zw * 0.5;
    vec2 center = it.rect.xy + half_sz;
    float pad = (k == 1u) ? max(it.extra.w, 1.0) : ((k == 0u || k == 3u || k == 4u || k == 5u) ? 1.5 : 1.0);
    if (k == 2u || k == 10u) { pad = 0.0; }
    vec2 local = (c - 0.5) * (it.rect.zw + vec2(pad * 2.0));
    local *= vec2(sx, sy);
    float cs = cos(rot);
    float sn = sin(rot);
    vec2 px = center + vec2(local.x * cs - local.y * sn, local.x * sn + local.y * cs);
    // Intersect trivial axis-aligned bounds with screen NDC.
    vec2 ndc = px * pc.inv_viewport * 2.0 - 1.0;
    gl_Position = vec4(ndc, 0.5, 1.0);
    out_px = px;
    out_idx = idx;
}
"#;

pub const DRAW_FRAG_GLSL: &str = r#"#version 460
#include "aero.glsl"

struct Item {
    vec4 rect;
    vec4 clip;
    vec4 color;
    vec4 color2;
    vec4 border_color;
    vec4 uv;
    vec4 radii;
    vec4 extra;
    vec4 xform;
    uvec4 meta;
};

layout(buffer_reference, scalar) readonly buffer Items { Item v[]; };
layout(push_constant, scalar) uniform Push {
    Items items;
    vec2 inv_viewport;
    uint depth_tex;
    uint pad;
} pc;

layout(location = 0) in vec2 in_px;
layout(location = 1) flat in uint in_idx;
layout(location = 0) out vec4 out_color;

float corner_r(vec2 p, vec4 radii) {
    if (p.x >= 0.0) { return (p.y < 0.0) ? radii.y : radii.z; }
    return (p.y < 0.0) ? radii.x : radii.w;
}

float sd_rbox(vec2 p, vec2 half_sz, float r) {
    float rr = clamp(r, 0.0, min(half_sz.x, half_sz.y));
    vec2 q = abs(p) - half_sz + vec2(rr);
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

float sd_seg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

float sd_tri(vec2 p, vec2 p0, vec2 p1, vec2 p2) {
    vec2 e0 = p1 - p0, e1 = p2 - p1, e2 = p0 - p2;
    vec2 v0 = p - p0, v1 = p - p1, v2 = p - p2;
    vec2 pq0 = v0 - e0 * clamp(dot(v0, e0) / max(dot(e0, e0), 1e-6), 0.0, 1.0);
    vec2 pq1 = v1 - e1 * clamp(dot(v1, e1) / max(dot(e1, e1), 1e-6), 0.0, 1.0);
    vec2 pq2 = v2 - e2 * clamp(dot(v2, e2) / max(dot(e2, e2), 1e-6), 0.0, 1.0);
    float s = sign(e0.x * e2.y - e0.y * e2.x);
    vec2 d = min(min(
        vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
        vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
        vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

float nine_axis(float u, float sz, float b0, float b1, float u0, float u1) {
    float px = u * sz;
    if (px < b0 && b0 > 1e-4) { return (px / b0) * u0; }
    if (px > sz - b1 && b1 > 1e-4) { return 1.0 - u1 + ((px - (sz - b1)) / b1) * u1; }
    float mid = max(sz - b0 - b1, 1e-4);
    float t = clamp((px - b0) / mid, 0.0, 1.0);
    return u0 + t * (1.0 - u0 - u1);
}

vec4 eval_grad(Item it, vec2 uv, uint flags) {
    if ((flags & (1u << 17)) != 0u) {
        vec2 d = vec2(cos(it.extra.x), sin(it.extra.x));
        float t = clamp(dot(uv - vec2(0.5), d) + 0.5, 0.0, 1.0);
        return mix(it.color, it.color2, t);
    }
    if ((flags & (1u << 18)) != 0u) {
        float t = clamp(length(uv - it.extra.xy) / max(it.extra.z, 1e-4), 0.0, 1.0);
        return mix(it.color, it.color2, t);
    }
    return it.color;
}

void main() {
    Item it = pc.items.v[in_idx];
    uint flags = it.meta.x;
    uint k = flags & 0xffu;

    // Clip box test (in pixel coordinates matching aero-ui).
    if (in_px.x < it.clip.x || in_px.y < it.clip.y ||
        in_px.x > it.clip.x + it.clip.z || in_px.y > it.clip.y + it.clip.w) {
        discard;
    }
    // Optional reversed-Z scene depth test for 3D world labels and sprites.
    if ((flags & (1u << 16)) != 0u && pc.depth_tex != 0u) {
        float z_item = uintBitsToFloat(it.meta.w);
        float z_scene = texelFetch(textures[nonuniformEXT(pc.depth_tex)], ivec2(gl_FragCoord.xy), 0).r;
        if (z_item < z_scene) { discard; }
    }

    float rot = it.xform.x;
    float inv_sx = 1.0 / max(it.xform.y, 1e-4);
    float inv_sy = 1.0 / max(it.xform.z, 1e-4);
    float opacity = it.xform.w;
    vec2 half_sz = it.rect.zw * 0.5;
    vec2 center = it.rect.xy + half_sz;
    vec2 dp = in_px - center;
    float cs = cos(rot);
    float sn = sin(rot);
    vec2 p = vec2((dp.x * cs + dp.y * sn) * inv_sx, (-dp.x * sn + dp.y * cs) * inv_sy);
    vec2 uv = (p + half_sz) / max(it.rect.zw, vec2(1e-4));

    // Fast path for 2D game sprites (100k+ in <1 ms on RTX 4050).
    if (k == 2u) {
        vec2 suv = mix(it.uv.xy, it.uv.zw, uv);
        vec4 tex = look_level(it.meta.y, it.meta.z, suv, 0.0);
        vec4 c = tex * it.color;
        float a = c.a * opacity;
        if (a <= 0.0005) { discard; }
        out_color = vec4(c.rgb * a, a);
        return;
    }

    vec4 col = vec4(0.0);
    if (k == 1u) {
        // Soft drop shadow matching aero-ui::raster.
        float sd = sd_rbox(p, half_sz, corner_r(p, it.radii));
        float b = max(it.extra.w, 1.0);
        float t = clamp(sd / b + 0.15, 0.0, 1.0);
        float soft = (1.0 - t) * (1.0 - t);
        float a = soft * it.color.a * opacity;
        col = vec4(it.color.rgb, a);
    } else if (k == 0u || k == 3u || k == 4u || k == 5u) {
        float r = (k == 5u) ? min(half_sz.x, half_sz.y) : corner_r(p, it.radii);
        float sd = sd_rbox(p, half_sz, r);
        if (sd > 0.5) { discard; }
        float cov = clamp(0.5 - sd, 0.0, 1.0);
        vec4 fill;
        if (k == 4u) {
            float su = nine_axis(uv.x, max(it.rect.z, 1.0), it.radii.x, it.radii.y, it.extra.x, it.extra.z);
            float sv = nine_axis(uv.y, max(it.rect.w, 1.0), it.radii.z, it.radii.w, it.extra.y, it.extra.w);
            vec4 tex = look_level(it.meta.y, it.meta.z, vec2(su, sv), 0.0);
            vec4 tint = (it.color.a > 0.0) ? it.color : vec4(1.0);
            fill = tex * tint;
        } else if (k == 3u) {
            vec2 suv = mix(it.uv.xy, it.uv.zw, uv);
            vec4 tex = look_level(it.meta.y, it.meta.z, suv, 0.0);
            vec4 tint = (it.color.a > 0.0) ? it.color : vec4(1.0);
            fill = tex * tint;
        } else {
            fill = eval_grad(it, uv, flags);
        }
        float bw = (k == 4u) ? 0.0 : it.extra.w;
        vec4 base = fill;
        if (bw > 0.0) {
            float bt = clamp(sd + bw + 0.5, 0.0, 1.0);
            float ba = it.border_color.a * bt;
            float fa = fill.a * (1.0 - bt);
            float oa = ba + fa;
            base = (oa > 1e-5) ? vec4((it.border_color.rgb * ba + fill.rgb * fa) / oa, oa) : vec4(0.0);
        }
        col = vec4(base.rgb, base.a * cov * opacity);
    } else if (k == 6u) {
        // Antialiased SDF arc segment: radii = (start, sweep, thick, radius).
        float start = it.radii.x;
        float sweep = it.radii.y;
        float thick = max(it.radii.z, 1.0);
        float rad = it.radii.w;
        float ang = atan(p.y, p.x);
        float rel = mod(ang - start + 6.2831853, 6.2831853);
        float ring = abs(length(p) - rad) - thick * 0.5;
        float d = ring;
        if (rel > sweep && sweep < 6.283) {
            vec2 e0 = vec2(cos(start), sin(start)) * rad;
            vec2 e1 = vec2(cos(start + sweep), sin(start + sweep)) * rad;
            d = min(length(p - e0), length(p - e1)) - thick * 0.5;
        }
        float cov = clamp(0.5 - d, 0.0, 1.0);
        col = vec4(it.color.rgb, it.color.a * cov * opacity);
    } else if (k == 7u) {
        float d = sd_seg(in_px, it.uv.xy, it.uv.zw) - max(it.extra.w * 0.5, 0.5);
        float cov = clamp(0.5 - d, 0.0, 1.0);
        col = vec4(it.color.rgb, it.color.a * cov * opacity);
    } else if (k == 8u) {
        float d = sd_tri(in_px, it.uv.xy, it.uv.zw, it.radii.xy);
        float sw = it.radii.z;
        float cov = (sw > 0.0) ? clamp(0.5 - (abs(d) - sw * 0.5), 0.0, 1.0) : clamp(0.5 - d, 0.0, 1.0);
        col = vec4(it.color.rgb, it.color.a * cov * opacity);
    } else if (k == 9u) {
        // SDF glyph with fill, outline, glow, and optional soft shadow mode.
        vec2 suv = mix(it.uv.xy, it.uv.zw, uv);
        float sd = look_level(it.meta.y, it.meta.z, suv, 0.0).r;
        float w_aa = max(fwidth(sd) * 0.75, 0.03);
        if (it.extra.w > 0.5) {
            float blur = max(it.extra.y * 0.08, 0.08);
            float a = smoothstep(0.5 - blur, 0.5 + 0.05, sd);
            col = vec4(it.color.rgb, it.color.a * a * opacity);
        } else {
            float outline = clamp(it.extra.x * 0.055, 0.0, 0.25);
            float glow = clamp(it.extra.y * 0.055, 0.0, 0.35);
            float fill_a = smoothstep(0.5 - w_aa, 0.5 + w_aa, sd);
            vec3 rgb = it.color.rgb;
            float a = it.color.a * fill_a;
            if (outline > 0.0) {
                float out_a = smoothstep(0.5 - outline - w_aa, 0.5 - outline + w_aa, sd) * it.color2.a;
                float oa = a + out_a * (1.0 - a);
                if (oa > 1e-5) { rgb = (it.color.rgb * a + it.color2.rgb * out_a * (1.0 - a)) / oa; }
                a = oa;
            }
            if (glow > 0.0 && it.border_color.a > 0.001) {
                float edge = 0.5 - outline;
                float ga = smoothstep(edge - glow, edge, sd) * (1.0 - a) * it.border_color.a * 0.75;
                float oa = a + ga;
                if (oa > 1e-5) { rgb = (rgb * a + it.border_color.rgb * ga) / oa; }
                a = oa;
            }
            col = vec4(rgb, a * opacity);
        }
    } else if (k == 10u) {
        // Direct coverage glyph for exact aero-ui::BitmapTestFont parity.
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) { discard; }
        vec2 suv = mix(it.uv.xy, it.uv.zw, clamp(uv, vec2(0.001), vec2(0.999)));
        float cov = look_level(it.meta.y, it.meta.z, suv, 0.0).r;
        col = vec4(it.color.rgb, it.color.a * cov * opacity);
    }

    if (col.a <= 0.0005) { discard; }
    // Premultiplied alpha output matches aero-gpu's ONE / ONE_MINUS_SRC_ALPHA blend state.
    if ((flags & (1u << 19)) != 0u) {
        out_color = vec4(col.rgb * col.a, 0.0);
    } else {
        out_color = vec4(col.rgb * col.a, col.a);
    }
}
"#;
