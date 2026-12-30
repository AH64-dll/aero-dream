//! From light to the colours of a screen, eight pixels at a time. Matches plain_finish.frag.glsl.
use crate::paint_light::{bright, each_of, three};
use crate::wide::Wide;

/// What a camera and a look make of light.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tone {
    /// So many times as bright, for each colour: exposure and warmth.
    pub bright: [f32; 3],
    pub contrast: f32,
    pub saturation: f32,
    pub vignette: f32,
    pub fade: f32,
    pub grain: f32,
    pub number: u32,
    /// The picture's size.
    pub size: [f32; 2],
}

const INTO: [[f32; 3]; 3] = [[0.842_479_1, 0.078_433_6, 0.079_223_745], [0.042_328_242, 0.878_468_6, 0.079_166_13], [0.042_375_695, 0.078_433_6, 0.879_142_97]];
const OUT: [[f32; 3]; 3] = [[1.196_879, -0.098_020_88, -0.099_029_744], [-0.052_896_85, 1.151_903_1, -0.098_961_18], [-0.052_971_635, -0.098_043_45, 1.151_073_7]];

/// The film's curve to the power of 1.18: from a part of 16.5 stops to what the screen shows, from the seventh sum on.
const CURVE: [f32; 8] = [-9.717_053e-5, -9.095_761e-4, 0.908_078_06, -6.430_485_7, 18.408_624, -3.796_108, -20.193_464, 12.104_884];

#[inline(always)]
fn turned<W: Wide>(m: &[[f32; 3]; 3], c: [W; 3]) -> [W; 3] {
    each_of!(i => W::dot(three(m[i]), c))
}

#[inline(always)]
fn power<W: Wide>(c: W, by: f32) -> W {
    (c.more(W::all(1e-9)).log2() * W::all(by)).exp2()
}

/// Middle grey, but nights stay darker than days. Matches `exposed` in frame.glsl.
pub(crate) fn exposed(seen: f32, more: f32) -> f32 {
    ((-1.35 + (seen - 3.0).clamp(-8.0, 4.0) * 0.14 - seen).clamp(-14.0, 8.0) + more).exp2()
}

impl Tone {
    /// The mean light from which on it is brighter than the screen can be.
    pub fn shines_from(&self) -> f32 {
        3.4 / self.bright[1].max(1e-6)
    }

    /// The light that `shown` turns into this colour, for words and pictures: its steps backwards.
    #[inline(always)]
    pub fn behind<W: Wide>(&self, c: [W; 3]) -> [W; 3] {
        let (one, none) = (W::all(1.0), W::all(0.0));
        let c = turned(&INTO, each_of!(i => power(c[i].less(W::all(0.985)), 1.0 / 2.2)));
        let g = bright(c);
        let c = each_of!(i => {
            let y = power(g.mix(c[i], W::all(1.0 / 1.12)), 1.0 / 1.18);
            let r = y.root();
            let t = r.times_plus(W::all(6.9297), W::all(-17.6014)).times_plus(r, W::all(17.7767)).times_plus(r, W::all(-9.0446));
            // A guess, and then a step to where the curve has this height.
            let x = t.times_plus(r, W::all(2.9934)).times_plus(r, W::all(-0.0971)).more(none).less(one);
            let f = x.times_plus(W::all(15.5), W::all(-40.14)).times_plus(x, W::all(31.96)).times_plus(x, W::all(-6.868));
            let f = f.times_plus(x, W::all(0.4298)).times_plus(x, W::all(0.1191)).times_plus(x, W::all(-0.00232));
            let d = x.times_plus(W::all(93.0), W::all(-200.7)).times_plus(x, W::all(127.84)).times_plus(x, W::all(-20.604));
            let d = d.times_plus(x, W::all(0.8596)).times_plus(x, W::all(0.1191));
            (x - (f - y) / d.more(W::all(0.05))).more(none).less(one).times_plus(W::all(16.5), W::all(-12.473_93)).exp2()
        });
        let c = turned(&OUT, c);
        each_of!(i => c[i].more(none) * W::all(1.0 / self.bright[i]))
    }

    /// Eight pixels from `x` on in a row, as bytes: red first.
    #[inline(always)]
    pub fn shown<W: Wide>(&self, light: [W; 3], x: usize, y: usize) -> W::Whole {
        let (over, tall) = (1.0 / self.size[1], self.size[0] / self.size[1]);
        let (one, none, columns) = (W::all(1.0), W::all(0.0), W::count() + W::all(x as f32));
        let mut edge = one;
        if self.vignette > 0.0 {
            let v = (y as f32 + 0.5) * over - 0.5;
            let u = columns.times_plus(W::all(over), W::all(0.5 * over - 0.5 * tall));
            let off = u.times_plus(u, W::all(1.0 + v * v));
            edge = one.mix(one / (off * off), W::all(self.vignette));
        }
        // Keeps colours in very bright light, and bends into white as film does.
        let c = turned(&INTO, each_of!(i => light[i] * W::all(self.bright[i]) * edge));
        let c = each_of!(i => {
            let t = (c[i].more(W::all(1e-10)).log2() + W::all(12.473_93)) * W::all(1.0 / 16.5);
            let t = t.more(none).less(one);
            let mut sum = W::all(CURVE[7]);
            sum = sum.times_plus(t, W::all(CURVE[6])).times_plus(t, W::all(CURVE[5])).times_plus(t, W::all(CURVE[4]));
            sum = sum.times_plus(t, W::all(CURVE[3])).times_plus(t, W::all(CURVE[2])).times_plus(t, W::all(CURVE[1]));
            sum.times_plus(t, W::all(CURVE[0]))
        });
        let g = bright(c);
        let c = each_of!(i => g.mix(c[i], W::all(1.12 * self.saturation)).more(none));
        let c = turned(&OUT, c);
        // Contrast turns around middle grey, and a screen's bytes are roots of light, so that all three powers are one.
        let (by, much) = (2.2 / 2.4 * self.contrast, W::all(0.18f32.powf((1.0 - self.contrast) / 2.4)));
        // Another pattern of noise in each picture, which hides the steps between 256 tones.
        let turn = 5.588_238 * (self.number % 64) as f32;
        let part = |v: W| v - W::of_whole(v.cut());
        let p = (columns + W::all(turn)).times_plus(W::all(0.067_110_56), W::all((y as f32 + turn) * 0.005_837_15));
        let noise = (part(part(p) * W::all(52.982_92)) - W::all(0.5)) * W::all(self.grain * 0.12 + 1.0 / 255.0);
        let bytes = each_of!(i => {
            let r = power(c[i], by) * much;
            // The darkest are in proportion to light: `r` to the power of 2.4 times 12.92, nearly.
            let v = W::pick(r.above(W::all(0.0904)), r.times_plus(W::all(1.055), W::all(-0.055)), r * r * r.times_plus(W::all(25.8), W::all(2.6)));
            ((v + noise).more(none).less(one).times_plus(W::all(self.fade * 255.0), W::all(0.5))).cut()
        });
        let green_blue = W::whole_or(W::whole_shift::<8>(bytes[1]), W::whole_shift::<16>(bytes[2]));
        W::whole_or(W::whole_or(bytes[0], W::whole_all(0xff00_0000u32 as i32)), green_blue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::Plain8;

    fn shown(t: &Tone, light: [f32; 3], x: usize, y: usize) -> [u8; 4] {
        t.shown(light.map(Plain8::all), x, y)[0].to_le_bytes()
    }

    fn tone() -> Tone {
        Tone { bright: [1.0; 3], contrast: 1.0, saturation: 1.0, vignette: 0.0, fade: 1.0, grain: 0.0, number: 0, size: [640.0, 360.0] }
    }

    #[test]
    fn words_get_the_colour_that_was_asked_for() {
        let mut t = tone();
        t.bright = [0.7; 3];
        for c in [[0.2, 0.5, 0.8], [0.9, 0.9, 0.9], [0.05, 0.3, 0.02]] {
            let light = t.behind(c.map(Plain8::all)).map(|c| c.array()[0]);
            let got = shown(&t, light, 0, 0);
            for i in 0..3 {
                let want = (1.055 * c[i].powf(1.0 / 2.4) - 0.055) * 255.0;
                assert!((got[i] as f32 - want).abs() < 12.0, "{c:?}: {got:?}, not {want}");
            }
        }
    }

    #[test]
    fn grey_stays_grey_and_more_light_is_never_darker() {
        let mut last = 0;
        for i in 0..60 {
            let v = (i as f32 * 0.4 - 14.0).exp2();
            let c = shown(&tone(), [v; 3], 0, 0);
            assert!(c[0].abs_diff(c[1]) <= 2 && c[1].abs_diff(c[2]) <= 2 && c[3] == 255, "{v}: {c:?}");
            assert!(c[1] as i32 >= last - 1, "{v}");
            last = c[1] as i32;
        }
        assert!(last > 245);
        // Numbers of the shader for middle grey and for a strong red.
        let c = shown(&tone(), [0.18; 3], 0, 0);
        assert!((110..135).contains(&c[1]), "{c:?}");
        let red = shown(&tone(), [2.0, 0.05, 0.02], 0, 0);
        assert!(red[0] > 180 && red[1] < 90, "{red:?}");
    }

    #[test]
    fn corners_are_darker_only_with_a_vignette() {
        let much = Tone { vignette: 1.0, ..tone() };
        let at = |t: &Tone, x, y| shown(t, [0.5; 3], x, y)[1];
        assert!(at(&much, 0, 0) + 40 < at(&much, 320, 180));
        assert!(at(&tone(), 0, 0).abs_diff(at(&tone(), 320, 180)) <= 1);
    }
}
