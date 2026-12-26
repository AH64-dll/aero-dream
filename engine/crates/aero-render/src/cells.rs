//! Which lamps, or marks, reach where: four nested grids of boxes around the eye. Pixels, rays and fog all look here.
use aero_math::Vec3;

pub const GRIDS: usize = 4;
pub const ACROSS: i32 = 16;
/// Metres of a box in the first grid, and how much larger they are in each next one.
const FIRST: f32 = 2.0;
const GROWS: f32 = 3.0;
const COUNT: usize = (ACROSS * ACROSS * ACROSS) as usize;
const MOST: u32 = 63;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Head {
    /// The first box in each grid's corner, and the metres of a box.
    pub corners: [[i32; 3]; GRIDS],
    pub sizes: [f32; GRIDS],
}

/// What the shaders get. Matches `Cells` in frame.glsl.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Table {
    pub head: Head,
    pub starts: u64,
    pub list: u64,
}

/// Reused from frame to frame.
#[derive(Default)]
pub struct Cells {
    /// For each box: where its list starts in `list`, times 64, plus how many it has.
    pub starts: Vec<u32>,
    pub list: Vec<u32>,
    counts: Vec<u32>,
    /// What it was filled with: middles, and how far each reaches.
    filled: Option<(Head, Vec<(Vec3, f32)>)>,
}

impl Cells {
    /// Does nothing if nothing has changed.
    pub fn fill(&mut self, lights: &[(Vec3, f32)], eye: Vec3) -> Head {
        let mut head = Head::default();
        let mut size = FIRST;
        for i in 0..GRIDS {
            let middle = [eye.x, eye.y, eye.z].map(|v| (v / size).round() as i32);
            head.corners[i] = middle.map(|m| m - ACROSS / 2);
            head.sizes[i] = size;
            size *= GROWS;
        }
        if self.filled.as_ref().is_some_and(|(h, l)| *h == head && l == lights) {
            return head;
        }
        self.counts.clear();
        self.counts.resize(COUNT * GRIDS, 0);
        each(&head, lights, |cell, _| self.counts[cell] = (self.counts[cell] + 1).min(MOST));
        self.starts.clear();
        let mut total = 0;
        for count in &mut self.counts {
            self.starts.push(total << 6);
            total += *count;
            *count = 0;
        }
        self.list.clear();
        self.list.resize(total as usize, 0);
        each(&head, lights, |cell, light| {
            if self.counts[cell] < MOST {
                self.list[((self.starts[cell] >> 6) + self.counts[cell]) as usize] = light;
                self.counts[cell] += 1;
            }
        });
        self.starts.iter_mut().zip(&self.counts).for_each(|(s, n)| *s |= n);
        head
    }
}

fn each(head: &Head, lights: &[(Vec3, f32)], mut found: impl FnMut(usize, u32)) {
    for (number, (middle, reach)) in lights.iter().enumerate() {
        let at = middle.to_array();
        for (grid, (corner, size)) in head.corners.iter().zip(head.sizes).enumerate() {
            let range = |axis: usize| {
                // Also for lamps that are absurdly far away or large.
                let cell = |v: f32| ((v / size).floor() as i64 - corner[axis] as i64).clamp(-1, ACROSS as i64) as i32;
                cell(at[axis] - reach).max(0)..(cell(at[axis] + reach) + 1).min(ACROSS)
            };
            for z in range(2) {
                for y in range(1) {
                    for x in range(0) {
                        // How far the lamp is from the nearest point of the box.
                        let far: f32 = [x, y, z].iter().enumerate().map(|(axis, i)| {
                            let low = (corner[axis] + i) as f32 * size;
                            let gap = (low - at[axis]).max(at[axis] - low - size).max(0.0);
                            gap * gap
                        }).sum();
                        if far <= reach * reach {
                            found(grid * COUNT + (x + (y + z * ACROSS) * ACROSS) as usize, number as u32);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lamp_is_found_wherever_it_shines() {
        let lights: Vec<(Vec3, f32)> = (0..40)
            .map(|i| (Vec3::new((i * 7 % 23) as f32 - 11.0, (i % 5) as f32, (i * 5 % 31) as f32 - 15.0), 1.0 + (i % 9) as f32))
            .collect();
        let mut cells = Cells::default();
        let head = cells.fill(&lights, Vec3::new(1.3, 2.0, -4.0));
        for step in 0..4000 {
            let p = Vec3::new((step % 37) as f32 - 18.0, (step % 11) as f32 - 3.0, (step % 41) as f32 - 20.0) * 0.97;
            for grid in 0..GRIDS {
                let c = [p.x, p.y, p.z].map(|v| (v / head.sizes[grid]).floor() as i32);
                let c = [c[0] - head.corners[grid][0], c[1] - head.corners[grid][1], c[2] - head.corners[grid][2]];
                if c.iter().any(|v| !(0..ACROSS).contains(v)) {
                    continue;
                }
                let start = cells.starts[grid * COUNT + (c[0] + (c[1] + c[2] * ACROSS) * ACROSS) as usize];
                let list = &cells.list[(start >> 6) as usize..][..(start & 63) as usize];
                for (i, light) in lights.iter().enumerate() {
                    assert!(light.0.distance(p) > light.1 || list.contains(&(i as u32)));
                }
            }
        }
    }
}
