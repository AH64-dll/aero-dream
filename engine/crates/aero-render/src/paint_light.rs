//! What a surface looks like, eight pixels at a time, in the same words as plain_frag.glsl.
use crate::wide::{Wide, LANES};

/// A map of what the sun sees, for looking up shadows.
#[derive(Clone, Copy)]
pub(crate) struct Map<'a> {
    pub depth: &'a [f32],
    pub side: usize,
    /// Numbers in a row of the list.
    pub stride: usize,
    /// From the world to texels and depth.
    pub rows: [[f32; 4]; 3],
}

impl Map<'_> {
    /// How much sun reaches each of these places: the mean of the four texels around. Beyond the map all of it does.
    #[inline(always)]
    pub fn open<W: Wide>(&self, at: [W; 3]) -> W {
        let on = |r: &[f32; 4]| at[0].times_plus(W::all(r[0]), at[1].times_plus(W::all(r[1]), at[2].times_plus(W::all(r[2]), W::all(r[3]))));
        let (u, v, d) = (on(&self.rows[0]), on(&self.rows[1]), on(&self.rows[2]));
        let (none, most) = (W::all(0.0), W::all((self.side - 2) as f32));
        let (cu, cv) = (u.more(none).less(most), v.more(none).less(most));
        let (tx, ty) = (cu.cut(), cv.cut());
        let (fx, fy) = (cu - W::of_whole(tx), cv - W::of_whole(ty));
        let spots = W::whole_array(W::whole_add(W::whole_mul(ty, W::whole_all(self.stride as i32)), tx));
        let mut four = [[0.0; LANES]; 4];
        for k in 0..LANES {
            let at = spots[k] as usize;
            let (above, below) = (&self.depth[at..at + 2], &self.depth[at + self.stride..at + self.stride + 2]);
            (four[0][k], four[1][k], four[2][k], four[3][k]) = (above[0], above[1], below[0], below[1]);
        }
        let is = |t: [f32; LANES]| W::pick(d.at_least(W::from(t)), W::all(1.0), none);
        let (above, below) = (is(four[0]).mix(is(four[1]), fx), is(four[2]).mix(is(four[3]), fx));
        let inside = W::both(W::both(u.at_least(none), v.at_least(none)), W::both(most.at_least(u), most.at_least(v)));
        W::pick(inside, above.mix(below, fy), W::all(1.0))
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
    pub fn add<W: Wide>(&self, s: &mut Surface<W>) {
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
    }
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
            open = W::pick(faces.above(none), self.still.open(at).less(self.moving.open(at)), none);
        }
        let up = n[1].size();
        let is_high = n[1].above(none);
        let hidden = open.times_plus(W::all(0.28), W::all(0.72));
        let straight = faces * open;
        let mut light = each_of!(i => {
            let end = W::pick(is_high, W::all(self.up[i]), W::all(self.down[i]));
            straight.times_plus(W::all(self.sun_color[i]), W::all(self.side[i]).mix(end, up).times_plus(hidden, s.lamp[i]))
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
        if W::any(gloss.above(W::all(0.02))) {
            let h = each_of!(i => v[i] + sun[i]);
            let cos = (W::dot(n, h) / (W::dot(h, h) + tiny).root()).more(W::all(1e-6));
            let p = (cos.log2() * s.smooth.times_plus(W::all(7.0), W::all(3.0)).exp2()).exp2();
            let p = if self.bands > 0.0 { p.step(0.35, 0.5) } else { p };
            let spot = p * open * gloss * gloss.times_plus(W::all(0.5), W::all(0.03));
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
        let map = Map { depth: &depth, side, stride: side, rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 0.5]] };
        let at = |x: f32| map.open([Plain8::all(x), Plain8::all(0.0), Plain8::all(5.0)]).array()[0];
        assert_eq!((at(3.0), at(12.0), at(40.0), at(-2.0)), (0.0, 1.0, 1.0, 1.0));
        assert!((at(7.25) - 0.25).abs() < 1e-5);
    }

    #[test]
    fn far_things_fade_into_fog_and_more_so_low_down() {
        let none = Map { depth: &[], side: 0, stride: 0, rows: [[0.0; 4]; 3] };
        let lights = Lights {
            eye: [0.0, 2.0, 0.0], bands: 0.0, sun: [0.0, 1.0, 0.0], open: 1.0, sun_color: [1.0; 3], shade_off: 0.0, up: [1.0; 3], side: [1.0; 3], down: [1.0; 3],
            fog: 0.01, fog_thins: 0.05, fog_own: [0.5; 3], fog_sun: [0.0; 3], still: none, moving: none,
        };
        let seen = |far: f32, height: f32| lights.in_fog([Plain8::all(0.0); 3], Plain8::all(height), [Plain8::all(0.0); 3], Plain8::all(far))[0].array()[3];
        assert!(seen(0.0, 2.0) < 1e-3 && seen(50.0, 2.0) < seen(200.0, 2.0) && (seen(5000.0, 2.0) - 0.5).abs() < 1e-3);
        assert!(seen(100.0, 60.0) < seen(100.0, 0.0));
        assert!((seen(100.0, 2.0) - seen(100.0, 2.3)).abs() < 0.01, "no jump between level and not");
    }
}
