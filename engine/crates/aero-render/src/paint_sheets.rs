//! Pictures, words and bands in the world, as flat pieces for the painter.
use crate::camera::Eye;
use crate::data::LightData;
use crate::flat::{Flat, LETTER, LIT, PAINTED};
use crate::paint::{How, Paint};
use crate::paint_light::Lights;
use crate::paint_setup::Vert;
use crate::plain_turn::View;
use crate::plain_work::lamp;
use crate::scene::light as light_of;
use crate::trails::{Drawn, Knot};
use aero_math::{Vec2, Vec3};

/// A flat piece with four corners: the upper two, and the lower two.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sheet {
    pub corners: [Vert; 4],
    pub paint: Paint,
}

/// Pieces of a band between two knots.
const STEPS: usize = 2;

fn corner(at: Vec3, uv: Vec2, color: Vec3, solid: f32, view: &View) -> Vert {
    Vert { clip: (view.matrix * at.extend(1.0)).to_array(), at: at.to_array(), normal: [0.0; 3], tone: color.to_array(), lamp: [solid, 0.0, 0.0], uv: uv.to_array(), sheet: 0 }
}

/// Colours above 1 shine: what is shown at most, and how many times as bright it is.
fn parted(c: Vec3) -> (Vec3, f32) {
    let most = c.x.max(c.y).max(c.z).max(1.0);
    let c = c * (1.0 / most);
    (Vec3::new(light_of(c.x), light_of(c.y), light_of(c.z)), most * most)
}

/// `image` gives the painter's number for that of a flat piece, 0 for plain white, or nothing if it can't be drawn.
pub(crate) fn of_flats(all: &[Flat], mut image: impl FnMut(&Flat) -> Option<u32>, lights: &Lights, lamps: &[LightData], eye: &Eye, view: &View, out: &mut Vec<Sheet>) {
    let forward = eye.place.rotation * -Vec3::Z;
    for f in all {
        let Some(number) = image(f) else { continue };
        let middle = f.corner + (f.across + f.down) * 0.5;
        let (mut color, mut glow) = parted(f.color.xyz());
        let how = if f.how & LETTER != 0 {
            How::Letter
        } else if f.how & LIT != 0 {
            // One light for all of it: it is as flat as its picture.
            let n = (eye.place.position - middle).normalize();
            let at = middle.to_array().map(crate::wide::Plain8::all);
            use crate::wide::Wide;
            let (any, one) = ([Wide::all(0.0); 3], Wide::all(1.0));
            let open = lights.still.open(at, any, one).less(lights.moving.open(at, any, one)).array()[0];
            let v = Vec3::from_array;
            let sum = v(lights.up) * 0.35 + v(lights.side) * 0.55 + v(lights.down) * 0.1 + v(lights.sun_color) * (open * 0.6);
            color = color * (sum + lamps.iter().fold(Vec3::ZERO, |sum, l| sum + lamp(l, middle, n))) * glow;
            glow = 1.0;
            How::Flat
        } else {
            How::Shown
        };
        // Words are there to be read, so nothing but solid things hides them.
        let far = if how == How::Letter { 0.0 } else { (middle - eye.place.position).dot(forward) };
        let (a, b) = (Vec2::new(f.uv.x, f.uv.y), Vec2::new(f.uv.z, f.uv.w));
        let solid = f.color.w;
        let put = |at: Vec3, uv: Vec2| corner(at, uv, color, solid, view);
        let (right, low) = (f.corner + f.across, f.corner + f.down);
        out.push(Sheet {
            corners: [put(f.corner, a), put(right, Vec2::new(b.x, a.y)), put(low, Vec2::new(a.x, b.y)), put(right + f.down + f.edge.xyz() * if how == How::Letter { 0.0 } else { 1.0 }, b)],
            paint: Paint {
                how,
                glow,
                image: number,
                far,
                around: if how == How::Letter { let (c, _) = parted(f.edge.xyz()); [c.x, c.y, c.z, f.edge.w] } else { [0.0; 4] },
                soft: f.soft,
                ..Paint::PLAIN
            },
        });
        debug_assert!(f.how & PAINTED == 0 || number == 0);
    }
}

/// Bands, bent evenly through their knots. Matches trail.vert.glsl.
pub(crate) fn of_bands(all: &[Drawn], knots: &[Knot], eye: &Eye, view: &View, out: &mut Vec<Sheet>) {
    for band in all {
        let knots = &knots[band.first as usize..(band.first + band.count) as usize];
        let last = knots.len() - 1;
        let (color, glow) = parted(Vec3::new(band.color[0], band.color[1], band.color[2]));
        let ends = |row: usize| {
            let k = (row / STEPS).min(last - 1);
            let t = (row - k * STEPS) as f32 / STEPS as f32;
            let (a, b, c, d) = (&knots[k.max(1) - 1], &knots[k], &knots[k + 1], &knots[(k + 2).min(last)]);
            let way = |t: f32, of: &dyn Fn(&Knot) -> Vec3| {
                let (a, b, c, d) = (of(a), of(b), of(c), of(d));
                ((((b - c) * 3.0 + d - a) * t + a * 2.0 - b * 5.0 + c * 4.0 - d) * t + c - a) * (t * 0.5) + b
            };
            let mut p = way(t, &|k| k.at);
            let age = b.age + (c.age - b.age) * t;
            let part = 1.0 + (band.tail - 1.0) * age.clamp(0.0, 1.0);
            let mut cover = 1.0;
            let across = if b.width > 0.0 {
                let along = way((t + 0.05).min(1.0), &|k| k.at) - way((t - 0.05).max(0.0), &|k| k.at);
                let to_eye = eye.place.position - p;
                let pixel = to_eye.length() * 1.2 / view.size[1];
                let wide = (b.width * part).max(pixel * 2.0);
                cover = b.width * part / wide;
                let turned = along.cross(to_eye);
                let across = turned * (wide / turned.length().max(1e-6));
                p -= across * 0.5;
                across
            } else {
                let across = way(t, &|k| k.across);
                // A blade's tip draws the longest line, so that end is the one that stays.
                p += across * (1.0 - part);
                across * part
            };
            [0.0, 1.0].map(|side| corner(p + across * side, Vec2::new(side, age), color, cover * band.color[3], view))
        };
        let mut above = ends(0);
        for row in 1..=last * STEPS {
            let below = ends(row);
            out.push(Sheet { corners: [above[0], above[1], below[0], below[1]], paint: Paint { how: How::Band, glow, far: band.far, ..Paint::PLAIN } });
            above = below;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_above_one_shine_and_keep_their_hue() {
        assert_eq!(parted(Vec3::ONE), (Vec3::ONE, 1.0));
        let (c, more) = parted(Vec3::new(2.0, 1.0, 0.0));
        assert!(c.x == 1.0 && (c.y - light_of(0.5)).abs() < 1e-6 && more == 4.0);
    }
}
