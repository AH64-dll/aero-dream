//! Inputs as few bytes. Most of the time nobody presses anything new.
use crate::Result;
use aero_math::Vec2;
use aero_world::bytes::{put, Reader};

/// Longer ones are left out: somebody presses buttons in menus, and doesn't send files.
pub const MOST_ACTS: usize = 700;

/// What one player does in one tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub walk: Vec2,
    pub look: Vec2,
    pub held: u32,
    /// What was done in menus. Only the game knows what it means.
    pub acts: Vec<u8>,
}

/// One tick for everybody.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub number: u32,
    /// By the number of the player, the lowest first.
    pub inputs: Vec<(u32, Input)>,
    /// One bit for each player that is new, or that is gone.
    pub came: u32,
    pub went: u32,
}

const WALKS: f32 = 32767.0;
const LOOKS: f32 = 20000.0;

fn near(v: f32, times: f32) -> i16 {
    if v.is_finite() { (v * times).round().clamp(-32767.0, 32767.0) as i16 } else { 0 }
}

pub(crate) fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub(crate) fn u16_of(r: &mut Reader) -> Result<u16> {
    let b = r.take(2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

pub(crate) fn u8_of(r: &mut Reader) -> Result<u8> {
    Ok(r.take(1)?[0])
}

impl Input {
    /// As it arrives at the others. The one who pressed it has to play with the same numbers.
    pub fn rounded(mut self) -> Input {
        let number = |v: Vec2, times: f32| Vec2::new(near(v.x, times) as f32 / times, near(v.y, times) as f32 / times);
        (self.walk, self.look) = (number(self.walk, WALKS), number(self.look, LOOKS));
        if self.acts.len() > MOST_ACTS {
            self.acts.clear();
        }
        self
    }

    /// The same buttons, but turning and menus count only once.
    pub(crate) fn kept(&self) -> Input {
        Input { walk: self.walk, look: Vec2::ZERO, held: self.held, acts: Vec::new() }
    }

    /// Only what is different from `old`.
    pub(crate) fn put(&self, old: &Input, out: &mut Vec<u8>) {
        let has = [self.walk != old.walk, self.look != Vec2::ZERO, self.held != old.held, !self.acts.is_empty()];
        out.push(has.iter().enumerate().fold(0, |bits, (i, on)| bits | (*on as u8) << i));
        for (on, v, times) in [(has[0], self.walk, WALKS), (has[1], self.look, LOOKS)] {
            if on {
                put16(out, near(v.x, times) as u16);
                put16(out, near(v.y, times) as u16);
            }
        }
        if has[2] {
            put(out, self.held);
        }
        if has[3] {
            put16(out, self.acts.len() as u16);
            out.extend_from_slice(&self.acts);
        }
    }

    pub(crate) fn read(old: &Input, r: &mut Reader) -> Result<Input> {
        let (mut new, bits) = (old.kept(), u8_of(r)?);
        if bits > 15 {
            return Err("this isn't an input".into());
        }
        for (bit, to, times) in [(1, &mut new.walk, WALKS), (2, &mut new.look, LOOKS)] {
            if bits & bit != 0 {
                let (x, y) = (u16_of(r)? as i16, u16_of(r)? as i16);
                *to = Vec2::new(x as f32 / times, y as f32 / times);
            }
        }
        if bits & 4 != 0 {
            new.held = r.u32()?;
        }
        if bits & 8 != 0 {
            let count = u16_of(r)? as usize;
            if count > MOST_ACTS {
                return Err("too much at once in a menu".into());
            }
            new.acts = r.take(count)?.to_vec();
        }
        Ok(new)
    }
}

impl Frame {
    fn is_same_round(&self, old: &Frame) -> bool {
        self.came == 0 && self.went == 0 && self.inputs.iter().map(|i| i.0).eq(old.inputs.iter().map(|i| i.0))
    }

    /// `old` is the frame before, or an empty one if the reader may not have that.
    pub(crate) fn put(&self, old: &Frame, out: &mut Vec<u8>) {
        let is_same = self.is_same_round(old) && !old.inputs.is_empty();
        out.push(!is_same as u8);
        if !is_same {
            let who = self.inputs.iter().fold(0u32, |bits, i| bits | 1 << i.0);
            [who, self.came, self.went].iter().for_each(|bits| put(out, *bits));
        }
        let nothing = Input::default();
        for (player, input) in &self.inputs {
            input.put(if is_same { old.of(*player).unwrap_or(&nothing) } else { &nothing }, out);
        }
    }

    pub(crate) fn read(old: &Frame, r: &mut Reader) -> Result<Frame> {
        let mut new = Frame { number: old.number.wrapping_add(1), ..Frame::default() };
        let is_same = u8_of(r)? == 0;
        let who = if is_same { old.inputs.iter().fold(0u32, |bits, i| bits | 1 << i.0) } else { r.u32()? };
        if !is_same {
            (new.came, new.went) = (r.u32()?, r.u32()?);
        }
        let nothing = Input::default();
        for player in (0..32).filter(|p| who >> p & 1 != 0) {
            let before = if is_same { old.of(player).unwrap_or(&nothing) } else { &nothing };
            new.inputs.push((player, Input::read(before, r)?));
        }
        Ok(new)
    }

    pub fn of(&self, player: u32) -> Option<&Input> {
        self.inputs.iter().find(|i| i.0 == player).map(|i| &i.1)
    }
}
