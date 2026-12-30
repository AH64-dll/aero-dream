//! Turns vertices into the picture, many at a time, and finds the triangles that somebody could see there.
//! What a graphics card does in thousands of lanes costs a processor most of its time, so nothing hidden goes on.
use crate::data::Rows;
use crate::plain_mesh::{Version, LANES};
use aero_math::{Mat4, Vec3};

/// Where a vertex isn't seen: one bit for each border of the picture, and one for being in front of the glass.
const LEFT: u32 = 1;
const RIGHT: u32 = 2;
const LOW: u32 = 4;
const HIGH: u32 = 8;
pub(crate) const NEAR: u32 = 16;
/// On the border of what 32 bits can say about parts of a pixel. Such large triangles are always drawn.
pub(crate) const WIDE: u32 = 32;

/// Room for one mesh, used again for the next.
#[derive(Default)]
pub(crate) struct Turned {
    /// In the world.
    pub at: [Vec<f32>; 3],
    pub normal: [Vec<f32>; 3],
    pub clip: [Vec<f32>; 4],
    /// In pixels.
    pub pixel: [Vec<f32>; 2],
    pub depth: Vec<f32>,
    pub outside: Vec<u32>,
}

/// Where things are seen: the matrix of the eye or the sun, and the size of the picture.
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub matrix: Mat4,
    pub size: [f32; 2],
}

type Lane = [f32; LANES];

#[inline(always)]
fn lane(all: &[f32], i: usize) -> Lane {
    let mut out = [0.0; LANES];
    out.copy_from_slice(&all[i..i + LANES]);
    out
}

#[inline(always)]
fn of(f: impl Fn(usize) -> f32) -> Lane {
    let mut out = [0.0; LANES];
    let mut k = 0;
    while k < LANES {
        out[k] = f(k);
        k += 1;
    }
    out
}

impl Turned {
    fn fit(&mut self, count: usize) {
        let room = count.next_multiple_of(LANES);
        if self.outside.len() < room {
            let lists = self.at.iter_mut().chain(&mut self.normal).chain(&mut self.clip).chain(&mut self.pixel).chain([&mut self.depth]);
            lists.for_each(|l| l.resize(room, 0.0));
            self.outside.resize(room, 0);
        }
    }

    /// Puts the first `count` vertices into the world and the picture. Without `normal`, only their places.
    pub fn turn(&mut self, at: &[Vec<f32>; 3], normal: Option<&[Vec<f32>; 3]>, count: usize, rows: &Rows, view: &View) {
        self.fit(count);
        #[cfg(all(target_arch = "x86_64", not(feature = "rattle")))]
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: the processor has just said that it knows these.
            unsafe { self.turn_wide(at, normal, count, rows, view) };
            return;
        }
        self.turn_all(at, normal, count, rows, view);
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "rattle")))]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn turn_wide(&mut self, at: &[Vec<f32>; 3], normal: Option<&[Vec<f32>; 3]>, count: usize, rows: &Rows, view: &View) {
        self.turn_all(at, normal, count, rows, view);
    }

    #[inline(always)]
    fn turn_all(&mut self, at: &[Vec<f32>; 3], normal: Option<&[Vec<f32>; 3]>, count: usize, rows: &Rows, view: &View) {
        let r = rows.map(|r| r.to_array());
        let m = [view.matrix.x, view.matrix.y, view.matrix.z, view.matrix.w].map(|c| c.to_array());
        let [w, h] = view.size.map(|n| n * 0.5);
        for i in (0..count).step_by(LANES) {
            let [x, y, z] = [lane(&at[0], i), lane(&at[1], i), lane(&at[2], i)];
            let p = r.map(|r| of(|k| r[0] * x[k] + r[1] * y[k] + r[2] * z[k] + r[3]));
            let c: [Lane; 4] = std::array::from_fn(|n| of(|k| m[0][n] * p[0][k] + m[1][n] * p[1][k] + m[2][n] * p[2][k] + m[3][n]));
            for n in 0..3 {
                self.at[n][i..i + LANES].copy_from_slice(&p[n]);
            }
            for n in 0..4 {
                self.clip[n][i..i + LANES].copy_from_slice(&c[n]);
            }
            let over = of(|k| 1.0 / if c[3][k] > 1e-6 { c[3][k] } else { 1e-6 });
            let sx = of(|k| (c[0][k] * over[k] + 1.0) * w);
            let sy = of(|k| (c[1][k] * over[k] + 1.0) * h);
            self.pixel[0][i..i + LANES].copy_from_slice(&sx);
            self.pixel[1][i..i + LANES].copy_from_slice(&sy);
            self.depth[i..i + LANES].copy_from_slice(&of(|k| c[2][k] * over[k]));
            let outside = &mut self.outside[i..i + LANES];
            for k in 0..LANES {
                let far = sx[k].abs().max(sy[k].abs());
                outside[k] = (c[0][k] < -c[3][k]) as u32 * LEFT
                    | (c[0][k] > c[3][k]) as u32 * RIGHT
                    | (c[1][k] < -c[3][k]) as u32 * LOW
                    | (c[1][k] > c[3][k]) as u32 * HIGH
                    | (c[2][k] > c[3][k]) as u32 * NEAR
                    | (far > crate::paint_setup::FAR_OUT) as u32 * WIDE;
            }
        }
        let Some(normal) = normal else { return };
        // Right for any scale: normals turn with the cofactors.
        let [a, b, c] = std::array::from_fn(|n| Vec3::new(r[0][n], r[1][n], r[2][n]));
        let side = if a.dot(b.cross(c)) < 0.0 { -1.0 } else { 1.0 };
        let turned = [b.cross(c) * side, c.cross(a) * side, a.cross(b) * side].map(|v| v.to_array());
        for i in (0..count).step_by(LANES) {
            let [x, y, z] = [lane(&normal[0], i), lane(&normal[1], i), lane(&normal[2], i)];
            let v: [Lane; 3] = std::array::from_fn(|n| of(|k| turned[0][n] * x[k] + turned[1][n] * y[k] + turned[2][n] * z[k]));
            let one = of(|k| 1.0 / (v[0][k] * v[0][k] + v[1][k] * v[1][k] + v[2][k] * v[2][k]).max(1e-30).sqrt());
            for n in 0..3 {
                self.normal[n][i..i + LANES].copy_from_slice(&of(|k| v[n][k] * one[k]));
            }
        }
    }

    /// Writes the corners of all triangles that cover the middle of a pixel, `first` added to each, and gives their count.
    /// `is_mirrored` says that the thing is turned inside out, `keeps_backs` that its backs are drawn too.
    pub fn seen(&self, version: &Version, first: u32, is_mirrored: bool, keeps_backs: bool, out: &mut [u32]) -> usize {
        let (px, py, outside) = (&self.pixel[0][..], &self.pixel[1][..], &self.outside[..]);
        let mut count = 0;
        for (number, t) in version.corners.chunks_exact(3).enumerate() {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            let (oa, ob, oc) = (outside[a], outside[b], outside[c]);
            if oa & ob & oc & (LEFT | RIGHT | LOW | HIGH | NEAR) != 0 {
                continue;
            }
            if (oa | ob | oc) & (NEAR | WIDE) == 0 {
                let ([ax, ay], [bx, by], [cx, cy]) = ([px[a], py[a]], [px[b], py[b]], [px[c], py[c]]);
                let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
                // On a screen whose rows count downwards, fronts turn the other way round than in the world.
                let is_back = (area > 0.0) != is_mirrored;
                if is_back && !keeps_backs && (number * 3) < version.closed as usize {
                    continue;
                }
                let (left, right) = (ax.min(bx).min(cx), ax.max(bx).max(cx));
                let (top, bottom) = (ay.min(by).min(cy), ay.max(by).max(cy));
                if between(left, right) || between(top, bottom) {
                    continue;
                }
            }
            let to = &mut out[count..count + 3];
            // Whoever draws it goes by the way that the corners turn.
            to.copy_from_slice(&if is_mirrored { [t[0] + first, t[2] + first, t[1] + first] } else { [t[0] + first, t[1] + first, t[2] + first] });
            count += 3;
        }
        count
    }
}

/// Whether no middle of a pixel is between these two. Cards round places to parts of a pixel, so a little earlier counts.
#[inline(always)]
fn between(from: f32, to: f32) -> bool {
    const ROUND: f32 = 1.0 / 128.0;
    // The sum is positive, and then cutting the rest off is rounding down.
    let first = (from + 16384.5 - ROUND) as i32;
    let last = (to + 16383.5 + ROUND) as i32;
    first > last
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::{Quat, Vec2, Vec4};

    fn view() -> View {
        let place = Mat4::view(Vec3::new(0.0, 0.0, 5.0), Quat::IDENTITY);
        View { matrix: Mat4::perspective(1.0, 16.0 / 9.0, 0.1) * place, size: [320.0, 180.0] }
    }

    fn rows(shift: Vec3, scale: Vec3) -> Rows {
        [Vec4::new(scale.x, 0.0, 0.0, shift.x), Vec4::new(0.0, scale.y, 0.0, shift.y), Vec4::new(0.0, 0.0, scale.z, shift.z)]
    }

    /// One triangle that faces the eye.
    fn mesh() -> ([Vec<f32>; 3], Version) {
        let pad = |mut v: Vec<f32>| {
            v.resize(LANES, 0.0);
            v
        };
        let at = [pad(vec![-1.0, 1.0, 0.0]), pad(vec![-1.0, -1.0, 1.0]), pad(vec![0.0; 3])];
        (at, Version { error: 0.0, vertices: 3, corners: vec![0, 1, 2], closed: 3 })
    }

    fn count(shift: Vec3, scale: Vec3, corners: [u32; 3], closed: u32) -> usize {
        let (at, version) = mesh();
        let mut turned = Turned::default();
        turned.turn(&at, Some(&at), 3, &rows(shift, scale), &view());
        turned.seen(&Version { corners: corners.to_vec(), closed, ..version }, 0, scale.x * scale.y * scale.z < 0.0, false, &mut [0; 3])
    }

    #[test]
    fn only_triangles_that_somebody_could_see_are_drawn() {
        let (here, one) = (Vec3::ZERO, Vec3::ONE);
        assert_eq!(count(here, one, [0, 1, 2], 3), 3);
        assert_eq!(count(here, one, [0, 2, 1], 3), 0, "the back of something closed");
        assert_eq!(count(here, one, [0, 2, 1], 0), 3, "the back of a sheet");
        assert_eq!(count(here, Vec3::new(-1.0, 1.0, 1.0), [0, 1, 2], 3), 3, "in a mirror it still faces the eye");
        assert_eq!(count(Vec3::new(40.0, 0.0, 0.0), one, [0, 1, 2], 3), 0, "beside the picture");
        assert_eq!(count(Vec3::new(0.0, 0.0, 9.0), one, [0, 1, 2], 3), 0, "behind the eye");
        assert_eq!(count(Vec3::new(0.013, 0.013, 0.0), Vec3::splat(1e-3), [0, 1, 2], 3), 0, "between the middles of pixels");
        // One that reaches past the eye has no place on the screen, but is there.
        assert_eq!(count(Vec3::new(0.0, 0.0, 5.0), Vec3::new(1.0, 1.0, 1.0), [0, 1, 2], 3), 0);
    }

    #[test]
    fn small_triangles_are_left_out_only_if_no_pixel_shows_them() {
        // A grid of points against rounding itself.
        for i in 0..4000 {
            let from = i as f32 * 0.013;
            for wide in [0.0, 0.2, 0.49, 0.9, 1.0, 1.7] {
                let to = from + wide;
                let has = (from - 0.5).ceil() <= (to - 0.5).floor();
                if has {
                    assert!(!between(from, to), "{from} to {to}");
                }
            }
        }
        assert!(between(0.6, 1.4) && !between(0.4, 0.6));
    }

    #[test]
    fn normals_of_flattened_things_stay_upright() {
        let (at, _) = mesh();
        let normal: [Vec<f32>; 3] = [vec![0.6; LANES], vec![0.8; LANES], vec![0.0; LANES]];
        let mut turned = Turned::default();
        turned.turn(&at, Some(&normal), 3, &rows(Vec3::ZERO, Vec3::new(1.0, 0.1, 1.0)), &view());
        let n = Vec3::new(turned.normal[0][0], turned.normal[1][0], turned.normal[2][0]);
        // On a slope that was pressed flat, it points nearly straight up.
        assert!((n.length() - 1.0).abs() < 1e-4 && n.y > 0.99, "{n:?}");
        let _ = Vec2::ZERO;
    }
}
