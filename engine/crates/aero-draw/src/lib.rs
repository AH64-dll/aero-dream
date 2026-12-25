//! Single-pass, single-pipeline, bindless GPU 2D renderer for shapes, SDF text, sprites, and UI.
//!
//! Uses vertex pulling over a single ordered buffer of `DrawItem`s so thousands of mixed
//! rounded boxes, shadows, gradients, arcs, lines, triangles, images, nine-slices, SDF glyphs,
//! and 100,000+ sprites render in exact order in one draw call.
pub mod gpu;
pub mod sdf_font;
pub mod shaders;
pub mod ui_bridge;

pub use gpu::Draw2d;
pub use sdf_font::{BitmapAtlas, SdfFont, TestSdfFont};
pub use ui_bridge::{push_ui_list, push_ui_list_with_font};

use aero_math::{Mat4, Vec2, Vec3, Vec4};

/// Primitive type encoded into `DrawItem::meta[0]`.
pub mod kind {
    pub const QUAD: u32 = 0;
    pub const SHADOW: u32 = 1;
    pub const SPRITE: u32 = 2;
    pub const IMAGE: u32 = 3;
    pub const NINE_SLICE: u32 = 4;
    pub const CIRCLE: u32 = 5;
    pub const ARC: u32 = 6;
    pub const LINE: u32 = 7;
    pub const TRIANGLE: u32 = 8;
    pub const GLYPH_SDF: u32 = 9;
    pub const GLYPH_COV: u32 = 10;
    pub const FLAG_DEPTH: u32 = 1 << 16;
    pub const FLAG_GRAD_LINEAR: u32 = 1 << 17;
    pub const FLAG_GRAD_RADIAL: u32 = 1 << 18;
    pub const FLAG_ADDITIVE: u32 = 1 << 19;
    pub const FLAG_MULTIPLY: u32 = 1 << 20;
    pub const FLAG_SCREEN: u32 = 1 << 21;
    pub const FLAG_UNDERLINE: u32 = 1 << 22;
}

/// GPU-ready 160-byte draw item (10 x `vec4`, scalar layout).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawItem {
    /// `[x, y, w, h]` in viewport pixels.
    pub rect: [f32; 4],
    /// `[x, y, w, h]` clip box in viewport pixels.
    pub clip: [f32; 4],
    /// Primary linear RGBA color (fill, tint, or gradient start).
    pub color: [f32; 4],
    /// Secondary linear RGBA color (gradient end, outline, or glow color).
    pub color2: [f32; 4],
    /// Linear RGBA border color (or SDF shadow color).
    pub border_color: [f32; 4],
    /// `[u0, v0, u1, v1]` or line `[x0, y0, x1, y1]` or triangle `[x0, y0, x1, y1]`.
    pub uv: [f32; 4],
    /// Corner radii `[tl, tr, br, bl]`, arc `[start, sweep, thick, 0]`, tri `[x2, y2, stroke, fill]`,
    /// or nine-slice pixel insets `[left, right, top, bottom]`.
    pub radii: [f32; 4],
    /// Gradient `[angle_or_cx, cy, radius, border_or_blur]`, nine-slice `uv_border`,
    /// or SDF `[outline_w, glow_w, shadow_dx, shadow_dy]`.
    pub extra: [f32; 4],
    /// `[rotation_rad, scale_x, scale_y, opacity]`.
    pub xform: [f32; 4],
    /// `[kind_and_flags, tex_id, sampler_id, aux_bits]`.
    pub meta: [u32; 4],
}

/// Styled SDF text configuration supporting outline, glow, and drop shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub color: [f32; 4],
    pub outline_color: [f32; 4],
    pub outline_width: f32,
    pub glow_color: [f32; 4],
    pub glow_width: f32,
    pub shadow_color: [f32; 4],
    pub shadow_offset: [f32; 2],
    pub shadow_blur: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            size: 18.0,
            color: [0.95, 0.96, 0.98, 1.0],
            outline_color: [0.02, 0.03, 0.05, 0.9],
            outline_width: 0.0,
            glow_color: [0.3, 0.7, 1.0, 0.0],
            glow_width: 0.0,
            shadow_color: [0.0, 0.0, 0.0, 0.0],
            shadow_offset: [1.5, 2.0],
            shadow_blur: 2.0,
        }
    }
}

/// High-level 2D sprite command for games (100,000+ sprites in one draw call).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub pos: Vec2,
    pub size: Vec2,
    pub origin: Vec2,
    pub rotation: f32,
    pub layer: i32,
    pub texture: u32,
    pub sampler: u32,
    pub uv: [f32; 4],
    pub color: [f32; 4],
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            pos: Vec2::ZERO,
            size: Vec2::splat(32.0),
            origin: Vec2::splat(0.5),
            rotation: 0.0,
            layer: 0,
            texture: 0,
            sampler: 1,
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [1.0; 4],
        }
    }
}

/// Ordered CPU-side command list flushed to the GPU in a single draw call.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub items: Vec<DrawItem>,
    pub default_clip: [f32; 4],
    pub white_tex: u32,
    pub default_font_tex: u32,
}

impl Batch {
    pub fn new(width: f32, height: f32, white_tex: u32, default_font_tex: u32) -> Self {
        Self {
            items: Vec::new(),
            default_clip: [0.0, 0.0, width, height],
            white_tex,
            default_font_tex,
        }
    }

    pub fn clear(&mut self, width: f32, height: f32) {
        self.items.clear();
        self.default_clip = [0.0, 0.0, width, height];
    }

    pub fn push_box(
        &mut self,
        rect: [f32; 4],
        radii: [f32; 4],
        color: [f32; 4],
        border_w: f32,
        border_color: [f32; 4],
    ) {
        self.items.push(DrawItem {
            rect,
            clip: self.default_clip,
            color,
            border_color,
            radii,
            extra: [0.0, 0.0, 0.0, border_w],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::QUAD, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_shadow(&mut self, rect: [f32; 4], radii: [f32; 4], blur: f32, color: [f32; 4]) {
        self.items.push(DrawItem {
            rect,
            clip: self.default_clip,
            color,
            radii,
            extra: [0.0, 0.0, 0.0, blur],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::SHADOW, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_gradient_box(
        &mut self,
        rect: [f32; 4],
        radii: [f32; 4],
        start: [f32; 4],
        end: [f32; 4],
        angle_rad: f32,
        border_w: f32,
        border_color: [f32; 4],
    ) {
        self.items.push(DrawItem {
            rect,
            clip: self.default_clip,
            color: start,
            color2: end,
            border_color,
            radii,
            extra: [angle_rad, 0.0, 0.0, border_w],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::QUAD | kind::FLAG_GRAD_LINEAR, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_circle(&mut self, center: Vec2, radius: f32, color: [f32; 4], border_w: f32, border_col: [f32; 4]) {
        self.items.push(DrawItem {
            rect: [center.x - radius, center.y - radius, radius * 2.0, radius * 2.0],
            clip: self.default_clip,
            color,
            border_color: border_col,
            radii: [radius; 4],
            extra: [0.0, 0.0, 0.0, border_w],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::CIRCLE, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_arc(&mut self, center: Vec2, radius: f32, start_rad: f32, sweep_rad: f32, thick: f32, color: [f32; 4]) {
        let ext = radius + thick * 0.5 + 2.0;
        self.items.push(DrawItem {
            rect: [center.x - ext, center.y - ext, ext * 2.0, ext * 2.0],
            clip: self.default_clip,
            color,
            radii: [start_rad, sweep_rad, thick, radius],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::ARC, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_line(&mut self, a: Vec2, b: Vec2, thickness: f32, color: [f32; 4]) {
        let pad = thickness * 0.5 + 2.0;
        let min_x = a.x.min(b.x) - pad;
        let min_y = a.y.min(b.y) - pad;
        let max_x = a.x.max(b.x) + pad;
        let max_y = a.y.max(b.y) + pad;
        self.items.push(DrawItem {
            rect: [min_x, min_y, max_x - min_x, max_y - min_y],
            clip: self.default_clip,
            color,
            uv: [a.x, a.y, b.x, b.y],
            extra: [0.0, 0.0, 0.0, thickness],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::LINE, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_triangle(&mut self, p0: Vec2, p1: Vec2, p2: Vec2, color: [f32; 4], stroke_w: f32) {
        let pad = stroke_w * 0.5 + 2.0;
        let min_x = p0.x.min(p1.x).min(p2.x) - pad;
        let min_y = p0.y.min(p1.y).min(p2.y) - pad;
        let max_x = p0.x.max(p1.x).max(p2.x) + pad;
        let max_y = p0.y.max(p1.y).max(p2.y) + pad;
        self.items.push(DrawItem {
            rect: [min_x, min_y, max_x - min_x, max_y - min_y],
            clip: self.default_clip,
            color,
            uv: [p0.x, p0.y, p1.x, p1.y],
            radii: [p2.x, p2.y, stroke_w, 1.0],
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::TRIANGLE, self.white_tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_image(&mut self, rect: [f32; 4], tex: u32, uv: [f32; 4], radii: [f32; 4], tint: [f32; 4]) {
        self.items.push(DrawItem {
            rect,
            clip: self.default_clip,
            color: tint,
            uv,
            radii,
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::IMAGE, tex, 1, 0],
            ..Default::default()
        });
    }

    pub fn push_sprite(&mut self, s: &Sprite) {
        let tex = if s.texture == 0 { self.white_tex } else { s.texture };
        let ox = s.pos.x - s.size.x * s.origin.x;
        let oy = s.pos.y - s.size.y * s.origin.y;
        self.items.push(DrawItem {
            rect: [ox, oy, s.size.x, s.size.y],
            clip: self.default_clip,
            color: s.color,
            uv: s.uv,
            xform: [s.rotation, 1.0, 1.0, 1.0],
            meta: [kind::SPRITE, tex, s.sampler, 0],
            ..Default::default()
        });
    }

    /// Sort and append sprites in layer order (ascending layer draws back-to-front).
    pub fn push_sprites_sorted(&mut self, sprites: &mut [Sprite]) {
        sprites.sort_by_key(|s| s.layer);
        self.items.reserve(sprites.len());
        for s in sprites.iter() {
            self.push_sprite(s);
        }
    }

    /// Emit SDF text supporting outline, glow, and drop shadow through any `SdfFont`.
    pub fn push_text(&mut self, font: &dyn SdfFont, tex_id: u32, text: &str, pos: Vec2, style: &TextStyle) {
        let mut cursor_x = pos.x;
        let pad = (style.outline_width + style.glow_width + 3.0).max(2.0);
        for ch in text.chars() {
            let g = font.glyph_sdf(ch, style.size);
            let gx = cursor_x + g.offset_x;
            let gy = pos.y + g.offset_y;
            if style.shadow_color[3] > 0.001 && g.w > 0.0 {
                self.items.push(DrawItem {
                    rect: [gx + style.shadow_offset[0] - pad, gy + style.shadow_offset[1] - pad, g.w + pad * 2.0, g.h + pad * 2.0],
                    clip: self.default_clip,
                    color: style.shadow_color,
                    uv: g.uv,
                    radii: [pad / (g.w + pad * 2.0).max(1.0), pad / (g.h + pad * 2.0).max(1.0), 0.0, 0.0],
                    extra: [0.0, style.shadow_blur.max(1.0), 0.0, 1.0],
                    xform: [0.0, 1.0, 1.0, 1.0],
                    meta: [kind::GLYPH_SDF, tex_id, 1, 0],
                    ..Default::default()
                });
            }
            if g.w > 0.0 {
                self.items.push(DrawItem {
                    rect: [gx - pad, gy - pad, g.w + pad * 2.0, g.h + pad * 2.0],
                    clip: self.default_clip,
                    color: style.color,
                    color2: if style.outline_width > 0.0 { style.outline_color } else { style.glow_color },
                    border_color: style.glow_color,
                    uv: g.uv,
                    radii: [pad / (g.w + pad * 2.0).max(1.0), pad / (g.h + pad * 2.0).max(1.0), 0.0, 0.0],
                    extra: [style.outline_width, style.glow_width, 0.0, 0.0],
                    xform: [0.0, 1.0, 1.0, 1.0],
                    meta: [kind::GLYPH_SDF, tex_id, 1, 0],
                    ..Default::default()
                });
            }
            cursor_x += g.advance;
        }
    }

    /// Project a 3D world point through `view_proj` (returns `(screen_px, ndc_depth)` if in front).
    pub fn project_world(view_proj: &Mat4, world: Vec3, viewport: Vec2) -> Option<(Vec2, f32)> {
        let clip = *view_proj * Vec4::new(world.x, world.y, world.z, 1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let inv_w = 1.0 / clip.w;
        let ndc_x = clip.x * inv_w;
        let ndc_y = clip.y * inv_w;
        let ndc_z = clip.z * inv_w;
        if !(0.0..=1.0).contains(&ndc_z) {
            return None;
        }
        let sx = (ndc_x * 0.5 + 0.5) * viewport.x;
        let sy = (ndc_y * 0.5 + 0.5) * viewport.y;
        Some((Vec2::new(sx, sy), ndc_z))
    }

    /// Push a world-space sprite occluded by the pass's optional reversed-Z depth image.
    pub fn push_world_sprite(&mut self, view_proj: &Mat4, world: Vec3, viewport: Vec2, mut s: Sprite) {
        let Some((px, z)) = Self::project_world(view_proj, world, viewport) else { return };
        s.pos = px;
        self.push_sprite(&s);
        let item = self.items.last_mut().unwrap();
        item.meta[0] |= kind::FLAG_DEPTH;
        item.meta[3] = z.to_bits();
    }

    /// Push a world-space SDF label occluded by the pass's optional reversed-Z depth image.
    pub fn push_world_label(
        &mut self,
        view_proj: &Mat4,
        world: Vec3,
        viewport: Vec2,
        font: &dyn SdfFont,
        tex_id: u32,
        text: &str,
        style: &TextStyle,
    ) {
        let Some((px, z)) = Self::project_world(view_proj, world, viewport) else { return };
        let w: f32 = text.chars().map(|c| font.glyph_sdf(c, style.size).advance).sum();
        let start_len = self.items.len();
        self.push_text(font, tex_id, text, Vec2::new(px.x - w * 0.5, px.y - style.size * 0.5), style);
        for item in &mut self.items[start_len..] {
            item.meta[0] |= kind::FLAG_DEPTH;
            item.meta[3] = z.to_bits();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::{Mat4, Vec2, Vec3};

    #[test]
    fn batch_shapes_sort_text_and_world_projection() {
        let mut batch = Batch::new(1280.0, 720.0, 1, 3);
        batch.push_box([10.0, 20.0, 100.0, 50.0], [1.0; 4], [6.0; 4], 2.0, [0.2; 4]);
        batch.push_shadow([10.0, 20.0, 100.0, 50.0], [6.0; 4], 12.0, [0.0, 0.0, 0.0, 0.5]);
        batch.push_gradient_box([0.0, 0.0, 80.0, 40.0], [1.0; 4], [0.0; 4], [4.0; 4], 0.5, 0.0, [0.0; 4]);
        batch.push_circle(Vec2::new(60.0, 60.0), 20.0, [1.0; 4], 2.0, [0.0; 4]);
        batch.push_arc(Vec2::new(60.0, 60.0), 24.0, 0.0, 1.5, 4.0, [1.0; 4]);
        batch.push_line(Vec2::new(0.0, 0.0), Vec2::new(40.0, 30.0), 3.0, [1.0; 4]);
        batch.push_triangle(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(5.0, 10.0), [1.0; 4], 0.0);
        batch.push_image([0.0, 0.0, 32.0, 32.0], 2, [0.0, 0.0, 1.0, 1.0], [0.0; 4], [1.0; 4]);
        let mut sprites = [
            Sprite { pos: Vec2::new(5.0, 5.0), size: Vec2::new(16.0, 16.0), layer: 2, ..Default::default() },
            Sprite { pos: Vec2::new(1.0, 2.0), size: Vec2::new(16.0, 16.0), layer: -1, ..Default::default() },
        ];
        batch.push_sprites_sorted(&mut sprites);
        assert_eq!(sprites[0].layer, -1);

        let font = TestSdfFont::new(32);
        let style = TextStyle { outline_width: 1.0, glow_width: 1.0, shadow_color: [0.0, 0.0, 0.0, 0.6], ..Default::default() };
        batch.push_text(&font, 3, "HI", Vec2::new(10.0, 10.0), &style);
        let vp = Mat4::IDENTITY;
        assert!(Batch::project_world(&vp, Vec3::new(0.0, 0.0, 0.5), Vec2::new(1280.0, 720.0)).is_some());
        assert!(Batch::project_world(&vp, Vec3::new(0.0, 0.0, 1.5), Vec2::new(1280.0, 720.0)).is_none());
        batch.push_world_label(&vp, Vec3::new(0.0, 0.0, 0.5), Vec2::new(1280.0, 720.0), &font, 3, "A", &style);
        assert!(batch.items.len() >= 14);
        assert_eq!(std::mem::size_of::<DrawItem>(), 160);
    }

    #[test]
    fn draw_shaders_compile_and_validate() {
        let aero = include_str!("../../../shaders/aero.glsl");
        let inc = |path: &str, _from: &str, _sys: bool| -> Result<String, String> {
            if path == "aero.glsl" { Ok(aero.into()) } else { Err(format!("missing {path}")) }
        };
        let opts = aero_shader::Options::default();
        let vs = aero_shader::compile(shaders::DRAW_VERT_GLSL, "draw2d.vert", aero_shader::Stage::Vertex, &opts, Some(&inc))
            .expect("compile vert");
        let fs = aero_shader::compile(shaders::DRAW_FRAG_GLSL, "draw2d.frag", aero_shader::Stage::Fragment, &opts, Some(&inc))
            .expect("compile frag");
        aero_shader::validate(&vs.spirv).expect("validate vert");
        aero_shader::validate(&fs.spirv).expect("validate frag");
    }
}
