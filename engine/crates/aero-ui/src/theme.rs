//! Visual styling primitives, gradients, nine-slice regions, transforms, and named-token themes.
use aero_math::{Vec2, Vec4};
use std::collections::BTreeMap;

/// Linear RGBA color stored as `[r, g, b, a]`.
pub type Color = Vec4;

/// Convert sRGB 8-bit color components to linear RGBA.
pub fn srgb(r: u8, g: u8, b: u8, a: u8) -> Color {
    let to_lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { aero_math::powf((s + 0.055) / 1.055, 2.4) }
    };
    Vec4::new(to_lin(r), to_lin(g), to_lin(b), a as f32 / 255.0)
}

/// Convert linear RGBA to clamped sRGB 8-bit bytes.
pub fn to_srgb8(c: Color) -> [u8; 4] {
    let to_s = |x: f32| {
        let l = x.clamp(0.0, 1.0);
        let s = if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * aero_math::powf(l, 1.0 / 2.4) - 0.055 };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [to_s(c.x), to_s(c.y), to_s(c.z), (c.w.clamp(0.0, 1.0) * 255.0).round() as u8]
}

/// Compositing blend mode emitted on draw commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Additive,
    Multiply,
    Screen,
}

/// Linear or radial gradient fill between two colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gradient {
    Linear { angle_rad: f32, start: Color, end: Color },
    Radial { center: Vec2, radius: f32, inner: Color, outer: Color },
}

/// Drop shadow emitted behind a node's quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub offset: Vec2,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// Nine-slice image metadata (corner insets in pixels and UV border fraction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSlice {
    pub image_id: u32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub uv_border: Vec4,
}

/// 2D local transform applied around the node center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub translate: Vec2,
    pub rotation: f32,
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self { translate: Vec2::ZERO, rotation: 0.0, scale: Vec2::ONE }
    }
}

/// What is different while a node is chosen by keys or pad. With any of them there is no ring around it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Focus {
    pub fill: Option<Color>,
    pub text: Option<Color>,
    pub border: Option<Color>,
    /// Of the letters on a button.
    pub size: Option<f32>,
}

/// Complete visual style attached to a UI node; optional token strings resolve via `Theme`.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub fill: Option<Color>,
    pub fill_token: Option<String>,
    pub gradient: Option<Gradient>,
    pub border_color: Color,
    pub border_token: Option<String>,
    pub border_width: f32,
    /// Corner radii in `[top_left, top_right, bottom_right, bottom_left]`.
    pub radii: [f32; 4],
    pub shadow: Option<Shadow>,
    pub backdrop_blur: f32,
    pub image: Option<(u32, Vec4)>,
    pub nine_slice: Option<NineSlice>,
    pub text_color: Color,
    pub text_token: Option<String>,
    pub transform: Transform2D,
    pub opacity: f32,
    pub blend: BlendMode,
    pub focus: Focus,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: None,
            fill_token: None,
            gradient: None,
            border_color: Vec4::ZERO,
            border_token: None,
            border_width: 0.0,
            radii: [0.0; 4],
            shadow: None,
            backdrop_blur: 0.0,
            image: None,
            nine_slice: None,
            text_color: Vec4::new(0.95, 0.96, 0.98, 1.0),
            text_token: None,
            transform: Transform2D::default(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            focus: Focus::default(),
        }
    }
}

impl Style {
    pub fn with_fill(mut self, color: Color) -> Self {
        self.fill = Some(color);
        self
    }
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.fill_token = Some(token.into());
        self
    }
    pub fn with_radius(mut self, r: f32) -> Self {
        self.radii = [r; 4];
        self
    }
    pub fn with_border(mut self, width: f32, color: Color) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }
}

/// Named design tokens for colors and scalar metrics (spacing, radii, font sizes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    pub name: String,
    pub colors: BTreeMap<String, Color>,
    pub metrics: BTreeMap<String, f32>,
}

impl Theme {
    /// Built-in high-contrast dark theme suitable for HUDs and game menus.
    pub fn dark() -> Self {
        let mut t = Self { name: "dark".into(), colors: BTreeMap::new(), metrics: BTreeMap::new() };
        t.colors.insert("bg".into(), srgb(13, 18, 28, 232));
        t.colors.insert("surface".into(), srgb(24, 32, 48, 240));
        t.colors.insert("surface.hover".into(), srgb(38, 49, 72, 248));
        t.colors.insert("surface.pressed".into(), srgb(18, 24, 37, 250));
        t.colors.insert("accent".into(), srgb(59, 130, 246, 255));
        t.colors.insert("accent.hover".into(), srgb(96, 165, 250, 255));
        t.colors.insert("accent.pressed".into(), srgb(37, 99, 235, 255));
        t.colors.insert("accent.warn".into(), srgb(245, 166, 35, 255));
        t.colors.insert("accent.danger".into(), srgb(220, 58, 66, 255));
        t.colors.insert("accent.ok".into(), srgb(52, 199, 121, 255));
        t.colors.insert("border".into(), srgb(100, 118, 148, 95));
        t.colors.insert("border.focus".into(), srgb(125, 190, 255, 255));
        t.colors.insert("text".into(), srgb(241, 245, 250, 255));
        t.colors.insert("text.muted".into(), srgb(154, 168, 192, 255));
        t.colors.insert("text.disabled".into(), srgb(112, 124, 146, 190));
        t.metrics.insert("radius.sm".into(), 6.0);
        t.metrics.insert("radius.md".into(), 10.0);
        t.metrics.insert("radius.lg".into(), 14.0);
        t.metrics.insert("space.xs".into(), 4.0);
        t.metrics.insert("space.sm".into(), 8.0);
        t.metrics.insert("space.md".into(), 16.0);
        t.metrics.insert("space.lg".into(), 24.0);
        t.metrics.insert("font.sm".into(), 13.0);
        t.metrics.insert("font.md".into(), 16.0);
        t.metrics.insert("font.lg".into(), 22.0);
        t.metrics.insert("font.title".into(), 28.0);
        t
    }

    /// Built-in light theme sharing identical token keys for instant theme swapping.
    pub fn light() -> Self {
        let mut t = Self::dark();
        t.name = "light".into();
        t.colors.insert("bg".into(), srgb(242, 245, 250, 245));
        t.colors.insert("surface".into(), srgb(255, 255, 255, 255));
        t.colors.insert("surface.hover".into(), srgb(228, 234, 244, 255));
        t.colors.insert("border".into(), srgb(180, 192, 210, 255));
        t.colors.insert("text".into(), srgb(20, 26, 36, 255));
        t.colors.insert("text.muted".into(), srgb(92, 106, 128, 255));
        t
    }

    pub fn color(&self, token: &str, fallback: Color) -> Color {
        self.colors.get(token).copied().unwrap_or(fallback)
    }

    pub fn metric(&self, token: &str, fallback: f32) -> f32 {
        self.metrics.get(token).copied().unwrap_or(fallback)
    }

    pub fn resolve_fill(&self, style: &Style) -> Option<Color> {
        if let Some(tok) = &style.fill_token {
            return Some(self.color(tok, style.fill.unwrap_or(Vec4::ZERO)));
        }
        style.fill
    }

    pub fn resolve_border(&self, style: &Style) -> Color {
        if let Some(tok) = &style.border_token {
            return self.color(tok, style.border_color);
        }
        style.border_color
    }

    pub fn resolve_text(&self, style: &Style) -> Color {
        if let Some(tok) = &style.text_token {
            return self.color(tok, style.text_color);
        }
        style.text_color
    }
}
