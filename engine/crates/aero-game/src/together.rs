//! Several people in one game, each at their own computer. Everybody plays the same ticks from everybody's buttons, so
//! nothing in here may change the world by anything that only one computer knows. See `aero_net`.
use crate::game::System;
use crate::{Game, Result};
use aero_codec::hash64;
use aero_net::{Frame, Guest, Host, Input, Udp, CHECKS, MOST_ACTS, PORT};
use aero_script::abi::RayAsk;
use aero_script::{figure_of, row_of, rows, Camera, Component, Controls, Guests, Place};
use aero_world::bytes::{put, put_text, Reader};
use aero_world::{Entity, Event, Value, World};
use aero_math::{Vec2, Vec3};
use std::collections::{BTreeSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Instant;

enum Side {
    Host(Host<Udp>, u16),
    Guest(Guest<Udp>),
}

/// How the figure of the person at this computer is shown before the host's frames have come.
#[derive(Clone, Copy, Default)]
pub(crate) struct StepsAhead {
    figure: Entity,
    at: Vec3,
    shift: Vec3,
}

pub(crate) struct Together {
    side: Side,
    began: Instant,
    /// A frame was due and wasn't there. The next one is played as soon as it comes.
    is_starved: bool,
    /// Has had the host's game once.
    was_in: bool,
    /// The settings of the person here, still to be told to the host. See `own_values`.
    tells: VecDeque<Vec<u8>>,
}

impl Together {
    fn new(side: Side) -> Together {
        Together { side, began: Instant::now(), is_starved: false, was_in: false, tells: VecDeque::new() }
    }
}

/// More frames than this are played as fast as they can be, since nobody wants to live in the past.
const FAR: usize = 12;

fn players(bits: u32) -> impl Iterator<Item = u32> {
    (0..32).filter(move |p| bits >> p & 1 == 1)
}

/// A number that nobody can guess, or at least not easily.
#[cfg(windows)]
fn dice() -> u64 {
    // Each has a key of its own, which begins with random numbers of the system.
    std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), std::process::id())
}

/// A number that nobody can guess, or at least not easily.
#[cfg(unix)]
fn dice() -> u64 {
    let mut bytes = [0u8; 8];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes));
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    if read.is_ok() { u64::from_le_bytes(bytes) } else { time }
}

/// Where others in the same network find this computer. No packet is sent for it.
fn own_address() -> Option<std::net::IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

/// It, all that hangs on it, and the cameras of `player` that have to do with any of those.
fn group(world: &World, root: Entity, player: u32) -> Vec<Entity> {
    let mut all = BTreeSet::from([root.index]);
    let (ids, places) = rows::<Place>(world);
    let mut grows = true;
    while grows {
        grows = false;
        for (id, place) in ids.iter().zip(places) {
            grows |= world.is_alive(place.parent) && all.contains(&place.parent.index) && all.insert(*id);
        }
    }
    let points = |id: u32| world.tables().iter().any(|t| {
        t.row_of(id).is_some() && t.schema().fields.iter().filter(|f| f.kind == aero_world::Kind::Entity).any(|f| {
            let to = world.entity(id).and_then(|e| world.get(e, &t.schema().name, &f.name).ok());
            matches!(to, Some(Value::Entity(to)) if world.is_alive(to) && all.contains(&to.index))
        })
    });
    let (ids, cameras) = rows::<Camera>(world);
    let own: Vec<u32> = ids.iter().zip(cameras).filter(|(id, c)| c.player == player && points(**id)).map(|c| *c.0).collect();
    all.extend(own);
    all.into_iter().filter_map(|i| world.entity(i)).collect()
}

/// What everybody's systems have to do with what the player did in menus.
fn share(systems: &mut [Box<dyn System>], world: &World) -> Vec<u8> {
    let mut out = Vec::new();
    for system in systems {
        let acts = system.share(world);
        if !acts.is_empty() {
            put_text(&mut out, system.name());
            put(&mut out, acts.len() as u32);
            out.extend_from_slice(&acts);
        }
    }
    out
}

fn redo(systems: &mut [Box<dyn System>], acts: &[u8]) {
    let mut r = Reader::new(acts);
    let mut one = || {
        let (name, length) = (r.text().ok()?, r.u32().ok()? as usize);
        Some((name, r.take(length).ok()?))
    };
    while let Some((name, acts)) = one() {
        systems.iter_mut().filter(|s| s.name() == name).for_each(|s| s.redo(acts));
    }
}

/// In place of a system's name.
const VALUES: &str = "own values";

/// What the person here has chosen: everything that isn't as usual in entities with `guests` that nobody controls, such
/// as keys and loudness. In pieces that fit into one tick's input.
fn own_values(world: &World) -> VecDeque<Vec<u8>> {
    let (ids, all) = rows::<Guests>(world);
    let settings = ids.iter().zip(all).filter(|(id, g)| g.copy_of == Entity::NONE && row_of::<Controls>(world, **id).is_none());
    let mut pieces: Vec<Vec<u8>> = vec![Vec::new()];
    for e in settings.filter_map(|(id, _)| world.entity(*id)) {
        for table in world.tables().iter().filter(|t| t.row_of(e.index).is_some()) {
            let kind = &table.schema().name;
            if matches!(kind.as_str(), "guests" | "place" | "save" | "lasting") {
                continue;
            }
            for field in &table.schema().fields {
                let Ok(value) = world.get(e, kind, &field.name) else { continue };
                if value == field.default || matches!(value, Value::Entity(_)) {
                    continue;
                }
                let mut one = Vec::new();
                for words in [&world.name(e), kind, &field.name] {
                    put_text(&mut one, words);
                }
                put_text(&mut one, if let Value::Text(t) = value { world.texts.get(t) } else { "" });
                one.extend_from_slice(&value.to_bytes());
                if pieces.last().is_some_and(|p| p.len() + one.len() > MOST_ACTS - 40) {
                    pieces.push(Vec::new());
                }
                pieces.last_mut().filter(|_| one.len() < MOST_ACTS - 40).map(|p| p.extend_from_slice(&one));
            }
        }
    }
    pieces.into_iter().filter(|p| !p.is_empty()).map(|p| {
        let mut out = Vec::new();
        put_text(&mut out, VALUES);
        put(&mut out, p.len() as u32);
        out.extend_from_slice(&p);
        out
    }).collect()
}

/// Puts them into this player's own copies, on every computer.
fn take_values(world: &mut World, player: u32, acts: &[u8]) {
    let mut r = Reader::new(acts);
    if !r.text().is_ok_and(|t| t == VALUES) || r.u32().is_err() {
        return;
    }
    let mut one = |world: &mut World| -> Result<()> {
        let (name, kind, field, text) = (r.text()?, r.text()?, r.text()?, r.text()?);
        let bytes = r.take(16)?;
        let Some(e) = world.lookup(&format!("{name}-p{player}")) else { return Ok(()) };
        if row_of::<Guests>(world, e.index).is_none_or(|g| g.player != player || g.copy_of == Entity::NONE) {
            return Ok(());
        }
        let Ok(old) = world.get(e, &kind, &field) else { return Ok(()) };
        let value = if let Value::Text(_) = old { Value::Text(world.texts.put(&text)) } else { Value::from_bytes(old.kind(), bytes) };
        // What isn't allowed changes nothing.
        let _ = world.set(e, &kind, &field, &value);
        Ok(())
    };
    while one(world).is_ok() {}
}

impl Game {
    /// The same number if both have the same components, so that they can read each other's games.
    fn kind_of_game(&self) -> u64 {
        let all: Vec<_> = self.world.tables().iter().map(|t| t.schema().clone()).collect();
        hash64(&World::save_schemas(&all))
    }

    pub fn host(&mut self, port: u16) -> Result<String> {
        if self.together.is_some() {
            return Err("already playing together. First: leave".into());
        }
        let wire = Udp::open(port)?.late(self.lag);
        let port = wire.port();
        self.stop_recording("others may join");
        self.together = Some(Together::new(Side::Host(Host::new(wire, self.kind_of_game(), dice()), port)));
        self.world.me = 0;
        let own = own_address().map_or("ADDRESS".into(), |a| a.to_string());
        let at = if port == PORT { own } else { format!("{own}:{port}") };
        let copies = if rows::<Guests>(&self.world).1.is_empty() { ". Nobody gets a figure: give the player's entity 'guests'" } else { "" };
        Ok(format!("others can: join {at}{copies}"))
    }

    /// Without an address it looks for a host in the same network.
    pub fn join(&mut self, words: Option<&str>) -> Result<String> {
        if self.together.is_some() {
            return Err("already playing together. First: leave".into());
        }
        let (wire, game) = (Udp::open(0)?.late(self.lag), self.kind_of_game());
        let guest = match words {
            Some(words) => Guest::to(wire, words, game),
            None => Guest::new(wire, SocketAddr::from((Ipv4Addr::BROADCAST, PORT)), game),
        };
        self.stop_recording("the game of somebody else is joined");
        // These run in the host's time from now on.
        self.steps = None;
        self.together = Some(Together { tells: own_values(&self.world), ..Together::new(Side::Guest(guest)) });
        Ok("joining. See: players".into())
    }

    pub fn leave(&mut self) -> Result<String> {
        let Some(mut together) = self.together.take() else { return Err("nobody else plays here".into()) };
        match &mut together.side {
            Side::Host(host, _) => {
                host.close();
                (1..32).for_each(|p| self.goes(p));
            }
            Side::Guest(guest) => guest.close(),
        }
        self.world.me = 0;
        (self.ahead, self.steps_ahead) = ([Vec2::ZERO; 2], StepsAhead::default());
        Ok("alone again".into())
    }

    pub(crate) fn who_plays(&self) -> Result<String> {
        let together = self.together.as_ref().ok_or("nobody else plays here. Others can come after: host")?;
        Ok(match &together.side {
            Side::Host(host, port) => {
                let mut out = vec![format!("you are player 0 and the host, at port {port}")];
                out.extend(host.report());
                out.join("\n")
            }
            Side::Guest(guest) if guest.is_playing() => {
                format!("you are player {} at {}, {} ticks wait", guest.player(), guest.host(), guest.waiting())
            }
            Side::Guest(guest) => format!("joining {}: {:.0}%", guest.host(), guest.loaded() * 100.0),
        })
    }

    pub(crate) fn is_guest(&self) -> bool {
        matches!(self.together, Some(Together { side: Side::Guest(_), .. }))
    }

    /// Whether what one person does is seen by others, so that a menu can't stop time.
    pub(crate) fn is_shared(&self) -> bool {
        match &self.together {
            Some(Together { side: Side::Host(host, _), .. }) => !host.is_alone(),
            other => other.is_some(),
        }
    }

    /// The world was changed by something that the others don't know.
    pub(crate) fn tell_change(&mut self) {
        if let Some(Together { side: Side::Host(host, _), .. }) = &mut self.together {
            host.changed();
        }
    }

    /// Once per picture. Guests get how far the picture is between two ticks, since the host decides about their time.
    pub(crate) fn meet(&mut self, seconds: f32, after: &mut dyn FnMut(&World)) -> Option<f32> {
        for wish in self.systems.iter_mut().flat_map(|s| s.wishes()).collect::<Vec<_>>() {
            let done = match wish.split_whitespace().collect::<Vec<_>>()[..] {
                ["host"] => self.host(PORT),
                ["join"] => self.join(None),
                ["join", to] => self.join(Some(to)),
                ["leave"] => self.leave(),
                _ => Err(format!("together {wish}: it is host, join, join ADDRESS or leave")),
            };
            self.log.push(done.unwrap_or_else(|why| format!("ERROR {why}")));
        }
        let now = self.together.as_ref()?.began.elapsed().as_secs_f64();
        match &mut self.together.as_mut()?.side {
            Side::Host(host, _) => {
                host.work(now);
                self.log.extend(host.take_log());
                for wrong in host.take_wrong() {
                    let tables = self.world.tables();
                    let parts: Vec<&str> = wrong.parts.iter().map(|i| i.checked_sub(1).and_then(|i| tables.get(i)).map_or("which entities there are", |t| &t.schema().name)).collect();
                    self.log.push(format!("WARNING player {} had another game before tick {}, in: {}. They get it again from here", wrong.player, wrong.frame, parts.join(", ")));
                }
                return None;
            }
            Side::Guest(guest) => guest.work(now),
        }
        Some(self.follow(seconds, after))
    }

    fn guest(&mut self) -> Option<&mut Guest<Udp>> {
        match &mut self.together {
            Some(Together { side: Side::Guest(guest), .. }) => Some(guest),
            _ => None,
        }
    }

    fn follow(&mut self, seconds: f32, after: &mut dyn FnMut(&World)) -> f32 {
        let Some(guest) = self.guest() else { return 1.0 };
        if let Some(why) = guest.ended().map(str::to_string) {
            self.log.push(format!("WARNING {why}. You play on alone"));
            let _ = self.leave();
            return 1.0;
        }
        if let Some(bytes) = guest.take_state() {
            let me = guest.player();
            self.world.me = me;
            if let Err(why) = self.take_game(&bytes) {
                self.log.push(format!("ERROR the host's game can't be read: {why}"));
                let _ = self.leave();
                return 1.0;
            }
            self.look_ahead(false);
            self.ahead[0] = self.ahead[1];
            self.shown(&mut *after);
        }
        let dt = self.clock.dt;
        self.debt = (self.debt + seconds.max(0.0) * self.tempo()).min(dt * 4.0);
        let mut due = 0;
        while self.debt >= dt {
            self.debt -= dt;
            due += 1;
        }
        let mut presses = due;
        let is_starved = self.together.as_ref().is_some_and(|t| t.is_starved);
        if is_starved && due == 0 && self.guest().is_some_and(|g| g.coming().is_some()) {
            (due, self.debt) = (1, 0.0);
        }
        let started = Instant::now();
        let mut is_starved = is_starved && due == 0;
        loop {
            let is_pressed = presses > 0;
            if is_pressed {
                presses -= 1;
                let input = self.input().rounded();
                self.guest().map(|g| g.press(input));
            }
            let Some(guest) = self.guest() else { return 1.0 };
            if due == 0 && presses == 0 && (guest.waiting() <= FAR || started.elapsed().as_millis() >= 12) {
                break;
            }
            let (is_late, Some(number)) = (guest.is_late(), guest.coming()) else {
                is_starved = true;
                due = 0;
                if is_pressed {
                    self.look_ahead(true);
                }
                if presses > 0 {
                    continue;
                }
                break;
            };
            // Before anything of this tick happens, as the host does it.
            if number % CHECKS == 0 {
                let check = self.world.check();
                self.guest().map(|g| g.report(number, check));
            }
            let Some(frame) = self.guest().and_then(|g| g.next()) else { break };
            due = i32::max(due - 1, 0) + is_late as i32;
            self.checkpoint();
            self.live(frame);
            self.after_tick();
            self.look_ahead(is_pressed);
            self.shown(&mut *after);
        }
        if let Some(together) = &mut self.together {
            together.is_starved = is_starved;
        }
        // Better to stand still for a moment than to show the same movement twice.
        if is_starved { 1.0 } else { self.debt / dt }
    }

    /// The person here turned and walked, but the host's frames with that come later. The picture already shows it.
    fn look_ahead(&mut self, is_pressed: bool) {
        let me = self.world.me;
        let Some(Together { side: Side::Guest(guest), .. }) = &self.together else { return };
        self.ahead = [self.ahead[1], guest.unseen().fold(Vec2::ZERO, |sum, i| sum + i.look)];
        let old = std::mem::take(&mut self.steps_ahead);
        let Some(figure) = figure_of(&self.world, me) else { return };
        let Some(place) = row_of::<Place>(&self.world, figure.index).copied() else { return };
        let Some(own) = row_of::<Controls>(&self.world, figure.index).copied() else { return };
        // As `give` will do it.
        let mut down = own.down;
        let inputs: Vec<Controls> = guest.unseen().map(|i| {
            let now = Controls { walk: i.walk, look: i.look, held: i.held, pressed: i.held & !down, released: down & !i.held, down: i.held, ..own };
            down = i.held;
            now
        }).collect();
        let Some(way) = self.systems.iter().find_map(|s| s.foresee(&self.world, figure, &inputs, self.clock.dt)) else { return };
        let now = way.last().map_or(place.position, |p| *p);
        // Where it was shown, unless that was somebody else, or far away.
        let known = if is_pressed { way.len().checked_sub(2).map_or(place.position, |i| way[i]) } else { now };
        let wrong = if old.figure == figure { old.at - known } else { Vec3::ZERO };
        // What was foreseen wrongly is made good little by little.
        let wrong = if wrong.length() < 2.0 { wrong * 0.88 } else { Vec3::ZERO };
        self.steps_ahead = StepsAhead { figure, at: now + wrong, shift: now + wrong - place.position };
    }

    /// Calls `f` with the world as the person here should see it: with the steps that the others don't know yet.
    pub fn shown<T>(&mut self, f: impl FnOnce(&World) -> T) -> T {
        let StepsAhead { figure, shift, .. } = self.steps_ahead;
        let place = row_of::<Place>(&self.world, figure.index).copied().filter(|_| self.is_guest() && self.world.is_alive(figure) && shift.length_squared() > 1e-8);
        let Some(place) = place else { return f(&self.world) };
        let put = |at: Vec3, world: &mut World| drop(world.set(figure, Place::NAME, "position", &Value::Vec3(at)));
        put(place.position + shift, &mut self.world);
        let out = f(&self.world);
        put(place.position, &mut self.world);
        out
    }

    /// The host's game instead of ours. Only the first time also the menu that is open there.
    fn take_game(&mut self, bytes: &[u8]) -> Result<()> {
        let was_in = self.together.as_mut().is_some_and(|t| std::mem::replace(&mut t.was_in, true));
        self.restore(bytes, was_in)?;
        // The files of this computer have nothing to do with it.
        self.forget_slots();
        if !was_in {
            self.systems.iter_mut().for_each(|s| s.resume());
        }
        Ok(())
    }

    /// What the person at this computer does.
    fn input(&mut self) -> Input {
        let controls = self.controls();
        let mut acts = share(&mut self.systems, &self.world);
        if let Some(Together { side: Side::Guest(guest), tells, .. }) = &mut self.together {
            if guest.is_playing() && acts.is_empty() {
                acts = tells.pop_front().unwrap_or_default();
            }
        }
        Input { walk: controls.walk, look: controls.look, held: controls.held, acts }
    }

    /// True if this was a tick for everybody.
    pub(crate) fn host_tick(&mut self) -> bool {
        if !matches!(self.together, Some(Together { side: Side::Host(..), .. })) {
            return false;
        }
        let input = self.input();
        // Not `self.together`, or the rest of the game couldn't be used beside it.
        let Some(Together { side: Side::Host(mut host, port), began, .. }) = self.together.take() else { return false };
        if host.wants_state() {
            host.give(&self.save());
        }
        let check = host.wants_check().then(|| self.world.check());
        let frame = host.next(input, check);
        self.together = Some(Together { began, ..Together::new(Side::Host(host, port)) });
        self.live(frame);
        true
    }

    /// One tick with everybody. The same on all computers.
    fn live(&mut self, frame: Frame) {
        players(frame.went).for_each(|p| self.goes(p));
        players(frame.came).for_each(|p| self.comes(p));
        for (player, input) in &frame.inputs {
            redo(&mut self.systems, &input.acts);
            take_values(&mut self.world, *player, &input.acts);
        }
        let all: Vec<(u32, Controls)> = frame.inputs.iter().map(|(player, input)| {
            (*player, Controls { walk: input.walk, look: input.look, held: input.held, ..Controls::default() })
        }).collect();
        self.pass(&all);
    }

    fn send(&mut self, kind: &str, player: u32) {
        let kind = self.world.texts.put(kind);
        let source = figure_of(&self.world, player).unwrap_or(Entity::NONE);
        let at = row_of::<Place>(&self.world, source.index).filter(|_| self.world.is_alive(source)).map_or(Vec3::ZERO, |p| p.position);
        self.world.events.send(Event { kind, source, target: Entity::NONE, value: player as f32, at });
    }

    pub(crate) fn comes(&mut self, player: u32) {
        // A level may have somebody for them already.
        if figure_of(&self.world, player).is_none() {
            let (ids, all) = rows::<Guests>(&self.world);
            let of_host = |id: u32| row_of::<Controls>(&self.world, id).is_none_or(|c| c.player == 0);
            let roots: Vec<(Entity, Guests)> = ids.iter().zip(all)
                .filter(|(id, g)| !self.world.is_alive(g.copy_of) && player < g.most && of_host(**id))
                .filter_map(|(id, g)| Some((self.world.entity(*id)?, *g))).collect();
            for (root, guests) in roots {
                self.make_figure(root, guests, player);
            }
        }
        self.send("joined", player);
    }

    fn make_figure(&mut self, root: Entity, guests: Guests, player: u32) {
        let all = group(&self.world, root, 0);
        let place = row_of::<Place>(&self.world, root.index).copied();
        // Not into a wall.
        let way = guests.apart * player as f32;
        let from = place.map_or(Vec3::ZERO, |p| p.position);
        let free = (way.length() > 0.01).then(|| {
            let ask = RayAsk { from, direction: way.normalize(), reach: way.length() + 0.5, ignore: root };
            crate::game::nearest(&self.systems, &ask).map_or(way, |hit| way.normalize() * (hit.distance - 0.5).max(0.0))
        });
        let copies = self.world.copy_all(&all, &|name| format!("{name}-p{player}"));
        let Some(first) = all.iter().position(|e| *e == root).and_then(|i| copies.get(i).copied()) else { return };
        for copy in &copies {
            for kind in ["save", "lasting"] {
                if let Ok(table) = self.world.table_number(kind) {
                    self.world.remove(*copy, table);
                }
            }
            if let Ok(table) = self.world.table_number(Controls::NAME) {
                if self.world.remove(*copy, table) {
                    let _ = self.world.add(*copy, table);
                    let _ = self.world.set(*copy, Controls::NAME, "player", &Value::U32(player));
                }
            }
            let _ = self.world.set(*copy, Camera::NAME, "player", &Value::U32(player));
        }
        let _ = self.world.set(first, Guests::NAME, "copy_of", &Value::Entity(root));
        let _ = self.world.set(first, Guests::NAME, "player", &Value::U32(player));
        if place.is_some() {
            let _ = self.world.set(first, Place::NAME, "position", &Value::Vec3(from + free.unwrap_or(way)));
        }
    }

    pub(crate) fn goes(&mut self, player: u32) {
        let (ids, all) = rows::<Guests>(&self.world);
        let roots: Vec<Entity> = ids.iter().zip(all).filter(|(_, g)| g.copy_of != Entity::NONE && g.player == player)
            .filter_map(|(id, _)| self.world.entity(*id)).collect();
        if !roots.is_empty() || figure_of(&self.world, player).is_some() {
            self.send("left", player);
        }
        for root in roots {
            for e in group(&self.world, root, player) {
                self.world.despawn(e);
            }
        }
    }

    /// Commands that would make this computer's game another one than the host's.
    pub(crate) fn guest_may(&self, verb: &str) -> Result<()> {
        let is_other = matches!(verb, "set" | "add" | "del" | "copy" | "build" | "wheels" | "rename" | "undo" | "keep" | "restart" | "step" | "pace" | "load" | "replay" | "record" | "module" | "host" | "join");
        if is_other && self.is_guest() { Err(format!("you are a guest here, so '{verb}' belongs to the host's computer")) } else { Ok(()) }
    }
}
