use crate::hands::Hands;
use crate::ground::{Floor, Ground};
use crate::interface::{self, Interface, SharedUi};
use crate::physics::{Creatures, NavBridge, Physics, Physics2D};
use crate::show::Show;
use crate::view::Views;
use crate::{Result, Setup};
use aero_game::{guard, After, Folder, Game, Pace};
use aero_jobs::Pool;
use aero_live::Server;
use aero_speaker::Speaker;
use aero_window::{Event, Key};
use std::time::{Duration, Instant};

/// Runs until the window closes or somebody says `quit`. Gives the program's exit code.
/// `prepare` adds what a certain game needs: systems, linked scripts, shapes.
pub fn run(setup: &Setup, prepare: &dyn Fn(&mut Game) -> Result<()>) -> i32 {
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
    views: Views,
    ui: SharedUi,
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
        let floor = Floor::default();
        let nav = NavBridge::default();
        game.add_system(Box::new(aero_groups::Groups::new(&setup.folder)));
        game.add_system(Box::new(crate::mover::Steer));
        game.add_system(Box::new(Ground::new(library.clone(), floor.clone())));
        game.add_system(Box::new(Physics::new(library.clone(), floor.clone(), nav.clone())));
        game.add_system(Box::new(crate::marks::Marks { library: library.clone() }));
        game.add_system(Box::new(crate::trails::Trails { library: library.clone() }));
        game.add_system(Box::<Physics2D>::default());
        game.add_system(Box::new(crate::mover::Follow));
        game.add_system(Box::new(Creatures::new(nav)));
        game.add_system(Box::new(crate::animation::Playback::new(library.clone())));
        let (sound, speaker) = crate::sound::open(setup)?;
        game.add_system(sound);
        let ui_path = interface::find_ui_file(&setup.folder);
        let ui = std::rc::Rc::new(std::cell::RefCell::new(aero_ui::UiSystem::new(ui_path)));
        game.add_system(Box::new(Interface::new(ui.clone())));
        game.start = setup.folder.join("start.aero");
        prepare(&mut game)?;
        let modules = after.as_ref().map_or(&setup.modules, |a| &a.modules);
        for (name, path) in modules {
            let said = game.open_module(name, path)?;
            game.log.push(said);
        }
        match after {
            Some(After { why, save, .. }) => {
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
        game.is_watched = show.window.is_some();
        Ok(Running { game, show, server, hands: Hands::default(), folder, _speaker: speaker, is_full: false, views: Views::default(), ui })
    }

    fn go(mut self) -> Result<()> {
        let result = self.frames();
        self.views.close(&mut self.show.gpu);
        self.show.close();
        result
    }

    fn frames(&mut self) -> Result<()> {
        let mut events = Vec::new();
        let mut game_events = Vec::new();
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
                let (px, pt) = (window.pixels(), window.points());
                let pscale = [px[0] as f32 / pt[0].max(1) as f32, px[1] as f32 / pt[1].max(1) as f32];
                interface::filter_events(&self.ui, &events, &mut game_events, pscale);
                game_events.iter().for_each(|e| self.hands.take(e));
                self.window_keys(&game_events);
                self.show.resize()?;
            }
            self.hands.controls(&mut self.game.person, seconds);
            self.server.work(&mut self.game);
            let dt = self.game.clock.dt;
            let show = &mut self.show;
            let stepped = self.game.pace == Pace::Step && self.game.is_played();
            if stepped {
                show.update(&self.game.world, dt);
                show.paint_ui(&self.ui);
                self.game.seen = show.draw(&self.game.world, 1.0, seconds, true, true)?;
                self.game.pictures = show.costs();
            }
            let part = self.game.frame(seconds, &mut |world| {
                show.update(world, dt);
                ticks.push(world.tick);
            });
            show.update(&self.game.world, dt);
            self.views.show(show, &mut self.game, if stepped { 1.0 } else { part }, seconds)?;
            self.game.is_watched = self.show.window.is_some() || self.views.any();
            for (reply, text) in self.game.take_answers() {
                self.server.desk.answer(reply, text);
            }
            self.shots();
            self.game.refresh();
            if let Some(line) = self.show.refresh() {
                self.views.renew();
                self.game.log.push(line);
            }
            // Without a window nobody looks, unless an agent plays.
            if !stepped && (self.show.window.is_some() || self.game.is_played()) {
                // People see for themselves.
                self.show.paint_ui(&self.ui);
                self.game.seen = self.show.draw(&self.game.world, part, seconds, self.game.is_played(), false)?;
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

    fn window_keys(&mut self, events: &[Event]) {
        let Some(window) = &mut self.show.window else { return };
        for event in events {
            let capture = match event {
                Event::MouseButton { down: true, .. } => true,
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
            let mut done = self.show.shoot(&self.game, &shot, &self.folder, &self.ui);
            if shot.in_words {
                let ui_words = interface::pressable_summary(&self.ui);
                if !ui_words.is_empty() {
                    done = done.map(|s| if s.is_empty() { ui_words.clone() } else { format!("{s}\n{ui_words}") });
                }
            }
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
    game.begin(&text).map_err(|why| format!("{}: {why}", path.display()))
}
