//! Plays `music`: one song after the other, each on an entity with a `sound` that this system makes and removes.
use aero_game::{Around, System};
use aero_script::{row_of, rows, rows_mut, Component, Music, Sound, SoundMeta};
use aero_world::bytes::{put, put_words, Reader};
use aero_world::{Entity, Event, Text, Value, World};
use aero_math::Vec3;

type Result<T> = std::result::Result<T, String>;

/// The mixer's channel for music. See `aero_sound::BUS_MUSIC`.
const BUS: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Voice {
    owner: Entity,
    entity: Entity,
    song: Text,
    /// The second one, which follows the tension.
    is_layer: bool,
    /// From 0 to 1.
    loud: f32,
    /// Ticks since it began, which is how the beat is known.
    since: u32,
    /// Another song took its place, and it only fades out.
    leaves: bool,
}

#[derive(Default)]
pub(crate) struct Songs {
    voices: Vec<Voice>,
}

fn sing(world: &mut World, owner: Entity, song: Text, is_layer: bool, loud: f32) -> Option<Voice> {
    let entity = world.spawn(Some("music-voice"));
    for name in [Sound::NAME, SoundMeta::NAME] {
        let table = world.table_number(name).ok()?;
        world.add(entity, table).ok()?;
    }
    let row = world.table(Sound::NAME).ok()?.row_of(entity.index)?;
    *rows_mut::<Sound>(world).get_mut(row)? = Sound { source: song, volume: 0.0, looping: 1, reach: 0.0, ..Sound::default() };
    let row = world.table(SoundMeta::NAME).ok()?.row_of(entity.index)?;
    // More important than any other sound, or a loud fight would silence it.
    *rows_mut::<SoundMeta>(world).get_mut(row)? = SoundMeta { bus: BUS, priority: 255, ..SoundMeta::default() };
    Some(Voice { owner, entity, song, is_layer, loud, since: 0, leaves: false })
}

/// The number of the beat after so many ticks, from 0 on.
fn beat_at(ticks: u32, bpm: f32, dt: f32) -> u32 {
    // A bit later than it is, so that a beat that falls on a tick isn't missed by a rounding.
    (ticks as f32 * dt * bpm / 60.0 + 1e-3) as u32
}

impl System for Songs {
    fn name(&self) -> &'static str {
        "music"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.voices.iter_mut().for_each(|v| v.since = v.since.saturating_add(1));
        let (entities, list) = rows::<Music>(world);
        if list.is_empty() && self.voices.is_empty() {
            return;
        }
        let all: Vec<(Entity, Music)> = entities.iter().zip(list).filter_map(|(e, m)| Some((world.entity(*e)?, *m))).collect();
        for (owner, music) in &all {
            let is_first = !self.voices.iter().any(|v| v.owner == *owner);
            let plays = |song: Text, is_layer| {
                let mut now = self.voices.iter().filter(|v| v.owner == *owner && v.is_layer == is_layer && !v.leaves);
                if song.0 == 0 { now.next().is_none() } else { now.any(|v| v.song == song) }
            };
            // Both begin in the same tick, or they wouldn't be in time with each other.
            if plays(music.song, false) && plays(music.layer, true) {
                continue;
            }
            if let Some(now) = self.voices.iter().find(|v| v.owner == *owner && !v.leaves).filter(|_| music.bpm > 0.0) {
                let bar = |ticks| beat_at(ticks, music.bpm, around.dt) / music.beats.max(1);
                if bar(now.since) == bar(now.since - 1) {
                    continue;
                }
            }
            let is_same_song = self.voices.iter().any(|v| v.owner == *owner && !v.is_layer && v.song == music.song);
            if is_same_song && music.layer.0 != 0 {
                // A new layer for an old song: the song begins again with it.
                for voice in self.voices.iter_mut().filter(|v| v.owner == *owner) {
                    voice.song = Text(u32::MAX);
                }
            }
            // One that comes back while it still fades goes on where it is.
            for voice in self.voices.iter_mut().filter(|v| v.owner == *owner) {
                voice.leaves = voice.song != if voice.is_layer { music.layer } else { music.song };
            }
            let loud = if is_first { 1.0 } else { 0.0 };
            for (song, is_layer) in [(music.song, false), (music.layer, true)] {
                let is_there = |v: &Voice| v.owner == *owner && v.song == song && v.is_layer == is_layer;
                if song.0 != 0 && !self.voices.iter().any(is_there) {
                    let loud = if is_layer { loud * music.tension } else { loud };
                    self.voices.extend(sing(world, *owner, song, is_layer, loud));
                }
            }
        }
        for voice in &mut self.voices {
            let music = all.iter().find(|m| m.0 == voice.owner).map(|m| m.1);
            let goal = match music {
                Some(m) if !voice.leaves => if voice.is_layer { m.tension } else { 1.0 },
                _ => 0.0,
            };
            let music = music.unwrap_or_default();
            let step = around.dt / music.fade.max(0.02);
            voice.loud += (goal - voice.loud).clamp(-step, step);
            let volume = voice.loud * music.volume;
            let row = world.table(Sound::NAME).ok().and_then(|t| t.row_of(voice.entity.index));
            let is_new = row_of::<Sound>(world, voice.entity.index).is_some_and(|s| s.volume != volume);
            if let Some(row) = row.filter(|_| is_new && world.is_alive(voice.entity)) {
                rows_mut::<Sound>(world)[row].volume = volume;
            }
        }
        let wanted = |v: &Voice| !v.leaves && all.iter().any(|(e, _)| *e == v.owner);
        self.voices.retain(|v| {
            let stays = (v.loud > 0.0 || wanted(v)) && world.is_alive(v.entity);
            if !stays {
                world.despawn(v.entity);
            }
            stays
        });
        for (owner, music) in all {
            let now = self.voices.iter().filter(|v| v.owner == owner && !v.leaves).map(|v| v.since).next();
            let beat = now.filter(|_| music.bpm > 0.0).map_or(0, |ticks| beat_at(ticks, music.bpm, around.dt) + 1);
            if beat == music.beat || world.set(owner, Music::NAME, "beat", &Value::U32(beat)).is_err() || beat == 0 {
                continue;
            }
            let kind = world.texts.put("beat");
            let in_bar = (beat - 1) % music.beats.max(1) + 1;
            world.events.send(Event { kind, source: owner, target: Entity::NONE, value: in_bar as f32, at: Vec3::ZERO });
        }
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, self.voices.len() as u32);
        for v in &self.voices {
            let (o, e) = (v.owner, v.entity);
            let how = v.is_layer as u32 | (v.leaves as u32) << 1;
            put_words(&mut out, &[o.index, o.generation, e.index, e.generation, v.song.0, how, v.loud.to_bits(), v.since]);
        }
        out
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> Result<()> {
        let mut voices = Vec::new();
        if !bytes.is_empty() {
            let mut r = Reader::new(bytes);
            for _ in 0..r.count(32)? {
                let w = r.words(8)?;
                let loud = f32::from_bits(w[6]);
                if !loud.is_finite() {
                    return Err("the music holds broken numbers".into());
                }
                voices.push(Voice {
                    owner: Entity { index: w[0], generation: w[1] },
                    entity: Entity { index: w[2], generation: w[3] },
                    song: Text(w[4]),
                    is_layer: w[5] & 1 != 0,
                    loud,
                    since: w[7],
                    leaves: w[5] & 2 != 0,
                });
            }
        }
        self.voices = voices;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;

    fn volumes(world: &World) -> Vec<(String, f32)> {
        rows::<Sound>(world).1.iter().map(|s| (world.texts.get(s.source).to_string(), s.volume)).collect()
    }

    #[test]
    fn one_song_fades_into_the_next() {
        let mut world = World::new();
        for schema in aero_script::engine_schemas() {
            world.define(schema).unwrap();
        }
        aero_live::build_all(&mut world, "add music music song=calm.ogg volume=0.5 fade=1").unwrap();
        let (mut songs, pool) = (Songs::default(), Pool::new(1));
        let go = |songs: &mut Songs, world: &mut World, ticks| {
            for _ in 0..ticks {
                songs.step(world, &Around::alone(&pool, 0.1));
                world.end_tick();
            }
        };
        go(&mut songs, &mut world, 1);
        assert_eq!(volumes(&world), [("calm.ogg".to_string(), 0.5)]);
        aero_live::build_all(&mut world, "set music.music.song=fight.ogg music.music.layer=drums.ogg music.music.tension=0.5").unwrap();
        go(&mut songs, &mut world, 5);
        let now = volumes(&world);
        assert_eq!(now.len(), 3);
        assert!(now.iter().all(|v| (v.1 - 0.25).abs() < 1e-4), "{now:?}");
        go(&mut songs, &mut world, 10);
        let mut now = volumes(&world);
        now.sort_by(|a, b| a.0.cmp(&b.0));
        assert!(now.len() == 2 && (now[0].1 - 0.25).abs() < 1e-4 && (now[1].1 - 0.5).abs() < 1e-4, "{now:?}");
        // It ends with its owner, and nothing is left over.
        aero_live::build_all(&mut world, "del music").unwrap();
        go(&mut songs, &mut world, 100);
        assert!(volumes(&world).is_empty() && world.count() == 0);
    }
}
