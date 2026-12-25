use crate::hands::Hands;
use crate::physics::{Creatures, Physics, Physics2D};
use crate::show::Show;
use crate::{Result, Setup};
use aero_game::{guard, After, Folder, Game, Pace};
use aero_jobs::Pool;
use aero_live::{Desk, Server};
use aero_speaker::Speaker;
use aero_window::{Event, Key};
use std::time::{Duration, Instant};

/// Runs until the window closes or somebody says `quit`. Gives the program's exit code.
/// `prepare` adds what a certain game needs: systems, linked scripts, shapes.
pub fn run(setup: &Setup, prepare: &dyn Fn(&mut Game) -> Result<()>) -> i32 {
    aero_host::begin();
    let folder = match Folder::new(&setup.folder.join(".aero"), setup.guard) {
        Ok(folder) => folder,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    let play = |after: Option<After>| match Running::start(setup, folder.clone(), prepare, after).and_then(Running::go) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    };
    if setup.guard { guard(&folder, play) } else { play(None) }
}

struct Running {
    game: Game,
    show: Show,
    server: Server,
    hands: Hands,
    folder: std::path::PathBuf,
    /// Sounds stop when it goes.
    _speaker: Option<Speaker>,
    is_full: bool,
    /// A menu took the mouse from the game, which gets it back afterwards.
    is_lent: bool,
}

impl Running {
    fn start(
        setup: &Setup,
        kept: Folder,
        prepare: &dyn Fn(&mut Game) -> Result<()>,
        after: Option<After>,
    ) -> Result<Running> {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut game = Game::new(kept, Pool::new((cores / 2).clamp(1, 8)))?;
        let library = aero_render::Library::open(&setup.folder);
        library.set_maker(std::rc::Rc::new(crate::maker::Making::new(setup.folder.join(".aero/cache"))));
        // Those that lead through the game come first, so that physics has what they changed in the same tick.
        game.add_system(Box::<crate::menu::Menu>::default());
        game.add_system(Box::new(crate::parts::Parts::new(&setup.folder)));
        game.add_system(Box::<crate::timeline::Timelines>::default());
        game.add_system(Box::<crate::music::Songs>::default());
        game.add_system(Box::new(Physics::new(library.clone())));
        game.add_system(Box::<Physics2D>::default());
        game.add_system(Box::new(Creatures::new(library.clone())));
        game.add_system(Box::new(crate::animation::Playback { library: library.clone() }));
        let (sound, speaker) = crate::sound::open(setup)?;
        game.add_system(sound);
        game.start = setup.folder.join("start.aero");
        prepare(&mut game)?;
        let modules = after.as_ref().map_or(&setup.modules, |a| &a.modules);
        for said in game.begin_modules(modules)? {
            game.log.push(said);
        }
        match after {
            Some(After { why, save, stands_still, .. }) => {
                if stands_still {
                    game.pace = Pace::Step;
                }
                game.log.push(format!("WARNING {why}"));
                if let Some(save) = save {
                    game.load(&save)?;
                } else {
                    build(&mut game)?;
                }
            }
            None => build(&mut game)?,
        }
        let folder = setup.folder.join(".aero");
        let server = Server::open(&folder.join("live").to_string_lossy())?;
        let show = Show::open(setup, library)?;
        Ok(Running { game, show, server, hands: Hands::default(), folder, _speaker: speaker, is_full: false, is_lent: false })
    }

    fn go(mut self) -> Result<()> {
        let result = self.frames();
        self.show.close();
        result
    }

    fn frames(&mut self) -> Result<()> {
        let mut events = Vec::new();
        let mut last = Instant::now();
        let mut ticks = Vec::new();
        while !self.game.quit {
            let seconds = last.elapsed().as_secs_f32();
            last = Instant::now();
            if let Some(window) = &mut self.show.window {
                window.poll(&mut events);
                if window.closed() {
                    break;
                }
                self.hands.window = window.points();
                self.lend_mouse();
                events.iter().for_each(|e| self.hands.take(e));
                self.window_keys(&events);
                self.show.resize()?;
            }
            self.hands.controls(&mut self.game.person, seconds);
            self.server.work(&mut self.game);
            let dt = self.game.clock.dt;
            let show = &mut self.show;
            let stepped = self.game.pace == Pace::Step && self.game.is_played();
            if stepped {
                show.update(&self.game.world, dt);
                self.game.seen = show.draw(&self.game.world, 1.0, seconds, true)?;
                self.game.pictures = show.costs();
            }
            let part = self.game.frame(seconds, &mut |world| {
                show.update(world, dt);
                ticks.push(world.tick);
            });
            show.update(&self.game.world, dt);
            for (reply, text) in self.game.take_answers() {
                self.server.desk.answer(reply, text);
            }
            self.shots();
            if let Some(line) = self.show.refresh() {
                self.game.log.push(line);
            }
            // Without a window nobody looks, unless an agent plays.
            if !stepped && (self.show.window.is_some() || self.game.is_played()) {
                self.game.seen = self.show.draw(&self.game.world, part, seconds, false)?;
                self.game.pictures = self.show.costs();
            } else if self.game.pace == Pace::Step && ticks.is_empty() {
                std::thread::sleep(Duration::from_millis(3));
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
            ticks.clear();
        }
        Ok(())
    }

    /// A menu needs a mouse that points, and a game one that turns.
    fn lend_mouse(&mut self) {
        let Some(window) = &mut self.show.window else { return };
        let in_menu = crate::menu::is_open(&self.game.world);
        if in_menu != self.hands.in_menu {
            self.hands.in_menu = in_menu;
            let captured = !in_menu && self.is_lent;
            self.is_lent = in_menu && self.hands.is_captured;
            if captured != self.hands.is_captured {
                self.hands.is_captured = captured;
                window.capture_mouse(captured);
            }
        }
    }

    fn window_keys(&mut self, events: &[Event]) {
        let Some(window) = &mut self.show.window else { return };
        for event in events {
            let capture = match event {
                Event::MouseButton { down: true, .. } if !self.hands.in_menu => true,
                Event::Key { key: Key::Escape, down: true, .. } | Event::Focus(false) => false,
                Event::Key { key: Key::F11, down: true, repeat: false } => {
                    self.is_full = !self.is_full;
                    window.set_fullscreen(self.is_full);
                    continue;
                }
                _ => continue,
            };
            if capture != self.hands.is_captured {
                self.hands.is_captured = capture;
                window.capture_mouse(capture);
            }
        }
    }

    fn shots(&mut self) {
        for shot in std::mem::take(&mut self.game.shots) {
            let done = self.show.shoot(&self.game, &shot, &self.folder);
            self.server.desk.answer(shot.reply, done);
        }
    }
}

/// The first world, from the same commands that agents use.
fn build(game: &mut Game) -> Result<()> {
    let path = game.start.clone();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    Desk::new().startup(game, &text).map_err(|why| format!("{}: {why}", path.display()))
}
