//! Where the joints of figures are. Animation works them out at the end of each tick, and until the next one everybody
//! may ask: scripts, sounds, lights, and whatever hangs on a hand. They are saved with the world, because scripts
//! decide by them.
use crate::bytes::{put, put_text, put_words, Reader};
use crate::{Entity, Result, World};
use aero_math::{Affine, Quat, Vec3};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
struct Figure {
    generation: u32,
    /// Shared by all figures of one build.
    names: Arc<Vec<String>>,
    /// Seen from the figure, in the order of the names.
    places: Vec<Affine>,
}

#[derive(Clone, Default, Debug)]
pub struct Joints {
    figures: BTreeMap<u32, Figure>,
    /// Goes up when any of them moved.
    pub version: u64,
}

/// Whether two names mean the same joint: `hand_r`, `Hand.R` and `handr` do.
pub fn is_same_joint(a: &str, b: &str) -> bool {
    fn plain(s: &str) -> impl Iterator<Item = u8> + '_ {
        s.bytes().filter(u8::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase())
    }
    plain(a).eq(plain(b))
}

impl Joints {
    pub fn put(&mut self, e: Entity, names: &Arc<Vec<String>>, places: &[Affine]) {
        match self.figures.get_mut(&e.index) {
            Some(f) if f.generation == e.generation && Arc::ptr_eq(&f.names, names) && f.places.len() == places.len() => {
                if f.places != places {
                    f.places.copy_from_slice(places);
                    self.version += 1;
                }
            }
            _ => {
                self.figures.insert(e.index, Figure { generation: e.generation, names: names.clone(), places: places.to_vec() });
                self.version += 1;
            }
        }
    }

    /// Seen from the figure itself. `None` if it has no such joint, or no pose yet.
    pub fn of(&self, e: Entity, joint: &str) -> Option<Affine> {
        let f = self.figures.get(&e.index).filter(|f| f.generation == e.generation)?;
        let number = f.names.iter().position(|n| is_same_joint(n, joint))?;
        f.places.get(number).copied()
    }

    pub fn has(&self, e: Entity) -> bool {
        self.figures.get(&e.index).is_some_and(|f| f.generation == e.generation)
    }

    /// Forgets the others.
    pub fn keep(&mut self, mut stays: impl FnMut(u32) -> bool) {
        let before = self.figures.len();
        self.figures.retain(|index, _| stays(*index));
        self.version += (self.figures.len() != before) as u64;
    }

    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        let mut lists: Vec<&Arc<Vec<String>>> = Vec::new();
        let numbers: Vec<u32> = self.figures.values().map(|f| {
            lists.iter().position(|l| *l == &f.names).unwrap_or_else(|| {
                lists.push(&f.names);
                lists.len() - 1
            }) as u32
        }).collect();
        put(out, lists.len() as u32);
        for list in lists {
            put(out, list.len() as u32);
            list.iter().for_each(|n| put_text(out, n));
        }
        put(out, self.figures.len() as u32);
        for ((index, f), number) in self.figures.iter().zip(numbers) {
            put_words(out, &[*index, f.generation, number, f.places.len() as u32]);
            for a in &f.places {
                let (p, q, s) = (a.position, a.rotation, a.scale);
                put_words(out, &[p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z].map(f32::to_bits));
            }
        }
    }

    pub(crate) fn load(r: &mut Reader, world: &World) -> Result<Joints> {
        let mut lists = Vec::new();
        for _ in 0..r.count(4)? {
            lists.push(Arc::new((0..r.count(4)?).map(|_| r.text()).collect::<Result<Vec<_>>>()?));
        }
        let mut out = Joints { version: 1, ..Joints::default() };
        for _ in 0..r.count(16)? {
            let (index, generation, list) = (r.u32()?, r.u32()?, r.u32()?);
            let mut places = Vec::new();
            for _ in 0..r.count(40)? {
                let w: Vec<f32> = r.words(10)?.into_iter().map(f32::from_bits).collect();
                places.push(Affine { position: Vec3::new(w[0], w[1], w[2]), rotation: Quat::new(w[3], w[4], w[5], w[6]), scale: Vec3::new(w[7], w[8], w[9]) });
            }
            let names: &Arc<Vec<String>> = lists.get(list as usize).ok_or("joints without names")?;
            if world.is_alive(Entity { index, generation }) {
                out.figures.insert(index, Figure { generation, names: names.clone(), places });
            }
        }
        Ok(out)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.figures.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_generations() {
        let mut w = World::new();
        let toy = w.spawn(Some("toy"));
        let names = Arc::new(vec!["pelvis".to_string(), "Hand.R".to_string()]);
        let hand = Affine { position: Vec3::new(0.4, 0.2, 0.0), ..Affine::IDENTITY };
        w.joints.put(toy, &names, &[Affine::IDENTITY, hand]);
        assert_eq!(w.joints.of(toy, "hand_r"), Some(hand));
        assert_eq!(w.joints.of(toy, "hand_l"), None);
        let version = w.joints.version;
        w.joints.put(toy, &names, &[Affine::IDENTITY, hand]);
        assert_eq!(w.joints.version, version, "nothing moved");
        // It comes back with the world, and whoever takes over the number has no hands yet.
        let back = World::load(&w.save()).unwrap();
        assert_eq!(back.joints.of(toy, "hand_r"), Some(hand));
        assert!(back.save() == w.save());
        w.despawn(toy);
        let next = w.spawn(Some("next"));
        assert_eq!(next.index, toy.index);
        assert_eq!(w.joints.of(next, "hand_r"), None);
    }
}
