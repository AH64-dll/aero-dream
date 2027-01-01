//! Draws for other programs that watch, such as the editor. They get each picture as soon as the GPU has finished it,
//! and nothing here waits for them.
use crate::show::Show;
use crate::Result;
use aero_game::Game;
use aero_gpu::{Buffer, Commands, Gpu, Memory};
use aero_live::view::{Eyes, Feed, Wish};
use aero_math::{Affine, Quat, Vec3};
use aero_render::{Eye, Targets};
use aero_script::Camera;
use aero_world::Entity;
use std::time::{Duration, Instant};

/// No faster than this, whatever the viewer's screen can do.
const EVERY: Duration = Duration::from_micros(15_500);
/// A scene that stands still is smooth after so many frames, and then only looked at now and then.
const CALM: u32 = 40;
const NOW_AND_THEN: Duration = Duration::from_millis(250);

struct Sent {
    buffer: Buffer,
    frame: u64,
    tick: u64,
    size: [u32; 2],
    eyes: Eyes,
    /// Which thing owns each pixel, for a question, and whose they are.
    owners: Option<(Buffer, [f32; 2], Vec<Entity>)>,
}

struct View {
    feed: Feed,
    /// Whose screen it shows, or empty for the game's own.
    of: String,
    targets: Targets,
    /// What the GPU still works on, oldest first.
    sent: Vec<Sent>,
    spare: Vec<Buffer>,
    drawn: Instant,
    known: (u64, Wish),
    calm: u32,
    input_active: bool,
}

#[derive(Default)]
pub struct Views {
    all: Vec<View>,
}

fn eyes_of(eye: &Eye) -> Eyes {
    let (p, r) = (eye.place.position, eye.place.rotation);
    Eyes { position: [p.x, p.y, p.z], rotation: [r.x, r.y, r.z, r.w], angle: eye.camera.angle, flat: eye.camera.flat }
}

fn eye_of(eyes: &Eyes) -> Eye {
    let ([x, y, z], [a, b, c, d]) = (eyes.position, eyes.rotation);
    let place = Affine { position: Vec3::new(x, y, z), rotation: Quat { x: a, y: b, z: c, w: d }, scale: Vec3::ONE };
    Eye { place, camera: Camera { angle: eyes.angle, flat: eyes.flat, ..Camera::default() } }
}

impl Views {
    pub fn any(&self) -> bool {
        !self.all.is_empty()
    }

    /// Something changed that isn't in the world, such as a shader.
    pub fn renew(&mut self) {
        self.all.iter_mut().for_each(|v| v.calm = 0);
    }

    /// Applies any active viewer play-in-editor input before `game.frame(...)`.
    /// Returns true when a viewer is actively driving player input.
    pub fn apply_input(&mut self, game: &mut Game) -> bool {
        let mut any = false;
        for v in &mut self.all {
            if let Some((input, look_delta)) = v.feed.take_input() {
                if input.active {
                    v.input_active = true;
                    game.person.walk = aero_math::Vec2::new(input.walk[0], input.walk[1]);
                    game.person.look += aero_math::Vec2::new(look_delta[0], look_delta[1]);
                    game.person.held = input.held;
                } else if v.input_active {
                    v.input_active = false;
                    game.person = Default::default();
                }
            }
            any |= v.input_active;
        }
        any
    }

    pub fn show(&mut self, show: &mut Show, game: &mut Game, part: f32, seconds: f32) -> Result<()> {
        for (feed, of) in std::mem::take(&mut game.views) {
            let long_ago = Instant::now() - NOW_AND_THEN;
            let targets = Targets::new(&mut show.gpu, [640, 360], 1.0)?;
            let known = (u64::MAX, Wish { size: [640, 360], eyes: None });
            self.all.push(View { feed, of, targets, sent: Vec::new(), spare: Vec::new(), drawn: long_ago, known, calm: 0, input_active: false });
        }
        let mut i = 0;
        while i < self.all.len() {
            let Some(wish) = self.all[i].feed.wish() else {
                self.all.remove(i).close(&mut show.gpu);
                continue;
            };
            self.all[i].work(show, game, wish, part, seconds)?;
            i += 1;
        }
        Ok(())
    }

    /// Gives back who watches, so that another `Show` can go on for them.
    pub fn close(&mut self, gpu: &mut Gpu) -> Vec<(Feed, String)> {
        self.all.drain(..).map(|v| v.close(gpu)).collect()
    }
}

impl View {
    fn work(&mut self, show: &mut Show, game: &Game, wish: Wish, part: f32, seconds: f32) -> Result<()> {
        while self.sent.first().is_some_and(|s| show.gpu.is_done(s.frame)) {
            let done = self.sent.remove(0);
            self.deliver(done, show, game)?;
        }
        let question = self.feed.question();
        let now = (show.known, wish);
        if now != self.known || question.is_some() {
            if wish.size != self.targets.output_size {
                let new = Targets::new(&mut show.gpu, wish.size, 1.0)?;
                std::mem::replace(&mut self.targets, new).destroy(&mut show.gpu);
                self.spare.drain(..).for_each(|b| show.gpu.destroy_buffer(&b));
            }
            self.known = now;
            self.calm = 0;
        }
        let pause = if self.calm < CALM { EVERY } else { NOW_AND_THEN };
        if question.is_none() && (self.drawn.elapsed() < pause || self.sent.len() >= 2) {
            return Ok(());
        }
        self.drawn = Instant::now();
        self.calm = self.calm.saturating_add(1);
        self.draw(show, game, wish, part, seconds, question)
    }

    fn draw(&mut self, show: &mut Show, game: &Game, wish: Wish, part: f32, seconds: f32, at: Option<[f32; 2]>) -> Result<()> {
        let own = game.screens.get(&self.of).and_then(|screen| show.eye_on(&game.world, screen, part).ok());
        let eye = wish.eyes.as_ref().map(eye_of).or(own).unwrap_or_else(|| show.scene.eye(None, part));
        let [w, h] = wish.size;
        let buffer = match self.spare.pop() {
            Some(old) => old,
            None => show.gpu.buffer(w as u64 * h as u64 * 4, Memory::Readback)?,
        };
        let mut owners = None;
        if let Some(at) = at {
            let [w, h] = self.targets.size;
            owners = Some((show.gpu.buffer(w as u64 * h as u64 * 8, Memory::Readback)?, at, Vec::new()));
        }
        // With a window the person there must not wait for things to load.
        show.renderer.waits = show.window.is_none();
        let mut c = show.gpu.begin()?;
        show.renderer.tells_owners = at.is_some();
        show.renderer.draw(&mut c, &mut self.targets, &show.scene, &eye, part, seconds)?;
        show.renderer.tells_owners = false;
        c.barrier(Commands::ALL, Commands::COPY);
        c.read_image(&self.targets.output, &buffer);
        if let Some((ids, _, who)) = &mut owners {
            c.read_image(self.targets.owners(), ids);
            who.clone_from(&show.renderer.drawn);
        }
        c.submit()?;
        let frame = show.gpu.sent();
        self.sent.push(Sent { buffer, frame, tick: game.world.tick, size: wish.size, eyes: eyes_of(&eye), owners });
        Ok(())
    }

    fn deliver(&mut self, done: Sent, show: &mut Show, game: &Game) -> Result<()> {
        let count = done.size[0] as usize * done.size[1] as usize * 4;
        self.feed.send(done.tick, done.size, done.eyes, &done.buffer.read(0, count))?;
        if done.size == self.targets.output_size {
            self.spare.push(done.buffer);
        } else {
            show.gpu.destroy_buffer(&done.buffer);
        }
        if let Some((ids, at, who)) = done.owners {
            let [w, h] = done.size;
            let pixel = (at[1] * h as f32) as u64 * w as u64 + (at[0] * w as f32) as u64;
            let owner: Vec<u32> = ids.read(pixel * 8, 1);
            show.gpu.destroy_buffer(&ids);
            let entity = owner[0].checked_sub(1).and_then(|n| who.get(n as usize)).filter(|e| game.world.is_alive(**e));
            self.feed.answer(&entity.map_or(String::new(), |e| game.world.name(*e)))?;
        }
        Ok(())
    }

    fn close(self, gpu: &mut Gpu) -> (Feed, String) {
        for sent in self.sent {
            gpu.destroy_buffer(&sent.buffer);
            if let Some((ids, ..)) = sent.owners {
                gpu.destroy_buffer(&ids);
            }
        }
        self.spare.iter().for_each(|b| gpu.destroy_buffer(b));
        self.targets.destroy(gpu);
        (self.feed, self.of)
    }
}
