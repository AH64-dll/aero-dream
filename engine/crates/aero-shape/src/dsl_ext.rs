//! Extra shape helpers (`wedge`, `prism`, `mirror_mesh`, `repeat_*`) and DSL metadata types.
use crate::mesh::ShapeMesh;
use crate::primitives::{cylinder, extrude_polygon};
use aero_math::{cos, sin, Affine, Quat, Vec2, Vec3, TAU};
use std::fmt;

/// Named sub-part and material range inside a [`NamedShape`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapePart {
    pub name: String,
    pub material: String,
    pub tri_start: usize,
    pub tri_count: usize,
}

/// Mesh paired with named material/part metadata returned by [`crate::shape`].
#[derive(Clone, Debug, Default)]
pub struct NamedShape {
    pub mesh: ShapeMesh,
    pub parts: Vec<ShapePart>,
}

impl NamedShape {
    /// Both in one.
    pub(crate) fn with(mut self, other: NamedShape) -> NamedShape {
        let first = self.mesh.tri_count();
        self.mesh.merge(&other.mesh);
        self.parts.extend(other.parts.into_iter().map(|p| ShapePart { tri_start: p.tri_start + first, ..p }));
        self
    }
}

/// Structured DSL parse/evaluation error pinpointing byte offset, line, and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeError {
    pub message: String,
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

impl ShapeError {
    pub fn at(src: &str, offset: usize, message: impl Into<String>) -> Self {
        let clamped = offset.min(src.len());
        let mut line = 1usize;
        let mut col = 1usize;
        for b in src.as_bytes()[..clamped].iter().copied() {
            if b == b'\n' { line += 1; col = 1; } else { col += 1; }
        }
        Self { message: message.into(), offset: clamped, line, column: col }
    }
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            1 => write!(f, "at letter {}: {}", self.column, self.message),
            line => write!(f, "line {line}, letter {}: {}", self.column, self.message),
        }
    }
}

impl std::error::Error for ShapeError {}

/// Closed right-triangular wedge centered around origin (`width` X, `height` Y, `depth` Z).
pub fn wedge(width: f32, height: f32, depth: f32) -> ShapeMesh {
    let hw = width.abs().max(0.02) * 0.5;
    let hh = height.abs().max(0.02) * 0.5;
    let d = depth.abs().max(0.02);
    let prof = [Vec2::new(-hw, -hh), Vec2::new(hw, -hh), Vec2::new(-hw, hh)];
    extrude_polygon(&prof, &[], d)
}

/// Closed regular N-sided prism (`radius`, `height`, `sides` clamped to `3..=64`).
pub fn prism(radius: f32, height: f32, sides: usize) -> ShapeMesh {
    cylinder(radius, height, sides.clamp(3, 64))
}

/// Reflects `mesh` across the YZ (`'x'`), XZ (`'y'`), or XY (`'z'`) plane preserving outward winding.
pub fn mirror_mesh(mesh: &ShapeMesh, axis: char) -> ShapeMesh {
    let s = match axis {
        'x' | 'X' => Vec3::new(-1.0, 1.0, 1.0),
        'y' | 'Y' => Vec3::new(1.0, -1.0, 1.0),
        _ => Vec3::new(1.0, 1.0, -1.0),
    };
    let mut out = mesh.clone();
    for p in &mut out.positions {
        *p = Vec3::new(p.x * s.x, p.y * s.y, p.z * s.z);
    }
    for t in 0..out.indices.len() / 3 {
        out.indices.swap(t * 3 + 1, t * 3 + 2);
    }
    out.recompute_normals();
    out.apply_box_uvs(1.0);
    out.recompute_tangents();
    out
}

/// Repeats `mesh` `count` times along step vector `step`.
pub fn repeat_line(mesh: &ShapeMesh, count: usize, step: Vec3) -> ShapeMesh {
    let n = count.clamp(1, 4096);
    let mut out = ShapeMesh::new();
    for i in 0..n {
        let mut copy = mesh.clone();
        if i > 0 { copy.transform(&Affine::at(step * i as f32)); }
        out.merge(&copy);
    }
    out
}

/// Repeats `mesh` `count` times evenly around a Y-axis ring of radius `radius`.
pub fn repeat_ring(mesh: &ShapeMesh, count: usize, radius: f32, y_step: f32) -> ShapeMesh {
    let n = count.clamp(1, 4096);
    let mut out = ShapeMesh::new();
    for i in 0..n {
        let a = TAU * i as f32 / n as f32;
        let pos = Vec3::new(radius * cos(a), y_step * i as f32, radius * sin(a));
        let mut copy = mesh.clone();
        copy.transform(&Affine {
            position: pos,
            rotation: Quat::from_axis_angle(Vec3::Y, -a),
            scale: Vec3::ONE,
        });
        out.merge(&copy);
    }
    out
}

/// Repeats `mesh` across a 3D grid `nx * ny * nz` (at most 4096 copies) with spacing `step`.
pub fn repeat_grid(mesh: &ShapeMesh, counts: [usize; 3], step: Vec3) -> ShapeMesh {
    let nx = counts[0].clamp(1, 4096);
    let ny = counts[1].clamp(1, 4096);
    let nz = counts[2].clamp(1, 4096);
    let mut out = ShapeMesh::new();
    let mut total = 0usize;
    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                if total >= 4096 { return out; }
                let mut copy = mesh.clone();
                let off = Vec3::new(ix as f32 * step.x, iy as f32 * step.y, iz as f32 * step.z);
                if off != Vec3::ZERO { copy.transform(&Affine::at(off)); }
                out.merge(&copy);
                total += 1;
            }
        }
    }
    out
}

/// Byte-span token slice preserving original source offset for pinpoint DSL errors.
#[derive(Clone, Copy)]
pub(crate) struct Tok<'a> {
    pub text: &'a str,
    pub offset: usize,
}

pub(crate) fn tokenize(src: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() { break; }
        // A line that starts with # is a remark, and so is all that comes after a # with a space.
        if bytes[i] == b'#' && (bytes.get(i + 1).is_none_or(|b| b.is_ascii_whitespace()) || src[..i].trim_end_matches([' ', '\t']).ends_with('\n') || i == 0) {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        if bytes[i] == b'|' {
            out.push(Tok { text: "|", offset: i });
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'|' { i += 1; }
        // `mat=oak` for `mat oak`.
        let start = match src[start..i].strip_prefix("mat=") {
            Some(name) if !name.is_empty() => {
                out.push(Tok { text: "mat", offset: start });
                start + 4
            }
            _ => start,
        };
        out.push(Tok { text: &src[start..i], offset: start });
    }
    out
}
