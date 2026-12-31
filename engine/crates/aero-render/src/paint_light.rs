//! What a surface looks like, eight pixels at a time, in the same words as plain_frag.glsl.
use crate::wide::{Wide, LANES};

/// Texels along a side of the blocks of which a map knows the least and the most depth.
pub(crate) const BLOCK: usize = 8;
/// How steep a surface is at most, seen from the sun, when its neighbours' depth is guessed from its normal.
const STEEP: f32 = 4.0;

/// A map of what the sun sees, for looking up shadows.
#[derive(Clone, Copy)]
pub(crate) struct Map<'a> {
    pub depth: &'a [f32],
    pub side: usize,
    /// Numbers in a row of the list.
    pub stride: usize,
    /// From the world to texels and depth.
    pub rows: [[f32; 4]; 3],
    /// The least and the most depth in each block and one texel around it, so that most places need only one look. It is
    /// told as a difference to level ground, whose depth changes by `lean` from texel to texel.
    pub ends: &'a [[f32; 2]],
    pub lean: [f32; 2],
    /// Metres that a texel covers, and as depth.
    pub texel: f32,
    pub deep: f32,
}

impl Map<'_> {
    /// How much sun reaches each of these places: of the nine texels around, near ones count more, so that borders are
    /// soft without steps. Beyond the map all of it does. `normal` is the surface's, `faces` how much it faces the sun.
    #[inline(always)]
    pub fn open<W: Wide>(&self, at: [W; 3], normal: [W; 3], faces: W) -> W {
        let on = |r: &[f32; 4]| at[0].times_plus(W::all(r[0]), at[1].times_plus(W::all(r[1]), at[2].times_plus(W::all(r[2]), W::all(r[3]))));
        let (u, v, d) = (on(&self.rows[0]), on(&self.rows[1]), on(&self.rows[2]));
        let (none, one, most) = (W::all(0.0), W::all(1.0), W::all(self.side as f32 - 2.0));
        let inside = W::both(W::both(u.at_least(one), v.at_least(one)), W::both(most.at_least(u), most.at_least(v)));
        if !W::any(inside) {
            return one;
        }
        let half = W::all(0.5);
        // The texel that a place is on. Its middle is where its number is.
        let (tx, ty) = ((u.more(one).less(most) + half).cut(), (v.more(one).less(most) + half).cut());
        let (xs, ys) = (W::whole_array(tx), W::whole_array(ty));
        // How the surface's depth changes from texel to texel, so that it doesn't shade itself.
        let much = W::all(-self.texel * self.deep) / faces.more(W::all(0.05));
        let end = W::all(STEEP * self.deep);
        let slope = |r: &[f32; 4]| (W::dot(normal, three([r[0], r[1], r[2]])) * much).more(-end).less(end);
        let (su, sv) = (slope(&self.rows[0]), slope(&self.rows[1]));
        let wide = self.side.div_ceil(BLOCK);
        let mut ends = [[0.0; LANES]; 2];
        for k in 0..LANES {
            [ends[0][k], ends[1][k]] = self.ends[ys[k] as usize / BLOCK * wide + xs[k] as usize / BLOCK];
        }
        let (lu, lv) = (W::all(self.lean[0]), W::all(self.lean[1]));
        let room = ((su - lu).size() + (sv - lv).size()) * W::all(1.5);
        let above = d - lu * u - lv * v;
        let (is_open, is_shut) = ((above - room).at_least(W::from(ends[1])), W::from(ends[0]).above(above + room));
        let is_near = W::pick(is_open, none, W::pick(is_shut, none, one)).above(none);
        let known = W::pick(inside, W::pick(is_open, one, none), one);
        let is_asked = W::both(inside, is_near);
        if !W::any(is_asked) {
            return known;
        }
        let asked = W::pick(is_asked, one, none).array();
        let (fx, fy) = (u - W::of_whole(tx), v - W::of_whole(ty));
        let parts = |f: W| {
            let (a, b) = (half - f, half + f);
            [half * a * a, W::all(0.75) - f * f, half * b * b]
        };
        let (px, py) = (parts(fx), parts(fy));
        let mut nine = [[0.0; LANES]; 9];
        for k in (0..LANES).filter(|k| asked[*k] > 0.0) {
            let first = (ys[k] as usize - 1) * self.stride + xs[k] as usize - 1;
            for y in 0..3 {
                let row = &self.depth[first + y * self.stride..first + y * self.stride + 3];
                (nine[y * 3][k], nine[y * 3 + 1][k], nine[y * 3 + 2][k]) = (row[0], row[1], row[2]);
            }
        }
        let mut sum = none;
        for y in 0..3 {
            let along = d + sv * (W::all(y as f32 - 1.0) - fy);
            let mut row = none;
            for x in 0..3 {
                let is = (along + su * (W::all(x as f32 - 1.0) - fx)).at_least(W::from(nine[y * 3 + x]));
                row = row + W::pick(is, px[x], none);
            }
            sum = row.times_plus(py[y], sum);
        }
        W::pick(is_asked, sum, known)
    }
}

/// What is the same for the whole picture. The same numbers as `Lit` in plain.glsl.
#[derive(Clone, Copy)]
pub(crate) struct Lights<'a> {
    pub eye: [f32; 3],
    /// Steps of light, or 0.
    pub bands: f32,
    pub sun: [f32; 3],
    pub open: f32,
    pub sun_color: [f32; 3],
    pub shade_off: f32,
    pub up: [f32; 3],
    pub side: [f32; 3],
    pub down: [f32; 3],
    /// What the side that looks along x gets more than the middle of all sides, and along z.
    pub along_x: [f32; 3],
    pub along_z: [f32; 3],
    pub fog: f32,
    pub fog_thins: f32,
    pub fog_own: [f32; 3],
    pub fog_sun: [f32; 3],
    pub still: Map<'a>,
    pub moving: Map<'a>,
}

/// Eight places on a surface.
#[derive(Clone, Copy)]
pub(crate) struct Surface<W> {
    pub at: [W; 3],
    pub normal: [W; 3],
    pub tone: [W; 3],
    pub lamp: [W; 3],
    /// How smooth it is, and how much of its own colour it shines.
    pub smooth: W,
    pub shine: W,
}

/// A lamp whose light is worked out at each pixel, for things whose corners are too far apart.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lamp {
    pub at: [f32; 3],
    pub forward: [f32; 3],
    pub color: [f32; 3],
    pub reach: f32,
    pub cone: f32,
    pub nearest: f32,
}

impl Lamp {
    #[inline(always)]
    pub fn add<W: Wide>(&self, s: &mut Surface<W>, eye: &[f32; 3], is_drawn: bool) {
        let (one, none) = (W::all(1.0), W::all(0.0));
        let to = each_of!(i => W::all(self.at[i]) - s.at[i]);
        let square = W::dot(to, to) + W::all(1e-6);
        let off = square * W::all(1.0 / (self.reach * self.reach));
        let left = (one - off * off).more(none);
        let faces = W::dot(to, s.normal);
        if !W::any(W::both(left.above(none), faces.above(none))) {
            return;
        }
        let over = one / square.root();
        // Corners' normals are nearly as long as they should be between corners, too.
        let mut much = left * left * (faces * over).more(none) / square.more(W::all(self.nearest));
        if self.cone > -1.0 {
            let k = (W::dot(to, three(self.forward)) * over + W::all(self.cone)) * W::all(-1.0 / ((1.0 - self.cone) * 0.15).max(1e-4));
            let k = k.more(none).less(one);
            much = much * k * k * (W::all(3.0) - k - k);
        }
        s.lamp = each_of!(i => much.times_plus(W::all(self.color[i]), s.lamp[i]));
        let gloss = s.smooth * s.smooth;
        if is_drawn || !W::any(gloss.above(W::all(DULL))) {
            return;
        }
        let v = each_of!(i => W::all(eye[i]) - s.at[i]);
        let near = one / (W::dot(v, v) + W::all(1e-6)).root();
        let h = each_of!(i => v[i].times_plus(near, to[i] * over));
        let cos = W::dot(s.normal, h) / (W::dot(h, h) + W::all(1e-6)).root();
        // Its colour is the lamp's, not the surface's, which the light is multiplied by later.
        let spot = much * spot(cos, s.smooth, gloss);
        s.lamp = each_of!(i => (spot * W::all(self.color[i]) / s.tone[i].more(W::all(0.02))) + s.lamp[i]);
    }
}

/// Below this square of smoothness nothing has a spot that anybody would see.
const DULL: f32 = 0.02;

/// How much brighter than a white matt surface something is where it mirrors a light: 4% of it, in a spot that is as bright
/// as it is small, for any roughness. `cos` is between the normal and the middle of the ways to eye and light. Matches
/// `mirrored` in plain_frag.glsl.
#[inline(always)]
fn spot<W: Wide>(cos: W, smooth: W, gloss: W) -> W {
    let rough = W::all(1.0) - smooth;
    let rough = rough * rough;
    let tight = W::all(2.0) / (rough * rough).more(W::all(0.002));
    let part = (cos.more(W::all(1e-6)).log2() * (tight - W::all(2.0))).exp2();
    let fades_in = ((gloss - W::all(DULL)) * W::all(20.0)).more(W::all(0.0)).less(W::all(1.0));
    part * tight * W::all(0.04 / 8.0) * fades_in
}

/// Numbers that `Lights` leads to.
#[derive(Clone, Copy)]
pub(crate) struct Steps {
    each: f32,
    log_open: f32,
}

#[inline(always)]
pub(crate) fn three<W: Wide>(v: [f32; 3]) -> [W; 3] {
    [W::all(v[0]), W::all(v[1]), W::all(v[2])]
}

#[inline(always)]
pub(crate) fn bright<W: Wide>(c: [W; 3]) -> W {
    W::dot(c, three([0.2126, 0.7152, 0.0722]))
}

/// The same for red, green and blue, or x, y and z. Loops over three are often left as loops.
macro_rules! each_of {
    ($i:ident => $made:expr) => {
        [
            {
                let $i = 0usize;
                $made
            },
            {
                let $i = 1usize;
                $made
            },
            {
                let $i = 2usize;
                $made
            },
        ]
    };
}
pub(crate) use each_of;

impl Lights<'_> {
    pub fn steps(&self) -> Steps {
        Steps { each: 4.5 / self.bands.max(1e-3), log_open: self.open.max(1e-9).log2() }
    }

    /// The light that a surface sends to the eye, how far that is, and the way there. Fog comes later.
    #[inline(always)]
    pub fn lit<W: Wide>(&self, s: &Surface<W>, steps: &Steps) -> ([W; 3], W, [W; 3]) {
        let (one, none, tiny) = (W::all(1.0), W::all(0.0), W::all(1e-20));
        let size = one / (W::dot(s.normal, s.normal) + tiny).root();
        let n = each_of!(i => s.normal[i] * size);
        let to = each_of!(i => W::all(self.eye[i]) - s.at[i]);
        let far = (W::dot(to, to) + tiny).root();
        let over = one / far;
        let v = each_of!(i => to[i] * over);
        let sun: [W; 3] = three(self.sun);
        let faces = W::dot(n, sun).more(none);
        let mut open = none;
        if W::any(faces.above(none)) {
            // A little away from the surface, or it would put shadows on itself.
            let off = W::all(self.shade_off);
            let at = each_of!(i => n[i].times_plus(off, s.at[i]));
            open = W::pick(faces.above(none), self.still.open(at, n, faces).less(self.moving.open(at, n, faces)), none);
        }
        let up = n[1].size();
        let is_high = n[1].above(none);
        let hidden = open.times_plus(W::all(0.28), W::all(0.72));
        let straight = faces * open;
        let mut light = each_of!(i => {
            let end = W::pick(is_high, W::all(self.up[i]), W::all(self.down[i]));
            let around = n[0].times_plus(W::all(self.along_x[i]), n[2].times_plus(W::all(self.along_z[i]), W::all(self.side[i]).mix(end, up)));
            straight.times_plus(W::all(self.sun_color[i]), around.times_plus(hidden, s.lamp[i]))
        });
        if self.bands > 0.0 {
            // As the eye counts: each step is so many times as bright as the next.
            let l = (bright(light) + W::all(1e-7)).log2();
            let y = (l - W::all(steps.log_open)).times_plus(W::all(1.0 / steps.each), W::all(0.5));
            let low = W::of_whole((y.more(W::all(-1000.0)) + W::all(1024.0)).cut()) - W::all(1024.0);
            let part = (low + (y - low).step(0.9, 1.0)).times_plus(W::all(steps.each), W::all(steps.log_open) - l).exp2();
            light = each_of!(i => light[i] * part);
        }
        let gloss = s.smooth * s.smooth;
        let rim = one - W::dot(n, v).more(none);
        let rim = rim * rim;
        let rim = rim * rim * gloss.times_plus(W::all(0.35), W::all(0.05));
        let mut c = each_of!(i => (light[i] + s.shine).times_plus(s.tone[i], rim * W::all(self.up[i])));
        if W::any(gloss.above(W::all(DULL))) {
            let h = each_of!(i => v[i] + sun[i]);
            let cos = (W::dot(n, h) / (W::dot(h, h) + tiny).root()).more(W::all(1e-6));
            // On a drawn picture it is a plain white shape, else it ends softly where the surface turns from the sun.
            let spot = if self.bands > 0.0 {
                let p = (cos.log2() * s.smooth.times_plus(W::all(7.0), W::all(3.0)).exp2()).exp2();
                p.step(0.35, 0.5) * open * gloss * gloss.times_plus(W::all(0.5), W::all(0.03))
            } else {
                spot(cos, s.smooth, gloss) * open * (faces * W::all(3.0)).less(one)
            };
            c = each_of!(i => spot.times_plus(W::all(self.sun_color[i]), c[i]));
        }
        (c, far, each_of!(i => -v[i]))
    }

    /// Air in front of it, thinner with height. `way` goes from the eye.
    #[inline(always)]
    pub fn in_fog<W: Wide>(&self, c: [W; 3], height: W, way: [W; 3], far: W) -> [W; 3] {
        if self.fog <= 0.0 {
            return c;
        }
        const E: f32 = std::f32::consts::LOG2_E;
        let mut sum = far * W::all(self.fog * -E);
        if self.fog_thins > 0.0 {
            let a = self.eye[1].max(0.0) * self.fog_thins;
            let b = height.more(W::all(0.0)) * W::all(self.fog_thins);
            let off = b - W::all(a);
            let is_level = W::all(0.01).above(off.size());
            let middle = ((b + W::all(a)) * W::all(-0.5 * E)).exp2();
            let slope = (W::all((-a).exp()) - (b * W::all(-E)).exp2()) / W::pick(is_level, W::all(1.0), off);
            sum = sum * W::pick(is_level, middle, slope);
        }
        let stays = sum.exp2();
        let s = W::dot(way, three(self.sun)).more(W::all(0.0));
        let s = s * s;
        let s = (s * s).times_plus(W::all(1.7), W::all(0.3));
        each_of!(i => s.times_plus(W::all(self.fog_sun[i]), W::all(self.fog_own[i])).mix(c[i], stays))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::Plain8;

    #[test]
    fn shadows_have_soft_borders_and_end_with_the_map() {
        // Something covers the left half of the map.
        let side = 16;
        let depth: Vec<f32> = (0..side * side).map(|i| if i % side < 8 { 0.9 } else { 0.0 }).collect();
        let ends = [[0.0, 0.9]; 4];
        let map = Map { depth: &depth, side, stride: side, rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 0.5]], ends: &ends, lean: [0.0; 2], texel: 1.0, deep: 0.01 };
        let all = Plain8::all;
        let at = |x: f32| map.open([all(x), all(0.0), all(5.0)], [all(0.0); 3], all(1.0)).array()[0];
        assert_eq!((at(3.0), at(12.0), at(40.0), at(-2.0)), (0.0, 1.0, 1.0, 1.0));
        assert!((at(7.5) - 0.5).abs() < 1e-5 && at(7.0) > 0.05 && at(7.0) < at(7.25) && at(8.0) < 0.95, "from dark to light over three texels");
    }

    #[test]
    fn a_spot_is_as_bright_as_it_is_small() {
        // All that a small light sends back, over the half of all directions, for rough things and smooth ones.
        let sent = |smooth: f32| -> f32 {
            let count = 4000;
            (0..count).map(|i| {
                let cos = (i as f32 + 0.5) / count as f32;
                let p = spot(Plain8::all(cos), Plain8::all(smooth), Plain8::all(smooth * smooth)).array()[0];
                p * cos / count as f32
            }).sum()
        };
        let (rough, middle, fine) = (sent(0.4), sent(0.6), sent(0.75));
        assert!((middle / rough - 1.0).abs() < 0.05 && (fine / middle - 1.0).abs() < 0.05, "{rough} {middle} {fine}");
        // Seen from the surface, light that comes from a small part around the normal comes from one four times as large.
        assert!((middle * 8.0 - 0.04).abs() < 0.002, "{middle}");
    }

    #[test]
    fn far_things_fade_into_fog_and_more_so_low_down() {
        let none = Map { depth: &[], side: 0, stride: 0, rows: [[0.0; 4]; 3], ends: &[], lean: [0.0; 2], texel: 0.0, deep: 0.0 };
        let lights = Lights {
            eye: [0.0, 2.0, 0.0], bands: 0.0, sun: [0.0, 1.0, 0.0], open: 1.0, sun_color: [1.0; 3], shade_off: 0.0, up: [1.0; 3], side: [1.0; 3], down: [1.0; 3], along_x: [0.0; 3], along_z: [0.0; 3],
            fog: 0.01, fog_thins: 0.05, fog_own: [0.5; 3], fog_sun: [0.0; 3], still: none, moving: none,
        };
        let seen = |far: f32, height: f32| lights.in_fog([Plain8::all(0.0); 3], Plain8::all(height), [Plain8::all(0.0); 3], Plain8::all(far))[0].array()[3];
        assert!(seen(0.0, 2.0) < 1e-3 && seen(50.0, 2.0) < seen(200.0, 2.0) && (seen(5000.0, 2.0) - 0.5).abs() < 1e-3);
        assert!(seen(100.0, 60.0) < seen(100.0, 0.0));
        assert!((seen(100.0, 2.0) - seen(100.0, 2.3)).abs() < 0.01, "no jump between level and not");
    }
}
