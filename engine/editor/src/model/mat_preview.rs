//! Pure-Rust PBR material preview ball renderer and curated look presets matching `aero-shape`.

use crate::model::parse::{EntityData, fmt_num, fmt_vec, parse_numbers};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatParams {
    pub color: [f32; 3],
    pub roughness: f32,
    pub metal: f32,
    pub clear: f32,
    pub coat: f32,
    pub fuzz: f32,
    pub waxy: f32,
    pub glow: f32,
}

impl Default for MatParams {
    fn default() -> Self {
        Self {
            color: [0.8, 0.8, 0.8],
            roughness: 0.6,
            metal: 0.0,
            clear: 0.0,
            coat: 0.0,
            fuzz: 0.0,
            waxy: 0.0,
            glow: 0.0,
        }
    }
}

impl MatParams {
    pub fn from_entity(ent: &EntityData) -> Self {
        let mut p = Self::default();
        if let Some(m) = ent.components.get("material") {
            if let Some(s) = m.get("color") {
                let v = parse_numbers(s, 3);
                p.color = [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)];
            }
            if let Some(s) = m.get("roughness") { p.roughness = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
            if let Some(s) = m.get("metal") { p.metal = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
            if let Some(s) = m.get("clear") { p.clear = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
            if let Some(s) = m.get("coat") { p.coat = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
            if let Some(s) = m.get("fuzz") { p.fuzz = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
            if let Some(s) = m.get("waxy") { p.waxy = parse_numbers(s, 1)[0].clamp(0.0, 1.0); }
        }
        if let Some(md) = ent.components.get("model") {
            if let Some(s) = md.get("glow") { p.glow = parse_numbers(s, 1)[0].clamp(0.0, 100.0); }
        }
        p
    }

    pub fn cache_key(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for f in [
            self.color[0], self.color[1], self.color[2],
            self.roughness, self.metal, self.clear, self.coat, self.fuzz, self.waxy, self.glow,
        ] {
            let q = (f * 200.0).round() as i64 as u64;
            h = (h ^ q).wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    /// Generates one `set` command applying this preset onto `entity.material`.
    pub fn apply_cmd(&self, entity: &str) -> String {
        let c = fmt_vec(&self.color);
        format!(
            "set {entity}.material color={c} roughness={} metal={} clear={} coat={} fuzz={} waxy={}",
            fmt_num(self.roughness),
            fmt_num(self.metal),
            fmt_num(self.clear),
            fmt_num(self.coat),
            fmt_num(self.fuzz),
            fmt_num(self.waxy),
        )
    }
}

pub struct LookPreset {
    pub name: &'static str,
    pub params: MatParams,
}

const fn p(r: f32, g: f32, b: f32, rough: f32, metal: f32, clear: f32, coat: f32, fuzz: f32, waxy: f32, glow: f32) -> MatParams {
    MatParams { color: [r, g, b], roughness: rough, metal, clear, coat, fuzz, waxy, glow }
}

/// Curated presets matching `crates/aero-shape/src/look.rs` (sRGB-ish visual display colors).
pub const LOOK_PRESETS: [LookPreset; 24] = [
    LookPreset { name: "oak",         params: p(0.66, 0.51, 0.34, 0.65, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "wood_dark",   params: p(0.36, 0.24, 0.17, 0.60, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "stone",       params: p(0.56, 0.55, 0.53, 0.85, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "concrete",    params: p(0.66, 0.65, 0.63, 0.90, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "brick",       params: p(0.60, 0.33, 0.24, 0.85, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "plaster",     params: p(0.86, 0.83, 0.77, 0.90, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "sand",        params: p(0.77, 0.66, 0.50, 0.95, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "snow",        params: p(0.92, 0.95, 0.98, 0.78, 0.0, 0.0, 0.0, 0.0, 0.35, 0.0) },
    LookPreset { name: "grass",       params: p(0.35, 0.52, 0.24, 0.88, 0.0, 0.0, 0.0, 0.15, 0.4, 0.0) },
    LookPreset { name: "steel",       params: p(0.75, 0.76, 0.77, 0.28, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "chrome",      params: p(0.86, 0.87, 0.89, 0.06, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "iron",        params: p(0.54, 0.53, 0.52, 0.50, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "copper",      params: p(0.95, 0.66, 0.53, 0.28, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "brass",       params: p(0.91, 0.74, 0.44, 0.28, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "gold",        params: p(0.99, 0.82, 0.46, 0.18, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "car_paint",   params: p(0.68, 0.10, 0.10, 0.42, 0.6, 0.0, 1.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "varnish",     params: p(0.54, 0.34, 0.20, 0.48, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "velvet",      params: p(0.45, 0.08, 0.22, 0.96, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0) },
    LookPreset { name: "leather",     params: p(0.42, 0.26, 0.16, 0.55, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "rubber",      params: p(0.14, 0.14, 0.15, 0.85, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "marble",      params: p(0.90, 0.88, 0.85, 0.20, 0.0, 0.0, 0.0, 0.0, 0.35, 0.0) },
    LookPreset { name: "jade",        params: p(0.28, 0.64, 0.42, 0.24, 0.0, 0.0, 0.0, 0.0, 0.72, 0.0) },
    LookPreset { name: "glass",       params: p(0.92, 0.97, 0.98, 0.06, 0.0, 0.92, 0.0, 0.0, 0.0, 0.0) },
    LookPreset { name: "neon",        params: p(0.20, 0.84, 1.00, 0.35, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0) },
];

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = dot3(v, v).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

#[inline]
fn ggx(ndh: f32, rough: f32) -> f32 {
    let a = (rough * rough).max(0.02);
    let a2 = a * a;
    let d = ndh * ndh * (a2 - 1.0) + 1.0;
    a2 / (std::f32::consts::PI * d * d).max(1e-5)
}

#[inline]
fn srgb_u8(linear: f32) -> u8 {
    let c = (linear / (1.0 + linear * 0.72)).clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Renders a physically inspired material preview sphere into straight RGBA8 pixels.
pub fn render_sphere_rgba(m: &MatParams, size: u32) -> Vec<u8> {
    let n = size.max(16) as usize;
    let mut out = vec![0u8; n * n * 4];
    let inv = 2.0 / n as f32;
    let l_key = norm3([-0.55, 0.65, 0.58]);
    let l_fill = norm3([0.70, 0.25, 0.45]);
    let l_back = norm3([0.25, -0.35, -0.88]);
    let v = [0.0, 0.0, 1.0];
    let h_key = norm3([l_key[0] + v[0], l_key[1] + v[1], l_key[2] + v[2]]);
    let h_fill = norm3([l_fill[0] + v[0], l_fill[1] + v[1], l_fill[2] + v[2]]);

    // Convert input sRGB color to linear for shading.
    let base = [m.color[0].powf(2.2), m.color[1].powf(2.2), m.color[2].powf(2.2)];
    let rough = m.roughness.clamp(0.04, 1.0);
    let metal = m.metal.clamp(0.0, 1.0);
    let clear = m.clear.clamp(0.0, 1.0);
    let coat = m.coat.clamp(0.0, 1.0);
    let fuzz = m.fuzz.clamp(0.0, 1.0);
    let waxy = m.waxy.clamp(0.0, 1.0);

    for py in 0..n {
        let ny = 1.0 - (py as f32 + 0.5) * inv;
        for px in 0..n {
            let nx = (px as f32 + 0.5) * inv - 1.0;
            let r2 = nx * nx + ny * ny;
            let idx = (py * n + px) * 4;

            // Checkerboard backdrop for clear/glass materials, calm dark well otherwise.
            let chk = ((px / (n / 8).max(2)) + (py / (n / 8).max(2))) % 2 == 0;
            let bg = if clear > 0.05 {
                if chk { [0.08, 0.10, 0.13] } else { [0.03, 0.04, 0.06] }
            } else {
                let vg = (1.0 - (r2 * 0.35)).clamp(0.55, 1.0);
                [0.014 * vg, 0.018 * vg, 0.025 * vg]
            };

            let radius = 0.84_f32;
            let rr = r2 / (radius * radius);
            if rr > 1.03 {
                out[idx] = srgb_u8(bg[0]);
                out[idx + 1] = srgb_u8(bg[1]);
                out[idx + 2] = srgb_u8(bg[2]);
                out[idx + 3] = 255;
                continue;
            }
            // Anti-aliased outer edge.
            let edge = ((1.03 - rr) / 0.06).clamp(0.0, 1.0);
            let sx = nx / radius;
            let sy = ny / radius;
            let sz = (1.0 - (sx * sx + sy * sy)).max(0.0).sqrt();
            let nrm = [sx, sy, sz];

            let ndv = sz.max(0.0);
            let ndl_k = dot3(nrm, l_key).max(0.0);
            let ndl_f = dot3(nrm, l_fill).max(0.0);
            let ndh_k = dot3(nrm, h_key).max(0.0);
            let ndh_f = dot3(nrm, h_fill).max(0.0);

            let f0 = [
                0.04 * (1.0 - metal) + base[0] * metal,
                0.04 * (1.0 - metal) + base[1] * metal,
                0.04 * (1.0 - metal) + base[2] * metal,
            ];
            let fres = (1.0 - ndv).powf(5.0);
            let spec_k = ggx(ndh_k, rough) * ndl_k * 0.55;
            let spec_f = ggx(ndh_f, rough.max(0.18)) * ndl_f * 0.16;

            // Environment reflection approximation (warm horizon, cool zenith, dark floor).
            let ry = 2.0 * ndv * sy;
            let env_t = (ry * 0.5 + 0.5).clamp(0.0, 1.0);
            let env_r = 0.08 + 0.45 * env_t * env_t + 0.18 * (1.0 - (ry * 3.0).abs()).max(0.0);
            let env_g = 0.10 + 0.55 * env_t * env_t + 0.16 * (1.0 - (ry * 3.0).abs()).max(0.0);
            let env_b = 0.14 + 0.80 * env_t + 0.10 * (1.0 - (ry * 3.0).abs()).max(0.0);
            let refl_w = (1.0 - rough * 0.72).clamp(0.08, 1.0);

            // Coat (sharp clear specular lobe on top).
            let coat_spec = if coat > 0.01 { ggx(ndh_k, 0.06) * ndl_k * 0.6 * coat } else { 0.0 };
            let coat_env = coat * (0.06 + 0.85 * fres) * 0.9;

            // Velvet / cloth grazing sheen.
            let sheen = fuzz * (1.0 - ndv).powf(3.2) * (0.35 + 0.65 * ndl_k);

            // Waxy subsurface wrap lighting + backlight glow.
            let wrap = ((dot3(nrm, l_key) + 0.45 * waxy) / (1.0 + 0.45 * waxy)).max(0.0);
            let back = (dot3(nrm, l_back).max(0.0).powf(2.0)) * waxy * 0.75;

            let diff_k = if waxy > 0.01 { wrap } else { ndl_k } * 1.15;
            let diff_f = ndl_f * 0.35;
            let diff_amb = 0.16 + 0.12 * sy;
            let diff_scale = (1.0 - metal) * (1.0 - clear * 0.82);

            let mut col = [0.0_f32; 3];
            for c in 0..3 {
                let fc = f0[c] + (1.0 - f0[c]) * fres;
                let diffuse = base[c] * diff_scale * (diff_k + diff_f + diff_amb + back * 1.2);
                let specular = fc * (spec_k * 2.2 + spec_f * 1.4 + [env_r, env_g, env_b][c] * refl_w * 0.9);
                let clearcoat = coat_spec + coat_env * [env_r, env_g, env_b][c];
                let velvet = sheen * (0.55 + 0.45 * base[c]);
                let refr_bg = bg[c] * clear * (1.0 - fres * 0.65) * (0.35 + 0.65 * base[c]);
                let emissive = base[c] * m.glow.min(4.0) * 0.45;
                let s = diffuse + specular + clearcoat + velvet + refr_bg + emissive;
                col[c] = bg[c] * (1.0 - edge) + s * edge;
            }

            out[idx] = srgb_u8(col[0]);
            out[idx + 1] = srgb_u8(col[1]);
            out[idx + 2] = srgb_u8(col[2]);
            out[idx + 3] = 255;
        }
    }
    out
}
