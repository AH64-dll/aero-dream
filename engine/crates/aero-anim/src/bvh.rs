//! Reads recordings of people in the BVH format.
use crate::skeleton::AnimError;
use aero_math::{Quat, Vec3, PI};

const MAX_JOINTS: usize = 256;
const MAX_VALUES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Channel { Px, Py, Pz, Rx, Ry, Rz }

/// A skeleton of offsets and what each of its joints does in each frame.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    pub names: Vec<String>,
    /// `usize::MAX` for the first.
    pub parents: Vec<usize>,
    pub offsets: Vec<Vec3>,
    channels: Vec<Vec<Channel>>,
    pub frame_time: f32,
    pub frame_count: usize,
    width: usize,
    values: Vec<f32>,
}

fn fail<T>(why: impl Into<String>) -> Result<T, AnimError> {
    Err(AnimError::new(why))
}

impl Bvh {
    pub fn parse(text: &str) -> Result<Bvh, AnimError> {
        let mut out = Bvh::default();
        let Some(split) = text.find("MOTION") else { return fail("this file has no MOTION part") };
        let mut words = text[..split].split_ascii_whitespace();
        if words.next() != Some("HIERARCHY") {
            return fail("a recording begins with HIERARCHY");
        }
        // The joints that are open. An end site counts as one, but has nothing to say.
        let mut open: Vec<Option<usize>> = Vec::new();
        let mut last: Option<usize> = None;
        while let Some(word) = words.next() {
            match word {
                "ROOT" | "JOINT" => {
                    let Some(name) = words.next() else { return fail("a joint without a name") };
                    if out.names.len() >= MAX_JOINTS {
                        return fail(format!("more than {MAX_JOINTS} joints"));
                    }
                    let parent = open.iter().rev().find_map(|o| *o).unwrap_or(usize::MAX);
                    if parent == usize::MAX && !out.names.is_empty() {
                        return fail("a second skeleton in one file");
                    }
                    last = Some(out.names.len());
                    out.names.push(name.to_string());
                    out.parents.push(parent);
                    out.offsets.push(Vec3::ZERO);
                    out.channels.push(Vec::new());
                }
                "End" => {
                    words.next();
                    last = None;
                }
                "{" => open.push(last),
                "}" => {
                    if open.pop().is_none() {
                        return fail("a } too many");
                    }
                }
                "OFFSET" => {
                    let mut xyz = [0.0f32; 3];
                    for v in &mut xyz {
                        *v = match words.next().and_then(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite()) {
                            Some(v) => v,
                            None => return fail("an OFFSET needs three numbers"),
                        };
                    }
                    if let Some(Some(j)) = open.last() {
                        out.offsets[*j] = Vec3::new(xyz[0], xyz[1], xyz[2]);
                    }
                }
                "CHANNELS" => {
                    let count = words.next().and_then(|w| w.parse::<usize>().ok()).unwrap_or(99);
                    let Some(Some(j)) = open.last().map(|o| *o) else { return fail("CHANNELS outside of a joint") };
                    if count > 6 {
                        return fail(format!("{}: at most 6 CHANNELS", out.names[j]));
                    }
                    for _ in 0..count {
                        let what = match words.next().unwrap_or("") {
                            "Xposition" => Channel::Px,
                            "Yposition" => Channel::Py,
                            "Zposition" => Channel::Pz,
                            "Xrotation" => Channel::Rx,
                            "Yrotation" => Channel::Ry,
                            "Zrotation" => Channel::Rz,
                            other => return fail(format!("unknown channel '{other}'")),
                        };
                        out.channels[j].push(what);
                    }
                }
                other => return fail(format!("unknown word '{other}'")),
            }
        }
        if out.names.is_empty() || !open.is_empty() {
            return fail("the skeleton isn't complete");
        }
        out.width = out.channels.iter().map(|c| c.len()).sum();
        let mut words = text[split..].split_ascii_whitespace();
        words.next();
        let count = if words.next() == Some("Frames:") { words.next().and_then(|w| w.parse::<usize>().ok()) } else { None };
        let Some(count) = count else { return fail("MOTION needs Frames: NUMBER") };
        let time = if words.next() == Some("Frame") && words.next() == Some("Time:") { words.next().and_then(|w| w.parse::<f32>().ok()) } else { None };
        let Some(time) = time.filter(|t| *t > 1e-4 && *t < 1.0) else { return fail("MOTION needs Frame Time: SECONDS") };
        (out.frame_time, out.frame_count) = (time, count);
        let wanted = count.checked_mul(out.width).filter(|n| *n <= MAX_VALUES);
        let Some(wanted) = wanted else { return fail("too many frames") };
        // The text is there already, so it limits what a wrong number of frames can ask for.
        out.values.reserve(wanted.min(text.len() / 2));
        for word in words.take(wanted) {
            match word.parse::<f32>() {
                Ok(v) if v.is_finite() => out.values.push(v),
                _ => return fail(format!("'{word}' isn't a number, in frame {}", out.values.len() / out.width.max(1))),
            }
        }
        if out.values.len() != wanted {
            return fail(format!("{count} frames are said, {} are there", out.values.len() / out.width.max(1)));
        }
        Ok(out)
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// Where each joint is in a frame, and how it is turned, both seen from the world.
    pub fn place(&self, frame: usize, to: &mut Vec<(Vec3, Quat)>) {
        to.clear();
        let mut at = frame.min(self.frame_count.max(1) - 1) * self.width;
        for j in 0..self.names.len() {
            let (mut p, mut q) = (Vec3::ZERO, Quat::IDENTITY);
            let mut is_moved = false;
            for c in &self.channels[j] {
                let v = self.values.get(at).map_or(0.0, |v| *v);
                at += 1;
                let turn = |axis: Vec3| Quat::from_axis_angle(axis, v * PI / 180.0);
                match c {
                    Channel::Px => (p.x, is_moved) = (v, true),
                    Channel::Py => (p.y, is_moved) = (v, true),
                    Channel::Pz => (p.z, is_moved) = (v, true),
                    Channel::Rx => q = q * turn(Vec3::X),
                    Channel::Ry => q = q * turn(Vec3::Y),
                    Channel::Rz => q = q * turn(Vec3::Z),
                }
            }
            // A position replaces the offset.
            let p = if is_moved { p } else { self.offsets[j] };
            let placed = match self.parents[j] {
                usize::MAX => (p, q.normalize()),
                parent => {
                    let (pp, pq) = to[parent];
                    (pp + pq * p, (pq * q).normalize())
                }
            };
            to.push(placed);
        }
    }
}
