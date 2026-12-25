//! Tries a new module in a forked copy of the program, while the game goes on.
use crate::library::{Child, Ended};
use crate::scripts::{Clock, Scripts, Side};
use crate::{Module, Result};
use aero_world::{Kind, World};

#[derive(Debug, PartialEq, Clone)]
pub enum Verdict {
    /// Ask again in a later frame.
    Running,
    Good,
    /// Why the module must not be used.
    Bad(String),
}

pub struct Trial {
    child: Child,
    seconds: u32,
}

const NOT_LOADED: i32 = 10;
const NOT_FINITE: i32 = 11;

impl Trial {
    /// The copy shares memory with the game until one of them writes, so even a large world starts in about a
    /// millisecond. It runs only scripts, no physics: the copy has no worker threads.
    pub fn start(world: &World, modules: &[Module], name: &str, path: &str, clock: Clock, ticks: u32) -> Result<Trial> {
        let seconds = 5;
        let child = Child::start(seconds, || {
            let Ok(module) = Module::open(name, path) else { return NOT_LOADED };
            let (mut world, mut scripts) = (world.clone(), Scripts::new());
            for old in modules.iter().filter(|m| m.name != name) {
                if scripts.put(&mut world, old.clone()).is_err() {
                    return NOT_LOADED;
                }
            }
            if scripts.put(&mut world, module).is_err() {
                return NOT_LOADED;
            }
            let was_finite = is_finite(&world);
            for _ in 0..ticks {
                let mut log = Vec::new();
                scripts.run(&mut world, clock, &mut Side { ray: &|_| None, log: &mut log });
                world.end_tick();
            }
            if was_finite && !is_finite(&world) { NOT_FINITE } else { 0 }
        })?;
        Ok(Trial { child, seconds })
    }

    /// Doesn't wait.
    pub fn verdict(&mut self) -> Verdict {
        let why = match self.child.ended() {
            Ended::Not => return Verdict::Running,
            Ended::Code(0) => return Verdict::Good,
            Ended::Code(NOT_LOADED) => "it can't be loaded".into(),
            Ended::Code(NOT_FINITE) => "it wrote a number that isn't finite, such as 0/0".into(),
            Ended::Code(n) => format!("it ended the program with code {n}"),
            Ended::Signal(14) => format!("it hangs: no answer after {} s", self.seconds),
            Ended::Signal(4 | 6) => "it panicked. The message is in the program's output".into(),
            Ended::Signal(11) => "it touched memory that isn't its own".into(),
            Ended::Signal(n) => format!("it was stopped by signal {n}"),
        };
        Verdict::Bad(why)
    }
}

/// No float anywhere is infinite or not a number.
fn is_finite(world: &World) -> bool {
    world.tables().iter().all(|table| {
        let stride = table.stride();
        let floats: Vec<usize> = table
            .schema()
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::F32 | Kind::Vec2 | Kind::Vec3 | Kind::Vec4 | Kind::Quat))
            .flat_map(|f| (0..f.kind.size() as usize / 4).map(move |i| f.offset as usize / 4 + i))
            .collect();
        stride == 0
            || table.words().chunks_exact(stride).all(|row| floats.iter().all(|i| f32::from_bits(row[*i]).is_finite()))
    })
}
