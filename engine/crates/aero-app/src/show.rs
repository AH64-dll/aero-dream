use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use crate::flow::Flow;
use crate::pixels::Pixels;
use crate::{Result, Setup};
use aero_codec::{encode_png, PngColor};
use aero_game::{Game, Screen, Shot, Stand};
use aero_gpu::{Gpu, Options, Prefer, Swapchain};
use aero_live::Seen;
use aero_math::{Affine, Vec3};
use aero_render::{Eye, Picture, Renderer, Scene, Sight, Sights, Targets};
use aero_script::{Camera, Component, Graphics};
use aero_window::Window;
use aero_world::{Entity, World};

/// Everything that makes pictures.
pub struct Show {
    // Dropped in this order: the window goes last.
    pub(crate) renderer: Renderer,
    pub scene: Scene,
    targets: Targets,
    sights: Sights,
    screen: Option<Swapchain>,
    pub gpu: Gpu,
    pub window: Option<Window>,
    pub(crate) pixels: Pixels,
    last_settings: Option<(u32, u32, u32)>,
    last_tick: u64,
    /// For the log: that it went down a step, or keeps the pace in another way.
    pub(crate) said: Option<String>,
    /// What the command line allows of the picture's width and height.
    most: f32,
    /// This one, whatever the game says.
    level: Option<u32>,
    pub(crate) size: [u32; 2],
    review_base: Option<std::path::PathBuf>,
    pub(crate) shader_hash: String,
    /// Troubles that the log has.
    reported: Vec<String>,
    /// The state of the world that `scene` has.
    pub(crate) known: u64,
    /// Microseconds of the processor for one picture: taking it from the world, and telling the GPU.
    scene_cost: f32,
    draw_cost: f32,
    /// Milliseconds that the last picture slept until the GPU or the screen was ready.
    pub waited: f32,
    flow: Flow,
    /// An agent's screen that the window shows instead of the game.
    pub(crate) watched: Option<Screen>,
    /// When the last picture was handed over.
    shown: Option<Instant>,
    /// When the last picture began.
    started: Instant,
    /// Milliseconds that `rest` took before the last picture.
    pub(crate) rested: f32,
}

/// Agents rarely need more to know what is where, and it is drawn in a millisecond.
const HIDDEN_WIDTH: u32 = 640;
/// Pictures per second to aim for where the processor paints them, unless a game asks for another number.
const PAINTED_RATE: f32 = 30.0;

impl Show {
    pub fn close(mut self) {
        if let Some(screen) = self.screen {
            screen.destroy(&self.gpu);
        }
        self.sights.destroy(&mut self.gpu);
        self.targets.destroy(&mut self.gpu);
        self.renderer.destroy(&mut self.gpu);
    }

    /// The integrated GPU takes over if the fast one can't, for example because another program has all its memory.
    pub fn open(setup: &Setup, library: aero_render::Library) -> Result<Show> {
        let mut first = Show::open_on(setup, setup.prefer, library.clone());
        // Drivers fail at this now and then when the same program has just given the card back.
        if first.as_ref().is_err_and(|why| why.contains(aero_gpu::LOST)) {
            std::thread::sleep(Duration::from_millis(100));
            first = Show::open_on(setup, setup.prefer, library.clone());
        }
        match first {
            Err(why) if why.starts_with(aero_gpu::NEEDS) => Err(why),
            Err(why) => {
                // Opening a window fails too where the driver isn't there, with words that help nobody.
                if let Some(lack) = aero_gpu::is_there().err().filter(|e| e.starts_with(aero_gpu::NEEDS)) {
                    return Err(lack);
                }
                if setup.prefer != Prefer::Fast {
                    return Err(why);
                }
                eprintln!("the fast GPU can't: {why}");
                Show::open_on(setup, Prefer::Integrated, library).map_err(|_| why)
            }
            other => other,
        }
    }

    fn open_on(setup: &Setup, prefer: Prefer, library: aero_render::Library) -> Result<Show> {
        let [w, h] = setup.size;
        let window = if setup.hidden { None } else { Some(Window::open(&setup.title, w, h)?) };
        let extensions = window.as_ref().map_or(Ok(Vec::new()), |w| w.extensions())?;
        let mut gpu = Gpu::new(&Options { prefer, validate: setup.validate, no_rays: setup.no_rays, no_mesh: setup.no_mesh, extensions })?;
        let screen = match &window {
            Some(window) => {
                let surface = window.surface(gpu.instance())?;
                Some(gpu.swapchain(surface, window.pixels(), setup.vsync)?)
            }
            None => None,
        };
        let (renderer, targets, size) = match Show::prepare(setup, &mut gpu, window.as_ref(), library) {
            Ok(all) => all,
            Err(why) => {
                if let Some(screen) = screen {
                    screen.destroy(&gpu);
                }
                return Err(why);
            }
        };
        Ok(Show {
            renderer,
            scene: Scene::new(),
            targets,
            sights: Sights::new(),
            screen,
            gpu,
            window,
            pixels: Pixels::new(setup.scale, setup.spare),
            most: setup.scale,
            level: setup.level,
            last_settings: None,
            last_tick: 0,
            said: None,
            size,
            review_base: std::env::var_os("AERO_REVIEW_BASE").map(Into::into),
            shader_hash: if setup.benchmark.is_some() || std::env::var_os("AERO_REVIEW_BASE").is_some() {
                aero_assets::shader_tree::hash(&setup.shaders)?
            } else { String::new() },
            reported: Vec::new(),
            known: 0,
            scene_cost: 0.0,
            draw_cost: 0.0,
            waited: 0.0,
            flow: Flow::default(),
            watched: None,
            shown: None,
            started: Instant::now(),
            rested: 0.0,
        })
    }

    fn prepare(
        setup: &Setup,
        gpu: &mut Gpu,
        window: Option<&Window>,
        library: aero_render::Library,
    ) -> Result<(Renderer, Targets, [u32; 2])> {
        let [w, h] = setup.size;
        // What the driver compiled in earlier runs, for all games on this machine.
        let cache = cache_file(&gpu.name);
        // Drivers never forget what no shader uses any more, and reading all that takes longer than compiling.
        const MOST: usize = 24 << 20;
        let old = cache.as_ref().and_then(|path| std::fs::read(path).ok()).filter(|old| old.len() < MOST).unwrap_or_default();
        if !old.is_empty() {
            gpu.load_cache(&old)?;
        }
        let mut renderer = Renderer::new(gpu, &setup.shaders)?;
        renderer.overlay = Some(aero_render::UiOverlay::new(gpu, Some(&setup.folder))?);
        let new = gpu.save_cache();
        if let Some(path) = cache.filter(|_| new.len() != old.len()) {
            // Only speed is lost if this can't be written.
            let part = path.with_extension(format!("part{}", std::process::id()));
            let _ = path.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&part, &new).and_then(|_| std::fs::rename(&part, &path));
        }
        // The first explosion may come before the first picture.
        library.air(|air| air.power = if gpu.is_fast && !setup.spare { 1.0 } else { 0.0 });
        renderer.library = library;
        let size = match window {
            Some(window) => window.pixels(),
            None if setup.is_sized => setup.size,
            None => [HIDDEN_WIDTH, (HIDDEN_WIDTH * h / w).max(64)],
        };
        let targets = Targets::new(gpu, size, 1.0)?;
        Ok((renderer, targets, size))
    }

    /// After a tick, or after an edit while time stands still.
    pub fn update(&mut self, world: &World, dt: f32) {
        let now = world.tables().iter().fold(world.tick, |sum, t| sum.wrapping_mul(31).wrapping_add(t.version));
        if now != self.known {
            self.known = now;
            let start = Instant::now();
            self.scene.update(world, dt);
            if let Some(level) = self.level {
                self.scene.graphics.get_or_insert_with(Graphics::start).level = level;
            }
            let library = &self.renderer.library;
            self.scene.neck = self.scene.own.and_then(|own| Some((library.neck(own)?, library.moved_bone(own, aero_anim::H_NECK)?)));
            self.scene.head = self.scene.own.and_then(|own| {
                let sits = aero_script::row_of::<aero_script::Sits>(world, own.index)?;
                let part = (sits.time / sits.long.max(0.01)).clamp(0.0, 1.0);
                let much = [0.0, part, 1.0, 1.0 - part][sits.state.min(3) as usize];
                let through_eyes = aero_script::row_of::<aero_script::Mover>(world, own.index).is_none_or(|m| m.view == 0);
                Some((self.renderer.library.moved_bone(own, aero_anim::H_HEAD)?, much)).filter(|_| through_eyes)
            });
            follow(&mut self.scene_cost, start);
        }
    }

    /// Until the screen is ready for another picture, if the driver doesn't wait for it. Gives the milliseconds that it took.
    pub(crate) fn rest(&mut self) -> f32 {
        let began = Instant::now();
        self.rested = 0.0;
        if let Some(window) = self.window.as_mut().filter(|w| self.flow.is_own && w.is_seen()) {
            window.rest(self.started + Duration::from_secs_f32(1.0 / window.refresh().max(30.0)));
            self.rested = began.elapsed().as_secs_f32() * 1e3;
        }
        self.started = Instant::now();
        self.rested
    }

    /// After a picture: whether the driver holds them back for no reason.
    fn follow_pace(&mut self) {
        let gap = self.shown.replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f32() * 1e3);
        let (Some(window), Some(screen)) = (&mut self.window, &mut self.screen) else { return };
        let work = (gap - self.waited).max(self.gpu.timings().total);
        // Only where the desktop tells when it is ready. Elsewhere pictures would come without end.
        if screen.vsync && self.flow.next(gap, work, window.refresh()) && window.ask_beat() {
            screen.set_vsync(false);
            self.said = Some(self.flow.words(window.refresh()));
        }
    }

    pub fn resize(&mut self) -> Result<()> {
        let Some(window) = &self.window else { return Ok(()) };
        let size = window.pixels();
        if size == self.size || size.contains(&0) {
            return Ok(());
        }
        self.size = size;
        if let Some(screen) = &mut self.screen {
            screen.resize(size);
        }
        let new = Targets::new(&mut self.gpu, size, 1.0)?;
        std::mem::replace(&mut self.targets, new).destroy(&mut self.gpu);
        Ok(())
    }

    /// One picture on the screen. If somebody `asks`, it gives what earlier ones showed, or this one with `sync`.
    pub fn draw(&mut self, world: &World, part: f32, seconds: f32, asks: bool, sync: bool) -> Result<Vec<Seen>> {
        // An agent that plays goes by what the player sees.
        let watched = self.watched.as_ref().filter(|_| !asks).and_then(|screen| self.eye_on(world, screen, part).ok());
        let eye = watched.unwrap_or_else(|| self.scene.eye(None, part));
        if self.window.is_some() {
            let own = self.scene.graphics;
            // A processor that paints does everything else as well, so that all of its time counts, and nobody expects
            // as many pictures from it as from a graphics card.
            let (cost, rate) = if self.renderer.paints() {
                ((seconds * 1e3 - self.waited).max(0.1), self.scene.look.rate.min(PAINTED_RATE))
            } else {
                (self.gpu.timings().total, self.scene.look.rate)
            };
            self.pixels.most = own.map_or(self.most, |g| self.most.min(g.scale));
            let rate = own.map(|g| g.rate).filter(|r| *r > 0.0).unwrap_or(rate);
            self.pixels.next(cost, rate);
        } else {
            self.pixels.scale = self.scene.graphics.map_or(self.most, |g| self.most.min(g.scale));
        }
        // Another stage or other settings may be quicker.
        let settings = (self.scene.graphics.map(|g| (g.level, g.scale.to_bits(), g.rate.to_bits())), world.tick < self.last_tick);
        // Who chose a level keeps it.
        let is_free = self.scene.graphics.is_some_and(|g| g.level == 0);
        if settings.1 || settings.0 != self.last_settings || !is_free {
            self.pixels.forget();
        }
        (self.last_settings, self.last_tick) = (settings.0, world.tick);
        if self.pixels.less > self.renderer.less {
            self.said = Some(format!("graphics: too slow with the fewest pixels, so it goes down a step ({} of 2). A chosen graphics.level stays as it is", self.pixels.less));
        }
        if self.pixels.less < self.renderer.less && is_free {
            self.said = Some("graphics: there is time to spare, so it goes up a step again".into());
        }
        self.renderer.less = self.pixels.less;
        self.targets.set_scale(self.pixels.scale);
        self.renderer.spares = self.pixels.spares;
        let asleep = Instant::now();
        let mut c = self.gpu.begin()?;
        let start = Instant::now();
        self.waited = (start - asleep).as_secs_f32() * 1e3;
        let sights = if sync || !asks { Vec::new() } else { self.sights.hear(&self.scene) };
        // The first picture is complete, and later ones don't wait for anything new while time goes on.
        self.renderer.waits = sync || self.targets.frames == 0;
        self.renderer.tells_owners = asks;
        self.renderer.draw(&mut c, &mut self.targets, &self.scene, &eye, part, seconds)?;
        self.renderer.tells_owners = false;
        if asks {
            self.sights.ask(&mut c, &self.renderer, &self.targets, &eye)?;
        } else {
            self.sights.forget();
        }
        follow(&mut self.draw_cost, start);
        let asleep = Instant::now();
        match &mut self.screen {
            // A desktop may let a picture wait until somebody can see the window again.
            Some(screen) if self.window.as_ref().is_none_or(|w| w.is_seen()) => {
                if let Some(window) = self.window.as_mut().filter(|_| self.flow.is_own) {
                    window.ask_beat();
                }
                c.present(&self.targets.output, screen)?
            }
            _ => c.submit()?,
        }
        self.waited += asleep.elapsed().as_secs_f32() * 1e3;
        self.follow_pace();
        let sights = if sync { self.sights.latest(&self.gpu, &self.scene)? } else { sights };
        let own = self.player_in_view(world, &eye);
        Ok(sights.iter().filter_map(|s| seen(world, s, own)).collect())
    }

    /// For flat views: where the player's own figure is, right of and above the middle.
    fn player_in_view(&self, world: &World, eye: &aero_render::Eye) -> Option<[f32; 2]> {
        if eye.camera.flat <= 0.0 {
            return None;
        }
        let player = aero_script::figure_of(world, world.me)?;
        let place = self.scene.place(player, 1.0)?;
        let local = eye.place.rotation.conjugate() * (place.position - eye.place.position);
        Some([local.x, local.y])
    }

    pub(crate) fn paint_ui(&mut self, ui: &crate::interface::SharedUi) {
        if let Some(overlay) = self.renderer.overlay.as_mut().filter(|_| self.watched.is_some()) {
            // What a player reads belongs to the player's screen. Another size than before paints all of it again later.
            overlay.list.clear();
            overlay.last_viewport = [0; 2];
            return;
        }
        if let Some(overlay) = &mut self.renderer.overlay {
            let sz = self.targets.output_size;
            let eye = self.scene.eye(None, 1.0);
            let vp = eye.matrix(aero_math::Vec2::new(sz[0].max(1) as f32, sz[1].max(1) as f32), aero_math::Vec2::ZERO);
            crate::interface::paint_overlay(ui, overlay, sz, Some(&vp));
            let imgs = ui.borrow().actions.images.clone();
            if !imgs.is_empty() {
                overlay.sync_images(&mut self.gpu, &self.renderer.library, &imgs);
            }
            crate::interface::paint_panels(ui, overlay, &mut self.gpu, &self.renderer.library);
        }
    }

    /// Where a screen of an agent looks from.
    pub(crate) fn eye_on(&self, world: &World, screen: &Screen, part: f32) -> Result<Eye> {
        if let Stand::Eye(name) = &screen.stand {
            return Ok(self.scene.eye(Some(world.find(name)?), part));
        }
        let places = |e: Entity| {
            let seen = self.scene.place(e, part).map(|a| (a.position, a.rotation));
            seen.or_else(|| aero_script::placed(world, e.index).map(|p| (p.position, p.rotation)))
        };
        let v = screen.view(world, &places)?;
        let place = Affine { position: v.position, rotation: v.rotation, scale: Vec3::ONE };
        Ok(Eye { place, camera: Camera { angle: v.angle, flat: v.flat, ..Camera::default() } })
    }

    /// Where a picture is seen from, now and a tick before. And whether that isn't what the player sees.
    fn eyes_for(&self, world: &World, shot: &Shot) -> Result<(Eye, Eye, bool)> {
        if let Some(screen) = &shot.screen {
            return Ok((self.eye_on(world, screen, 1.0)?, self.eye_on(world, screen, 0.0)?, true));
        }
        let from = if shot.from.is_empty() { None } else { Some(world.find(&shot.from)?) };
        Ok((self.scene.eye(from, 1.0), self.scene.eye(from, 0.0), from.is_some()))
    }

    pub(crate) fn height(&self, shot: &Shot) -> u32 {
        shot.height.unwrap_or_else(|| (shot.width * self.size[1] / self.size[0]).clamp(64, 4096))
    }

    /// Where a film is drawn to.
    pub fn film(&mut self, shot: &Shot) -> Result<Targets> {
        let size = [shot.width, self.height(shot)];
        Ok(Targets::new(&mut self.gpu, size, 1.0)?)
    }

    pub fn end_film(&mut self, targets: Targets) {
        targets.destroy(&mut self.gpu);
    }

    /// Draws one tick of a strip or a film, and gives the picture if it `is_taken`.
    pub fn frame(&mut self, game: &Game, shot: &Shot, targets: &mut Targets, is_taken: bool) -> Result<Option<Picture>> {
        let (eye, before, _) = self.eyes_for(&game.world, shot)?;
        self.renderer.waits = true;
        self.renderer.spares = self.pixels.always_spares;
        self.renderer.part = shot.part;
        let drawn = Picture::next(&mut self.gpu, &mut self.renderer, &self.scene, targets, &eye, &before);
        self.renderer.part = 0;
        drawn?;
        if is_taken { Picture::copy(&mut self.gpu, targets).map(Some) } else { Ok(None) }
    }

    /// The path for the next picture. Old ones are written over, so that a long session doesn't fill the disk.
    pub fn next_path(&mut self, folder: &std::path::Path) -> std::path::PathBuf {
        // It goes on counting when the graphics card was given back meanwhile.
        static SHOTS: AtomicU32 = AtomicU32::new(0);
        folder.join(format!("shot-{}.png", SHOTS.fetch_add(1, Ordering::Relaxed) % 64 + 1))
    }

    /// Writes a picture to a file and says where it is.
    pub fn shoot(&mut self, game: &Game, shot: &Shot, folder: &std::path::Path, ui: &crate::interface::SharedUi) -> Result<String> {
        if let Some(base) = &self.review_base {
            let set = aero_assets::shader_tree::resolve(game.start.parent().ok_or("missing project folder")?,base)?;
            if set.digest != self.shader_hash || !self.renderer.book.trouble.is_empty() {
                self.renderer.book.select(&mut self.gpu, &set.root)?;
                self.shader_hash = set.digest;
            }
        }
        let height = self.height(shot);
        let (eye, before, is_other) = self.eyes_for(&game.world, shot)?;
        if let Some(overlay) = &mut self.renderer.overlay {
            let vp = eye.matrix(aero_math::Vec2::new(shot.width.max(1) as f32, height.max(1) as f32), aero_math::Vec2::ZERO);
            crate::interface::paint_overlay(ui, overlay, [shot.width, height], Some(&vp));
            let imgs = ui.borrow().actions.images.clone();
            if !imgs.is_empty() {
                overlay.sync_images(&mut self.gpu, &self.renderer.library, &imgs);
            }
            crate::interface::paint_panels(ui, overlay, &mut self.gpu, &self.renderer.library);
        }
        let name = |s: &Sight| seen(&game.world, s, None).map(|s| s.name);
        let name: Option<&dyn Fn(&Sight) -> Option<String>> = if shot.names { Some(&name) } else { None };
        self.renderer.waits = true;
        self.renderer.spares = self.pixels.always_spares;
        if shot.in_words {
            let own = self.player_in_view(&game.world, &eye).filter(|_| !is_other);
            let all = std::cell::RefCell::new(Vec::new());
            let note = |s: &Sight| {
                all.borrow_mut().extend(seen(&game.world, s, own));
                None
            };
            Picture::named(&mut self.gpu, &mut self.renderer, &self.scene, &eye, &before, [shot.width, height], Some(&note))?;
            return Ok(aero_game::sight(&all.borrow()));
        }
        // Whoever read a place off a picture has pixels, and those are more than 1.
        let about = shot.about.map(|[x, y]| if x > 1.0 || y > 1.0 { [(x + 0.5) / shot.width as f32, (y + 0.5) / height as f32] } else { [x, y] });
        if about.is_some_and(|[x, y]| x > 1.0 || y > 1.0) {
            return Err(format!("that place is outside of the picture, which has {}x{height} pixels", shot.width));
        }
        let asked = about.map(|[x, y]| [((x * shot.width as f32) as u32).min(shot.width - 1), ((y * height as f32) as u32).min(height - 1)]);
        let size = [shot.width, height];
        let (picture, told) = Picture::explained(&mut self.gpu, &mut self.renderer, &self.scene, [&eye, &before], size, name, shot.part, asked)?;
        if let Some((told, at)) = told.zip(about) {
            return Ok(aero_codec::write_json(&crate::explain::explain(&told, &game.world, at), false));
        }
        let png = encode_png(picture.width, picture.height, PngColor::Rgba, &picture.pixels).map_err(|e| e.to_string())?;
        let path = self.next_path(folder);
        std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
        // Whoever looks at the picture should know what is missing in it.
        // With slashes on every system, so that agents and shells take it as it is.
        let path = path.display().to_string();
        let path = if cfg!(windows) { path.replace('\\', "/") } else { path };
        if shot.json {
            use aero_codec::JsonValue as Json;
            let warnings = self.renderer.troubles.iter().map(|v| Json::String(v.to_string())).collect();
            return Ok(aero_codec::write_json(&Json::Object(vec![
                ("path".into(), Json::String(path)),
                ("tick".into(), Json::Number(game.world.tick as f64)),
                ("camera".into(), Json::String(shot.from.clone())),
                ("width".into(), Json::Number(picture.width as f64)),
                ("height".into(), Json::Number(picture.height as f64)),
                ("part".into(), aero_game::PARTS.get((shot.part as usize).wrapping_sub(1)).map_or(Json::Null, |p| Json::String(p.0.into()))),
                ("light".into(), crate::explain::light_of(&picture)),
                ("gpu".into(), Json::String(self.gpu.name.to_string())),
                ("shader_sha256".into(), if self.shader_hash.is_empty() {Json::Null} else {Json::String(self.shader_hash.clone())}),
                ("warnings".into(), Json::Array(warnings)),
            ]), false));
        }
        let mut said = format!("{path} {}x{height}", shot.width);
        for trouble in self.renderer.troubles.iter().take(4) {
            said += &format!("\nnot shown as asked: {trouble}");
        }
        Ok(said)
    }

    /// A line for the log if shaders have changed.
    pub fn refresh(&mut self) -> Option<String> {
        if let Some(said) = self.said.take() {
            return Some(said);
        }
        // Each trouble once, and again if it comes back later.
        self.reported.retain(|r| self.renderer.troubles.contains(r));
        if let Some(new) = self.renderer.troubles.iter().find(|t| !self.reported.contains(t)) {
            self.reported.push(new.clone());
            // Nothing is broken by what is only simpler than asked for.
            return Some(if new.starts_with("NOTE ") { new.clone() } else { format!("ERROR loading asset: {new}") });
        }
        // Isolated sessions reload synchronously at the next shot.
        if self.review_base.is_some() { return None; }
        self.renderer.book.refresh(&mut self.gpu)
    }

    /// The first pictures take long, but nobody plays yet.
    pub fn has_begun(&self) -> bool {
        self.targets.frames > 5
    }

    /// Microseconds for one picture: taking it from the world, and telling the GPU.
    pub(crate) fn cpu_costs(&self) -> [f32; 2] {
        [self.scene_cost, self.draw_cost]
    }

    pub fn costs(&self) -> String {
        let t = self.gpu.timings();
        let zones: Vec<String> = t.zones.iter().chain(self.renderer.plain_times()).filter(|z| z.1 >= 0.05).map(|z| format!("{} {:.2}", z.0, z.1)).collect();
        let [w, h] = self.targets.size;
        let things = self.scene.count();
        let cpu = format!("picture {:.0} us: from the world {:.0}, for the gpu {:.0}", self.scene_cost + self.draw_cost, self.scene_cost, self.draw_cost);
        let spares = if self.pixels.spares { " with half of the rays" } else { "" };
        let less = if self.renderer.less > 0 { format!(", {} of 2 steps down", self.renderer.less) } else { String::new() };
        format!("{cpu}\ngpu {:.2} ms at {w}x{h}{spares}{less}, {things} things, {} clusters: {}", t.total, self.renderer.clusters, zones.join(", "))
    }
}

/// Microseconds since `start`, as a mean that follows slowly.
fn follow(mean: &mut f32, start: Instant) {
    let now = start.elapsed().as_secs_f32() * 1e6;
    *mean = if *mean == 0.0 { now } else { *mean * 0.9 + now * 0.1 };
}

fn cache_file(gpu: &str) -> Option<std::path::PathBuf> {
    let own = if cfg!(windows) {
        std::env::var("LOCALAPPDATA").ok()?
    } else {
        std::env::var("XDG_CACHE_HOME").or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.cache"))).ok()?
    };
    let name: String = gpu.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(std::path::Path::new(&own).join("aero").join(format!("{name}.pipelines")))
}

/// Only what has a name, and not the ground, which is always there.
fn seen(world: &World, s: &Sight, own: Option<[f32; 2]>) -> Option<Seen> {
    if !world.is_alive(s.entity) || world.get(s.entity, "controls", "held").is_ok() {
        return None;
    }
    let name = world.name(s.entity);
    let shape = aero_script::row_of::<aero_script::Model>(world, s.entity.index).map(|m| world.texts.get(m.shape));
    if name.starts_with('#') || shape == Some("plane") {
        return None;
    }
    let mut name = name;
    // Words are there to be read.
    if let Some(label) = aero_script::row_of::<aero_script::Label>(world, s.entity.index) {
        name = format!("{name} \"{}\"", world.texts.get(label.text));
    }
    let mut out = Seen { name, is_flat: false, right: s.right, up: s.up, metres: s.metres, part: s.part };
    if let Some([x, y]) = own {
        (out.is_flat, out.right, out.up) = (true, s.right - x, s.up - y);
        out.metres = out.right.hypot(out.up);
    }
    Some(out)
}
