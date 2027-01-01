use crate::fingers::Fingers;
use crate::hands::Hands;
use crate::ground::{Floor, Ground};
use crate::interface::{self, Interface, SharedUi};
use crate::physics::{Creatures, Physics, Physics2D};
use crate::show::Show;
use crate::view::Views;
use crate::{Result, Setup};
use aero_game::{crash, guard, After, Folder, Game, Pace};
use aero_jobs::Pool;
use aero_live::Server;
use aero_window::{Event, Key};
use std::time::{Duration, Instant};

/// Runs until the window closes or somebody says `quit`. Gives the program's exit code.
/// `prepare` adds what a certain game needs: systems, linked scripts, shapes.
pub fn run(setup: &Setup, prepare: &dyn Fn(&mut Game) -> Result<()>) -> i32 {
    aero_host::begin();
    // Only supervised, hidden commands pass a private stdin pipe. The server
    // checks it even during a film, so cancelling its launcher leaves no player.
    if setup.hidden && !setup.guard && std::env::var_os("AERO_OWNER_PIPE").is_some() {
        std::thread::spawn(|| {
            use std::io::Read;
            let _ = std::io::stdin().read(&mut [0u8; 1]);
            crate::film::OWNER_GONE.store(true, std::sync::atomic::Ordering::Release);
        });
    }
    // Whoever sits at this computer comes first, and there is no way back. So not the game itself, which they may want to play.
    if setup.is_copy && setup.benchmark.is_none() {
        aero_jobs::give_way(5);
    }
    let folder = match Folder::new(&setup.state, setup.guard) {
        Ok(folder) => folder,
        Err(why) => {
            eprintln!("{why}");
            say(setup, &why);
            return 1;
        }
    };
    let play = |after: Option<After>| {
        let system = (std::env::consts::OS, std::env::consts::ARCH);
        crash::begin(&folder, &format!("{} with Aero {} on {} {}", setup.title, env!("CARGO_PKG_VERSION"), system.0, system.1));
        match Running::start(setup, folder.clone(), prepare, after).and_then(Running::go) {
            Ok(()) => 0,
            Err(why) => {
                eprintln!("{why}");
                crash::failed(&folder, &why);
                say(setup, &why);
                1
            }
        }
    };
    if !setup.guard {
        return play(None);
    }
    let code = guard(&folder, play);
    // Not when somebody ended it.
    if code > 128 && ![1, 2, 9, 15].contains(&(code - 128)) {
        say(setup, "The game crashed again and again, so it stays closed.");
    }
    code
}

/// A hidden game gives the graphics card back when nobody wanted a picture for so long.
const DARK: Duration = Duration::from_secs(60);
/// And its time stands still when nobody wanted anything.
const DOZE: Duration = Duration::from_secs(30);
/// An agent's own copy ends when it was forgotten for so long.
const FORGOTTEN: Duration = Duration::from_secs(30 * 60);
/// And so does the one that all share, unless it holds edits that nobody kept.
const ABANDONED: Duration = Duration::from_secs(3 * 60 * 60);

/// Several hidden games may run at once, one for each agent, and a tick is hardly quicker with more helpers.
fn helpers(setup: &Setup) -> Pool {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let most = if setup.hidden && setup.benchmark.is_none() { 3 } else { 8 };
    Pool::new((cores / 2).clamp(1, most))
}

/// Tells the player of a finished game why it ends. Nobody sees what it prints.
fn say(setup: &Setup, why: &str) {
    if setup.live || setup.hidden {
        return;
    }
    let report = setup.state.join(crash::REPORT);
    let more = if report.is_file() { format!("\n\nMore is in {}", report.display()) } else { String::new() };
    aero_window::say(&setup.title, &format!("{why}{more}"));
}

struct Running {
    setup: Setup,
    library: aero_render::Library,
    benchmark: Option<crate::benchmark::Benchmark>,
    game: Game,
    /// A hidden game has it only while somebody wants pictures: the driver takes hundreds of megabytes on the card for it.
    show: Option<Show>,
    /// Finds out whether there is a card at all.
    lacks: Option<std::thread::JoinHandle<Result<()>>>,
    /// When the last picture was wanted.
    wanted: Instant,
    /// Finished games have none.
    server: Option<Server>,
    hands: Hands,
    /// What an agent presses.
    fingers: Option<Fingers>,
    folder: std::path::PathBuf,
    ears: crate::sound::Ears,
    /// Nobody saw it when it began, so closing its window doesn't end it.
    began_hidden: bool,
    is_full: bool,
    views: Views,
    ui: SharedUi,
    impacts: interface::SharedImpacts,
    film_queue: crate::scenes::FilmQueue,
}

impl Running {
    fn start(
        setup: &Setup,
        kept: Folder,
        prepare: &dyn Fn(&mut Game) -> Result<()>,
        after: Option<After>,
    ) -> Result<Running> {
        let began = Instant::now();
        let crashes = kept.clone();
        let mut game = Game::new(kept, helpers(setup))?;
        let library = aero_render::Library::open(&setup.folder);
        let floor = Floor::default();
        let coming = aero_groups::Coming::default();
        game.add_system(Box::new(aero_groups::Groups::new(&setup.folder).telling(coming.clone())));
        let film_queue: crate::scenes::FilmQueue = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        game.add_system(Box::new(crate::scenes::Scenes::new(setup.folder.clone(), film_queue.clone())));
        game.add_system(Box::<crate::tween::Tweens>::default());
        game.add_system(Box::<crate::states::Machines>::default());
        game.add_system(Box::<crate::music::Songs>::default());
        game.add_system(Box::new(crate::seats::Board));
        game.add_system(Box::new(crate::mover::Steer));
        game.add_system(Box::<crate::moving::Ways>::default());
        game.add_system(Box::new(Ground::new(library.clone(), floor.clone())));
        let hits = aero_game::Hits::default();
        let impacts = interface::SharedImpacts::default();
        let figures = crate::physics::Figures::default();
        game.add_system(Box::new(Physics::new(library.clone(), floor.clone(), hits.clone(), impacts.clone()).with_figures(figures.clone()).hearing(coming)));
        game.add_system(Box::new(crate::marks::Marks { library: library.clone() }));
        game.add_system(Box::new(crate::trails::Trails { library: library.clone() }));
        game.add_system(Box::<Physics2D>::default());
        game.add_system(Box::new(crate::agile::Agility::new(library.folder(), setup.motions.clone())));
        game.add_system(Box::<crate::seats::Carry>::default());
        game.add_system(Box::new(crate::mover::Follow));
        game.add_system(Box::<Creatures>::default());
        game.add_system(Box::new(crate::animation::Playback::with_waits(library.clone(), setup.hidden, setup.motions.clone()).with_figures(figures)));
        let (sound, ears) = crate::sound::open(setup, hits.clone())?;
        game.add_system(sound);
        let ui_path = interface::find_ui_file(&setup.folder);
        let ui = std::rc::Rc::new(std::cell::RefCell::new(aero_ui::UiSystem::new(ui_path)));
        game.add_system(Box::new(Interface::new(ui.clone(), impacts.clone(), hits, setup.folder.clone())));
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
        game.lag = setup.lag;
        if let Some(port) = setup.host {
            let said = game.host(port)?;
            game.log.push(said);
        }
        if let Some(to) = &setup.join {
            game.join((to != "any").then_some(to))?;
        }
        let folder = setup.state.clone();
        let server = setup.live.then(|| Server::open(&folder.join("live").to_string_lossy())).transpose()?;
        let (world, drawing) = (began.elapsed(), Instant::now());
        // Without a window nobody may ever want a picture. Who checks shaders or measures does.
        let is_later = setup.hidden && setup.benchmark.is_none() && !setup.validate && server.is_some();
        // But what will never show a picture says so soon. Drivers take a while to answer, and nobody waits for that.
        let lacks = is_later.then(|| std::thread::spawn(aero_gpu::has_vulkan));
        let show = if is_later { None } else { Some(Show::open(setup, library.clone())?) };
        if setup.live {
            // For `open`, which tells where its time went.
            let drawing = if is_later { "drawing with the first picture".into() } else { format!("drawing {} ms", drawing.elapsed().as_millis()) };
            let _ = std::fs::write(folder.join("opened"), format!("the world {} ms, {drawing}", world.as_millis()));
        }
        let card = show.as_ref().map_or("none yet", |s| s.gpu.name.as_str());
        crash::add(&crashes, &format!("graphics: {card}, {}x{}", setup.size[0], setup.size[1]));
        game.has_window = show.as_ref().is_some_and(|s| s.window.is_some());
        game.is_watched = game.has_window || setup.benchmark.is_some();
        let benchmark=setup.benchmark.map(crate::benchmark::Benchmark::new);
        Ok(Running { setup: setup.clone(), library, benchmark, game, show, lacks, wanted: Instant::now(), server, hands: Hands::default(), fingers: None, folder, ears, began_hidden: setup.hidden, is_full: false, views: Views::default(), ui, impacts, film_queue })
    }

    fn go(mut self) -> Result<()> {
        let result = self.frames();
        self.game.keep_lasting(true);
        self.close_show();
        result
    }

    /// In a hidden game: the graphics card for who wants pictures, and back when nobody does.
    fn look_after_show(&mut self) {
        let wants = !self.game.shots.is_empty() || !self.game.views.is_empty() || self.views.any() || self.game.is_played() || !self.film_queue.borrow().is_empty();
        if wants {
            self.wanted = Instant::now();
        }
        if !self.setup.hidden || self.setup.benchmark.is_some() || self.setup.validate {
            return;
        }
        if wants && self.show.is_none() {
            match Show::open(&self.setup, self.library.clone()) {
                Ok(show) => self.show = Some(show),
                // Everything else still works, so only those who wanted a picture hear of it.
                Err(why) => {
                    for shot in std::mem::take(&mut self.game.shots) {
                        self.answer(shot.reply, Err(format!("no pictures: {why}")));
                    }
                    self.game.views.clear();
                    self.film_queue.borrow_mut().clear();
                }
            }
        } else if !wants && self.wanted.elapsed() > DARK && self.server.is_some() {
            if let Some(show) = self.show.take() {
                show.close();
            }
        }
    }

    /// Opens or closes the window while the game goes on, as somebody asked.
    fn change_window(&mut self) {
        let Some((reply, wants)) = self.game.window_asked.take() else { return };
        let said = self.show_or_hide(wants);
        self.answer(reply, said);
    }

    /// Whoever opens games and goes away leaves nothing behind that runs for ever.
    fn is_forgotten(&self) -> bool {
        let Some(server) = self.server.as_ref().filter(|_| !self.game.has_window && self.began_hidden) else { return false };
        if self.setup.is_copy { server.quiet() > FORGOTTEN } else { server.quiet() > ABANDONED && !server.desk.has_edits() && !self.game.is_shared() }
    }

    /// Adds what an agent presses to what the person does.
    fn lend_fingers(&mut self, seconds: f32, events: &mut Vec<Event>) {
        if let Some((reply, text)) = self.game.input_asked.take() {
            match Fingers::read(reply, &text) {
                Ok(fingers) => (self.fingers, self.game.hurries) = (Some(fingers), true),
                Err(why) => self.answer(reply, Err(why)),
            }
        }
        let Some(fingers) = &mut self.fingers else { return };
        let is_quick = self.game.pace == Pace::Step || !self.game.is_watched;
        if fingers.go_on(if is_quick { 1.0 } else { (seconds * 60.0).min(4.0) }, events) {
            return;
        }
        let reply = fingers.reply;
        (self.fingers, self.game.hurries) = (None, false);
        let text = format!("tick {}", self.game.world.tick);
        self.answer(reply, Ok(text));
    }

    fn show_or_hide(&mut self, wants: bool) -> Result<String> {
        let setup = Setup { hidden: !wants, ..self.setup.clone() };
        // The card's memory for two of them at once isn't there on every computer.
        self.close_show();
        if wants {
            match Show::open(&setup, self.library.clone()) {
                Ok(show) => self.show = Some(show),
                Err(why) => return Err(format!("no window: {why}")),
            }
        }
        self.setup = setup;
        (self.hands, self.is_full) = (Hands::default(), false);
        self.game.person = Default::default();
        (self.game.has_window, self.game.watched, self.wanted) = (wants, None, Instant::now());
        self.game.set_pool(helpers(&self.setup));
        if let Err(why) = self.ears.listen(wants && !self.setup.mute) {
            self.game.log.push(why);
        }
        Ok(if wants { "the window is open. Closing it doesn't end the game" } else { "the window is closed, and the game goes on" }.into())
    }

    fn close_show(&mut self) {
        if let Some(mut show) = self.show.take() {
            let watching = self.views.close(&mut show.gpu);
            self.game.views.extend(watching);
            show.close();
        }
    }

    /// Nobody sees this game or wants anything of it, and nothing goes on that somebody waits for.
    fn dozes(&self) -> bool {
        let is_quiet = self.server.as_ref().is_some_and(|s| s.quiet() > DOZE);
        is_quiet && self.setup.hidden && self.setup.benchmark.is_none() && !self.game.is_busy() && !self.views.any()
    }

    fn frames(&mut self) -> Result<()> {
        let mut events = Vec::new();
        let mut game_events = Vec::new();
        let mut last = Instant::now();
        let mut ticks = Vec::new();
        let mut turns = crate::turns::Turns::new();
        let mut looked = Instant::now();
        while !self.game.quit && !crate::film::owner_gone() {
            // Nobody can reach a hidden game any more whose folder is gone.
            if self.setup.hidden && looked.elapsed().as_secs() >= 5 {
                looked = Instant::now();
                if !std::path::Path::new(&self.folder).exists() {
                    break;
                }
            }
            self.change_window();
            if self.lacks.as_ref().is_some_and(|l| l.is_finished()) {
                if let Some(Ok(answer)) = self.lacks.take().map(|l| l.join()) {
                    answer?;
                }
            }
            if self.is_forgotten() {
                eprintln!("it ended by itself, since nobody had said a word for long");
                break;
            }
            if self.dozes() {
                self.look_after_show();
                if let Some(server) = &mut self.server {
                    server.rest(Duration::from_millis(500));
                    server.work(&mut self.game);
                }
                // Time goes on from where it was, as if that hadn't been.
                last = Instant::now();
            }
            // First, so that what comes after knows the newest of keys and mouse.
            let rested = self.show.as_mut().map_or(0.0, Show::rest);
            let seconds = last.elapsed().as_secs_f32();
            last = Instant::now();
            let (mut is_pressed, mut pscale) = (false, [1.0, 1.0]);
            events.clear();
            if let Some(window) = self.show.as_mut().and_then(|s| s.window.as_mut()) {
                window.poll(&mut events);
                is_pressed = !events.is_empty();
                if window.closed() {
                    if !self.began_hidden {
                        break;
                    }
                    self.show_or_hide(false)?;
                    continue;
                }
                let is_used = |e: &Event| match e {
                    Event::Key { .. } | Event::MouseButton { .. } | Event::PadButton { .. } | Event::Wheel { .. } => true,
                    Event::PadAxis { value, .. } => value.abs() > 0.3,
                    _ => false,
                };
                if events.iter().any(is_used) {
                    self.game.touched = Some(last);
                }
                let (px, pt) = (window.pixels(), window.points());
                pscale = [px[0] as f32 / pt[0].max(1) as f32, px[1] as f32 / pt[1].max(1) as f32];
            }
            self.lend_fingers(seconds, &mut events);
            let has_window = self.show.as_ref().is_some_and(|s| s.window.is_some());
            if has_window || !events.is_empty() {
                if !has_window {
                    interface::lay_out(&self.ui, &self.setup.folder, self.setup.size);
                }
                interface::filter_events(&self.ui, &events, &mut game_events, pscale);
                let free_mouse = interface::wants_free_mouse(&self.ui);
                if free_mouse && self.hands.is_captured {
                    self.hands.is_captured = false;
                    if let Some(window) = self.show.as_mut().and_then(|s| s.window.as_mut()) {
                        window.capture_mouse(false);
                    }
                }
                // An agent's mouse belongs to the game without a click.
                self.hands.is_captured |= self.fingers.is_some() && !has_window && !free_mouse;
                game_events.iter().for_each(|e| self.hands.take(e));
                self.window_keys(&game_events);
                if let Some(show) = &mut self.show {
                    show.resize()?;
                }
            }
            self.hands.learn(&self.game.world);
            // Whoever plays in the editor's window comes first.
            if !self.views.apply_input(&mut self.game) {
                self.hands.controls(&mut self.game.person, seconds);
            }
            if let Some(Show { window: Some(window), scene, .. }) = &mut self.show {
                self.hands.feel(window, &scene.look);
            }
            turns.part("window", rested);
            if let Some(server) = &mut self.server {
                server.work(&mut self.game);
            }
            turns.part("agents", 0.0);
            self.look_after_show();
            let dt = self.game.clock.dt;
            let show = &mut self.show;
            let stepped = self.game.pace == Pace::Step && self.game.is_played();
            if let Some(show) = show.as_mut().filter(|_| stepped && self.game.needs_eyes()) {
                self.game.catch_up();
                show.update(&self.game.world, dt);
                show.paint_ui(&self.ui);
                self.game.seen = show.draw(&self.game.world, 1.0, seconds, true, true)?;
                self.game.pictures = show.costs();
                turns.part("picture", show.waited);
            }
            let part = self.game.frame(seconds, &mut |world| {
                if let Some(show) = show.as_mut() {
                    show.update(world, dt);
                }
                ticks.push(world.tick);
            });
            if let Some(show) = show {
                self.game.shown(|world| show.update(world, dt));
                show.scene.ahead = self.game.ahead;
                show.watched = self.game.watched.as_ref().and_then(|who| self.game.screens.get(who)).cloned();
            }
            turns.part("ticks", 0.0);
            {
                let mut pending = self.impacts.borrow_mut();
                if let Some(show) = show {
                    show.renderer.queue_impact_dust(&pending.dust);
                    let stuff = |word: &str| aero_game::STUFF.iter().position(|s| *s == word).unwrap_or(0) as u8;
                    for h in &pending.hits {
                        show.renderer.hit(h.at, h.normal, h.impulse, stuff(h.of), stuff(h.on));
                    }
                }
                pending.dust.clear();
                pending.hits.clear();
            }
            if let Some(show) = show {
                self.views.show(show, &mut self.game, if stepped { 1.0 } else { part }, seconds)?;
            }
            self.game.is_watched = self.game.has_window || self.views.any() || self.benchmark.is_some();
            for (reply, text) in self.game.take_answers() {
                self.answer(reply, text);
            }
            if !self.game.shots.is_empty() {
                self.game.catch_up();
                self.shots();
            }
            self.films()?;
            turns.part("views and shots", 0.0);
            self.game.refresh();
            if let Some(line) = self.show.as_mut().and_then(Show::refresh) {
                self.views.renew();
                self.game.log.push(line);
            }
            turns.part("files", 0.0);
            // Without a window, or behind others, nobody looks, unless an agent plays.
            let is_seen = self.show.as_ref().and_then(|s| s.window.as_ref()).is_some_and(|w| w.is_seen());
            // Who plays a hidden game sees each tick once, and doesn't keep the card busy with the same one.
            let is_wanted = is_seen || self.benchmark.is_some() || self.game.is_played() && (self.game.has_window || !ticks.is_empty());
            if let Some(show) = self.show.as_mut().filter(|_| !stepped && is_wanted) {
                // People see for themselves.
                show.paint_ui(&self.ui);
                self.game.seen = show.draw(&self.game.world, part, seconds, self.game.is_played(), false)?;
                turns.part("picture", show.waited);
                turns.shown(show.waited + show.rested);
                if is_pressed {
                    turns.answered(last);
                }
                self.game.pictures = show.costs() + &turns.words();
                if let Some(bench) = &mut self.benchmark {
                    let ticks = self.game.take_costs().into_iter().map(|c| (format!("tick:{}", c.0), c.1));
                    let busy: Vec<(String, f32)> = turns.busy().iter().map(|p| (format!("turn:{}", p.0), p.1)).chain(ticks).collect();
                    if bench.frame(show, self.game.world.tick as u64, &self.folder, &busy)? {break;}
                }
            } else if let Some(server) = self.server.as_ref().filter(|_| self.setup.hidden) {
                // A call wakes it at once. Otherwise only files may have changed, or the next tick is due.
                let is_still = self.game.pace == Pace::Step && ticks.is_empty() && !self.game.is_busy() && !self.views.any();
                let is_fast = matches!(self.game.pace, Pace::Flow(speed) if speed > 1.0);
                server.rest(Duration::from_millis(if is_still { 50 } else if is_fast || self.game.is_busy() { 1 } else { 4 }));
            } else {
                std::thread::sleep(Duration::from_millis(if self.game.pace == Pace::Step && ticks.is_empty() { 3 } else { 4 }));
            }
            // Hidden, many ticks may run in one turn, and nobody waits for them.
            turns.end((self.game.is_watched || ticks.len() < 2) && self.show.as_ref().is_some_and(Show::has_begun));
            ticks.clear();
        }
        Ok(())
    }

    fn window_keys(&mut self, events: &[Event]) {
        let free_mouse = interface::wants_free_mouse(&self.ui);
        let Some(window) = self.show.as_mut().and_then(|s| s.window.as_mut()) else { return };
        // From a menu back into the game, without another click.
        let goes_back = std::mem::replace(&mut self.hands.was_free, free_mouse) && !free_mouse;
        if goes_back && !self.hands.is_away && !self.hands.is_captured {
            self.hands.is_captured = true;
            window.capture_mouse(true);
        }
        for event in events {
            let capture = match event {
                Event::MouseButton { down: true, .. } if !free_mouse => true,
                Event::Key { key: Key::Escape, down: true, .. } | Event::Focus(false) => false,
                // The person looks at what the agents see, one after the other.
                Event::Key { key: Key::F8, down: true, repeat: false } if self.server.is_some() && !self.game.screens.is_empty() => {
                    let title = self.game.watch_next().map_or(self.setup.title.clone(), |who| format!("{}: the screen of {who}", self.setup.title));
                    window.set_title(&title);
                    continue;
                }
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

    fn answer(&mut self, reply: u64, text: Result<String>) {
        if let Some(server) = &mut self.server {
            server.desk.answer(reply, text);
        }
    }

    fn shots(&mut self) {
        for shot in std::mem::take(&mut self.game.shots) {
            if let Some(strip) = shot.strip {
                let done = self.strip(&shot, strip);
                self.answer(shot.reply, done);
                continue;
            }
            let Some(show) = &mut self.show else { continue };
            let mut done = show.shoot(&self.game, &shot, &self.folder, &self.ui);
            if shot.in_words {
                let ui_words = interface::pressable_summary(&self.ui);
                if !ui_words.is_empty() {
                    done = done.map(|s| if s.is_empty() { ui_words.clone() } else { format!("{s}\n{ui_words}") });
                }
            }
            self.answer(shot.reply, done);
        }
    }

    /// Lets time go on and takes pictures at equal distances, the last one at the end.
    fn strip(&mut self, shot: &aero_game::Shot, strip: aero_game::Strip) -> Result<String> {
        let Some(show) = &mut self.show else { return Err("no pictures".into()) };
        let mut targets = show.film(shot)?;
        let is_film = strip.is_film;
        let done = self.strip_to(shot, strip, &mut targets);
        if let Some(show) = &mut self.show {
            show.end_film(targets);
        }
        if is_film {
            // It had the sounds for itself.
            self.ears.listen_again(self.game.has_window && !self.setup.mute).unwrap_or_else(|why| self.game.log.push(why));
        }
        done
    }

    fn strip_to(&mut self, shot: &aero_game::Shot, strip: aero_game::Strip, targets: &mut aero_render::Targets) -> Result<String> {
        let dt = self.game.clock.dt;
        let columns = (strip.count as f32).sqrt().ceil() as u32;
        let Some(show) = &mut self.show else { return Err("no pictures".into()) };
        let folder = show.next_path(&self.folder);
        let mut sheet: Vec<u8> = Vec::new();
        let (mut size, mut taken) = ([0, 0], 0);
        let mut take = if strip.is_film {
            let spec = crate::film::Spec {
                size: [shot.width, show.height(shot)], count: strip.count, ticks: strip.ticks,
                first: self.game.world.tick, dt, mp4: strip.mp4, camera: shot.from.clone(),
            };
            let mut take = crate::film::Take::start(&folder, spec)?;
            take.with_sound(|path| self.ears.record(path))?;
            Some(take)
        } else { None };
        for tick in 1..=strip.ticks {
            if let Some(take) = &take { take.check_cancel()?; }
            self.game.tick();
            if let Some(take) = &mut take { take.hear()?; }
            show.update(&self.game.world, dt);
            let is_taken = tick * strip.count / strip.ticks > taken;
            let Some(one) = show.frame(&self.game, shot, targets, is_taken)? else { continue };
            size = [one.width, one.height];
            if let Some(take) = &mut take {
                take.frame(size, &one.pixels, self.game.world.tick)?;
            } else {
                let (wide, row) = ((one.width * columns * 4) as usize, (one.width * 4) as usize);
                sheet.resize(wide * (one.height * strip.count.div_ceil(columns)) as usize, 255);
                let first = (taken / columns * one.height) as usize * wide + (taken % columns) as usize * row;
                for (y, line) in one.pixels.chunks_exact(row).enumerate() {
                    sheet[first + y * wide..][..row].copy_from_slice(line);
                }
            }
            taken += 1;
        }
        let seconds = strip.ticks as f32 * dt;
        if let Some(take) = take {
            return take.finish();
        }
        let (w, h) = (size[0] * columns, size[1] * strip.count.div_ceil(columns));
        let png = aero_codec::encode_png(w, h, aero_codec::PngColor::Rgba, &sheet).map_err(|e| e.to_string())?;
        std::fs::write(&folder, png).map_err(|e| format!("{}: {e}", folder.display()))?;
        Ok(format!("{} {w}x{h}, {taken} pictures {:.2} s apart, row by row", folder.display(), seconds / taken as f32))
    }

    fn films(&mut self) -> Result<()> {
        let jobs: Vec<crate::scenes::FilmJob> = std::mem::take(&mut *self.film_queue.borrow_mut());
        for job in jobs {
            let Some(show) = &mut self.show else { break };
            let before_world = self.game.save();
            let tl_ent = self.game.world.lookup("film_timeline").unwrap_or_else(|| {
                let e = self.game.world.spawn(Some("film_timeline"));
                if let Ok(num) = self.game.world.table_number("timeline") {
                    let _ = self.game.world.add(e, num);
                }
                e
            });
            let tid = self.game.world.texts.put(&job.scene);
            let _ = self.game.world.set(tl_ent, "timeline", "file", &aero_world::Value::Text(tid));
            let _ = self.game.world.set(tl_ent, "timeline", "playing", &aero_world::Value::U32(1));
            let _ = self.game.world.set(tl_ent, "timeline", "time", &aero_world::Value::F32(0.0));
            let _ = self.game.world.set(tl_ent, "timeline", "ended", &aero_world::Value::U32(0));
            let _ = self.game.world.set(tl_ent, "timeline", "skip", &aero_world::Value::U32(0));
            let dt = self.game.clock.dt;
            for frame in 1..=job.frames {
                self.game.tick();
                show.update(&self.game.world, dt);
                let out_path = std::path::Path::new(&job.prefix);
                if let Some(parent) = out_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                let eye = show.scene.eye(None, 1.0);
                let before = show.scene.eye(None, 0.0);
                let pic = aero_render::Picture::named(
                    &mut show.gpu,
                    &mut show.renderer,
                    &show.scene,
                    &eye,
                    &before,
                    [640, 360],
                    None,
                )?;
                let png = aero_codec::encode_png(pic.width, pic.height, aero_codec::PngColor::Rgba, &pic.pixels)
                    .map_err(|e| e.to_string())?;
                let file = format!("{}-{frame:05}.png", job.prefix);
                std::fs::write(&file, png).map_err(|e| format!("{file}: {e}"))?;
            }
            let _ = self.game.load(&before_world);
            self.game.log.push(format!("filmed {} ({} frames) -> {}-00001.png ..", job.scene, job.frames, job.prefix));
        }
        Ok(())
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
