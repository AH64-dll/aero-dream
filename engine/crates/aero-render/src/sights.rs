//! What fills the player's screen, for agents that play and for games that want to know what a player looks at.
use crate::{Eye, Renderer, Result, Scene, Targets};
use aero_gpu::{Buffer, Commands, Gpu, Memory, FRAMES};
use aero_math::{Mat4, Vec2, Vec3};
use aero_world::Entity;

/// One thing on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    pub entity: Entity,
    /// Degrees from the middle of the picture, or metres if the camera is flat.
    pub right: f32,
    pub up: f32,
    pub metres: f32,
    /// How much of the picture it fills, from 0 to 1.
    pub part: f32,
    /// Its middle on the picture, from 0,0 at the top left to 1,1.
    pub at: Vec2,
}

struct Asked {
    gpu: Buffer,
    cpu: Buffer,
    room: u32,
    who: Vec<(Entity, Vec3)>,
    back: Mat4,
    from: Eye,
    size: Vec2,
}

/// Asks in one frame and hears in a later one, so that nothing waits.
#[derive(Default)]
pub struct Sights {
    asked: Vec<Option<Asked>>,
    turn: usize,
}

impl Sights {
    pub fn new() -> Self {
        Self::default()
    }

    /// After `Renderer::draw`, in the same frame.
    pub fn ask(&mut self, c: &mut Commands, renderer: &Renderer, targets: &Targets, scene: &Scene, eye: &Eye) -> Result<()> {
        // The GPU may still write what the last frames asked for.
        self.asked.resize_with(FRAMES + 1, || None);
        self.turn = (self.turn + 1) % self.asked.len();
        let count = (renderer.drawn.len() + renderer.flats.patches.len()) as u32;
        let old = self.asked[self.turn].take();
        let (gpu, cpu, room) = match old {
            Some(old) if old.room >= count => (old.gpu, old.cpu, old.room),
            old => {
                if let Some(old) = old {
                    c.gpu.destroy_buffer(&old.gpu);
                    c.gpu.destroy_buffer(&old.cpu);
                }
                let room = count.next_power_of_two().max(1024);
                let bytes = room as u64 * 16;
                (c.gpu.buffer(bytes, Memory::Gpu)?, c.gpu.buffer(bytes, Memory::Readback)?, room)
            }
        };
        c.fill(&gpu, 0);
        c.barrier(Commands::ALL, Commands::COMPUTE);
        renderer.count_pixels(c, targets, &gpu)?;
        c.barrier(Commands::COMPUTE, Commands::COPY);
        c.copy(&gpu.whole(), &cpu, 0);
        let size = Vec2::new(targets.size[0] as f32, targets.size[1] as f32);
        let place = |e: &Entity| (*e, scene.place(*e, 1.0).map_or(eye.place.position, |p| p.position));
        let flat = renderer.flats.patches.iter().map(|p| &p.0);
        let who = renderer.drawn.iter().chain(flat).map(place).collect();
        let back = eye.matrix(size, Vec2::ZERO).inverse();
        self.asked[self.turn] = Some(Asked { gpu, cpu, room, who, back, from: *eye, size });
        Ok(())
    }

    /// What the screen showed a few frames ago. Call it after `Gpu::begin` and before `ask`.
    pub fn hear(&self) -> Vec<Sight> {
        if self.asked.is_empty() {
            return Vec::new();
        }
        let Some(asked) = &self.asked[(self.turn + 1) % self.asked.len()] else { return Vec::new() };
        Self::read(asked)
    }

    /// Stepped play needs the current screen before it chooses the next input.
    pub fn latest(&self, gpu: &Gpu) -> Result<Vec<Sight>> {
        gpu.wait()?;
        Ok(self.asked.get(self.turn).and_then(Option::as_ref).map_or_else(Vec::new, Self::read))
    }

    fn read(asked: &Asked) -> Vec<Sight> {
        let counts: Vec<[u32; 4]> = asked.cpu.read(0, asked.who.len());
        let whole = asked.size.x * asked.size.y / 4.0;
        let mut out = Vec::new();
        for ((entity, position), [pixels, x, y, _]) in asked.who.iter().zip(counts) {
            // A pixel or two is nothing that a person would notice.
            if pixels < 3 {
                continue;
            }
            let middle = Vec2::new(x as f32, y as f32) * 16.0 / pixels as f32;
            let screen = Vec3::new(middle.x / asked.size.x * 2.0 - 1.0, middle.y / asked.size.y * 2.0 - 1.0, 0.5);
            let far = asked.back * screen.extend(1.0);
            let far = far.xyz() / far.w;
            let eye = &asked.from.place;
            let local = eye.rotation.conjugate() * (far - eye.position);
            let is_flat = asked.from.camera.flat > 0.0;
            let along = (local.x * local.x + local.z * local.z).sqrt();
            out.push(Sight {
                entity: *entity,
                right: if is_flat { local.x } else { aero_math::atan2(local.x, -local.z).to_degrees() },
                up: if is_flat { local.y } else { aero_math::atan2(local.y, along).to_degrees() },
                metres: position.distance(eye.position),
                part: pixels as f32 / whole,
                at: Vec2::new(middle.x / asked.size.x, middle.y / asked.size.y),
            });
        }
        out
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        for asked in self.asked.into_iter().flatten() {
            gpu.destroy_buffer(&asked.gpu);
            gpu.destroy_buffer(&asked.cpu);
        }
    }
}
