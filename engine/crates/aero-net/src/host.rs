//! The computer whose game counts.
use crate::pack::{Frame, Input};
use crate::*;
use aero_math::Vec2;
use aero_world::bytes::{put_text, put_words, Reader};
use std::collections::VecDeque;

/// Bytes of the state in one packet.
pub(crate) const PIECE: usize = 1100;
/// Pieces that a guest asks for at once.
pub(crate) const WINDOW: u32 = 128;
/// Frames that are kept for who is behind: two minutes. Whoever is further back gets the state again.
const KEEPS: usize = 7200;
/// Seconds between two states, so that a stream of edits doesn't fill the wire.
const RESTS: f64 = 0.5;

struct Seat {
    address: SocketAddr,
    token: u64,
    player: u32,
    /// The state that it needs before it can go on, and the one it has.
    must: u32,
    has: u32,
    /// It is part of the game, since it has the state.
    is_in: bool,
    /// The next frame that it needs after its state, and while that is on its way, with the state that it still has.
    next: u32,
    old_next: u32,
    /// The next input that we need, and those that wait for their tick.
    next_input: u32,
    waiting: VecDeque<Input>,
    last: Input,
    /// The fewest that waited lately. Those are only late.
    fewest: usize,
    heard: f64,
    sent: f64,
    checked: u32,
}

struct State {
    id: u32,
    /// The first frame after it.
    next: u32,
    bytes: Vec<u8>,
}

/// A guest's game that came out differently.
pub struct Wrong {
    pub player: u32,
    pub frame: u32,
    /// Which numbers of the check weren't the same.
    pub parts: Vec<usize>,
}

pub struct Host<W: Wire> {
    pub wire: W,
    /// Those with another game can't play along.
    game: u64,
    seats: Vec<Seat>,
    state: Option<State>,
    stated: f64,
    /// Everybody needs a new state, or only somebody.
    is_changed: bool,
    is_wanted: bool,
    frames: VecDeque<Frame>,
    next: u32,
    checks: VecDeque<(u32, Vec<u16>)>,
    wrong: Vec<Wrong>,
    came: u32,
    went: u32,
    seed: u64,
    now: f64,
    log: Vec<String>,
}

impl<W: Wire> Host<W> {
    /// `game` is the same number for the same game, and `seed` one that nobody can guess.
    pub fn new(wire: W, game: u64, seed: u64) -> Host<W> {
        Host {
            wire, game, seed, seats: Vec::new(), state: None, stated: f64::MIN, is_changed: false, is_wanted: false,
            frames: VecDeque::new(), next: 1, checks: VecDeque::new(), wrong: Vec::new(), came: 0, went: 0, now: 0.0, log: Vec::new(),
        }
    }

    /// Reads and answers. Call it once per picture, also while time stands still.
    pub fn work(&mut self, now: f64) {
        self.now = now;
        let mut packet = [0u8; PACKET + 64];
        for _ in 0..4096 {
            let Some((from, count)) = self.wire.receive(&mut packet) else { break };
            // Strangers send all kinds of things. They get no answer.
            let _ = self.read(from, &packet[..count.min(PACKET + 64)]);
        }
        for i in (0..self.seats.len()).rev() {
            if now - self.seats[i].heard > SILENCE {
                self.leave(i, "doesn't answer any more");
            }
        }
        self.tell();
    }

    fn leave(&mut self, seat: usize, why: &str) {
        let seat = self.seats.remove(seat);
        if seat.is_in {
            self.went |= 1 << seat.player;
        }
        self.log.push(format!("player {} {why}", seat.player));
    }

    fn read(&mut self, from: SocketAddr, packet: &[u8]) -> Result<()> {
        let mut r = Reader::new(packet);
        if r.u32()? != MAGIC {
            return Err("not ours".into());
        }
        let kind = r.u32()?;
        if kind == HELLO {
            let game = r.u64()?;
            return self.greet(from, game);
        }
        let token = r.u64()?;
        let index = self.seats.iter().position(|s| s.address == from && s.token == token).ok_or("a stranger")?;
        self.seats[index].heard = self.now;
        match kind {
            PLAY => self.hear(index, &mut r),
            WANT => self.hand_out(index, &mut r),
            BYE => {
                self.leave(index, "left");
                Ok(())
            }
            _ => Err("unknown".into()),
        }
    }

    fn greet(&mut self, from: SocketAddr, game: u64) -> Result<()> {
        let mut out = Vec::new();
        let known = self.seats.iter().position(|s| s.address == from);
        let free = (1..MOST_PLAYERS as u32).find(|p| self.went >> p & 1 == 0 && self.seats.iter().all(|s| s.player != *p));
        let refusal = if game != self.game {
            Some("the host plays another game, or another version of it")
        } else if known.is_none() && free.is_none() {
            Some("the host has no room for more players")
        } else {
            None
        };
        if let Some(why) = refusal {
            put_words(&mut out, &[MAGIC, REFUSED]);
            put_text(&mut out, why);
            self.wire.send(from, &out);
            return Ok(());
        }
        let index = match (known, free) {
            (Some(index), _) => index,
            (None, Some(player)) => {
                self.seed = mixed(self.seed ^ (self.now * 1e6) as u64);
                self.is_wanted = true;
                self.seats.push(Seat {
                    address: from, token: self.seed, player, must: 0, has: 0, is_in: false, next: self.next, old_next: self.next, next_input: 0,
                    waiting: VecDeque::new(), last: Input::default(), fewest: 0, heard: self.now, sent: f64::MIN, checked: 0,
                });
                self.seats.len() - 1
            }
            _ => return Ok(()),
        };
        let seat = &self.seats[index];
        put_words(&mut out, &[MAGIC, WELCOME, seat.token as u32, (seat.token >> 32) as u32, seat.player]);
        self.wire.send(from, &out);
        Ok(())
    }

    /// What a guest pressed, and how far it is.
    fn hear(&mut self, index: usize, r: &mut Reader) -> Result<()> {
        let (has, next, check_at, first) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
        let parts = pack::u16_of(r)? as usize;
        if parts > MOST_PARTS {
            return Err("too many parts".into());
        }
        let check = (0..parts).map(|_| pack::u16_of(r)).collect::<Result<Vec<u16>>>()?;
        let count = pack::u8_of(r)?;
        let seat = &mut self.seats[index];
        if has >= seat.must && seat.must != 0 {
            seat.has = has;
            // Only forward: packets overtake each other. A new state may lead back, and that goes through `hand_out`.
            if next > seat.next && next <= self.next {
                seat.next = next;
            }
            if !seat.is_in {
                seat.is_in = true;
                self.came |= 1 << seat.player;
                self.log.push(format!("player {} plays along, from {}", seat.player, seat.address));
            }
            let own = self.checks.iter().find(|c| c.0 == check_at && !check.is_empty()).map(|c| &c.1);
            // Not while a change is on its way, and not about ticks from before the newest state.
            let is_fair = !self.is_changed && self.state.as_ref().is_some_and(|s| check_at >= s.next);
            if let Some(own) = own.filter(|_| check_at > seat.checked && is_fair) {
                seat.checked = check_at;
                if *own != check {
                    let parts = (0..own.len().max(check.len())).filter(|i| own.get(*i) != check.get(*i)).collect();
                    self.wrong.push(Wrong { player: seat.player, frame: check_at, parts });
                    (seat.must, self.is_wanted) = (0, true);
                }
            }
        } else if next <= self.next {
            seat.old_next = seat.old_next.max(next);
        }
        let mut old = Input::default();
        for number in 0..count as u32 {
            let input = Input::read(&old, r)?;
            old = input.clone();
            if first.checked_add(number) == Some(seat.next_input) {
                seat.next_input += 1;
                if seat.waiting.len() >= 120 {
                    seat.waiting.pop_front();
                }
                seat.waiting.push_back(input);
            }
        }
        Ok(())
    }

    /// Pieces of the state that a guest asked for.
    fn hand_out(&mut self, index: usize, r: &mut Reader) -> Result<()> {
        let (id, first) = (r.u32()?, r.u32()?);
        let Some(state) = self.state.as_ref().filter(|s| s.id == id) else { return Ok(()) };
        let seat = &mut self.seats[index];
        // It will need all frames after this state, even if it had them once.
        seat.next = state.next;
        let missing = r.take(WINDOW as usize / 8)?;
        for i in (0..WINDOW).filter(|i| missing[*i as usize / 8] >> (i % 8) & 1 != 0) {
            let Some(from) = first.checked_add(i).and_then(|n| (n as usize).checked_mul(PIECE)).filter(|f| *f < state.bytes.len()) else { break };
            let piece = &state.bytes[from..state.bytes.len().min(from + PIECE)];
            let mut out = Vec::with_capacity(PACKET);
            put_words(&mut out, &[MAGIC, CHUNK, seat.token as u32, (seat.token >> 32) as u32]);
            put_words(&mut out, &[id, state.next, state.bytes.len() as u32, first + i]);
            out.extend_from_slice(piece);
            self.wire.send(seat.address, &out);
        }
        Ok(())
    }

    /// Sends everybody the frames that they don't have yet. Those that were lost are in it again.
    fn tell(&mut self) {
        let first_kept = self.frames.front().map_or(self.next, |f| f.number);
        for seat in &mut self.seats {
            if self.now - seat.sent < PACE {
                continue;
            }
            seat.sent = self.now;
            let is_whole = seat.must != 0 && seat.has >= seat.must;
            if is_whole && seat.next < first_kept {
                (seat.must, self.is_wanted) = (0, true);
            }
            if is_whole {
                seat.old_next = seat.next;
            }
            let mut from = seat.old_next.saturating_sub(first_kept) as usize;
            for round in 0..8 {
                let mut out = Vec::with_capacity(PACKET);
                put_words(&mut out, &[MAGIC, FRAMES, seat.token as u32, (seat.token >> 32) as u32]);
                put_words(&mut out, &[seat.must, seat.next_input, self.next, seat.next_input - seat.waiting.len() as u32, first_kept.saturating_add(from as u32)]);
                let count_at = out.len();
                out.push(0);
                let nothing = Frame::default();
                let (mut old, mut count) = (&nothing, 0u8);
                // Nobody can read them who hasn't got any state yet.
                for frame in self.frames.iter().skip(if seat.has == 0 { usize::MAX } else { from }).take(250) {
                    let length = out.len();
                    frame.put(old, &mut out);
                    if out.len() > PACKET && count > 0 {
                        out.truncate(length);
                        break;
                    }
                    (old, count) = (frame, count + 1);
                }
                out[count_at] = count;
                from += count as usize;
                if round == 0 || count > 0 {
                    self.wire.send(seat.address, &out);
                }
                if count == 0 || from >= self.frames.len() {
                    break;
                }
            }
        }
    }

    /// The world was changed by something else than inputs.
    pub fn changed(&mut self) {
        self.is_changed |= !self.seats.is_empty();
    }

    /// Whether somebody waits for the state of the game. Then call `give`.
    pub fn wants_state(&self) -> bool {
        (self.is_changed || self.is_wanted) && self.now - self.stated >= RESTS
    }

    /// The game as it is now, before the next frame.
    pub fn give(&mut self, bytes: &[u8]) {
        let id = self.state.as_ref().map_or(1, |s| s.id + 1);
        self.state = Some(State { id, next: self.next, bytes: aero_codec::lz_compress(bytes) });
        for seat in &mut self.seats {
            if self.is_changed || seat.has < seat.must || seat.must == 0 {
                seat.must = id;
            }
        }
        (self.is_changed, self.is_wanted, self.stated) = (false, false, self.now);
    }

    /// Whether `next` wants to know what the world looks like now.
    pub fn wants_check(&self) -> bool {
        self.next % CHECKS == 0 && !self.seats.is_empty()
    }

    /// Everybody's inputs for the tick that comes now.
    pub fn next(&mut self, own: Input, check: Option<Vec<u16>>) -> Frame {
        if let Some(mut check) = check {
            check.truncate(MOST_PARTS);
            self.checks.push_back((self.next, check));
            if self.checks.len() > 128 {
                self.checks.pop_front();
            }
        }
        let mut frame = Frame { number: self.next, inputs: vec![(0, own.rounded())], came: self.came, went: self.went };
        (self.came, self.went) = (0, 0);
        for seat in self.seats.iter_mut().filter(|s| s.is_in) {
            frame.inputs.push((seat.player, seat.take(self.next)));
        }
        frame.inputs.sort_by_key(|i| i.0);
        self.next = self.next.wrapping_add(1);
        if self.seats.is_empty() {
            self.frames.clear();
            return frame;
        }
        self.frames.push_back(frame.clone());
        // Kept while somebody may still ask.
        let loads = |s: &Seat| if s.has < s.must || s.must == 0 { self.state.as_ref().map_or(u32::MAX, |s| s.next).min(s.next) } else { s.next };
        let needed = self.seats.iter().map(loads).min().unwrap_or(self.next);
        while self.frames.len() > KEEPS || self.frames.front().is_some_and(|f| f.number < needed) {
            self.frames.pop_front();
        }
        frame
    }

    /// Nobody else is here, and nobody is joining.
    pub fn is_alone(&self) -> bool {
        self.seats.is_empty() && self.went == 0
    }

    pub fn players(&self) -> usize {
        1 + self.seats.iter().filter(|s| s.is_in).count()
    }

    /// One line for each guest.
    pub fn report(&self) -> Vec<String> {
        self.seats.iter().map(|s| {
            let state = if s.is_in { format!("{} ticks behind, the same game at tick {}", self.next.saturating_sub(s.next), s.checked) } else { "joining".into() };
            format!("player {} {} {state}", s.player, s.address)
        }).collect()
    }

    /// Who had another game since the last call. They get the state again by themselves.
    pub fn take_wrong(&mut self) -> Vec<Wrong> {
        std::mem::take(&mut self.wrong)
    }

    /// What happened since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Tells everybody that it is over.
    pub fn close(&mut self) {
        for seat in &self.seats {
            let mut out = Vec::new();
            put_words(&mut out, &[MAGIC, BYE, seat.token as u32, (seat.token >> 32) as u32]);
            // Twice, since nobody answers this one.
            (0..2).for_each(|_| self.wire.send(seat.address, &out));
        }
        self.seats.clear();
    }
}

impl Seat {
    /// The input for this tick. A late one doesn't stop the game: the same buttons stay down.
    fn take(&mut self, frame: u32) -> Input {
        self.fewest = self.fewest.min(self.waiting.len());
        let mut out = self.waiting.pop_front().unwrap_or_else(|| self.last.kept());
        // If some always wait, they come late for nothing. Several then become one.
        if frame % 16 == 0 {
            for _ in 0..if self.fewest > 1 { self.fewest.div_ceil(2).min(20) } else { 0 } {
                let Some(next) = self.waiting.front() else { break };
                // Not if a short press would get lost, or a fast turn.
                let look = Vec2::new(out.look.x + next.look.x, out.look.y + next.look.y);
                if out.held & !self.last.held & !next.held != 0 || out.acts.len() + next.acts.len() > MOST_ACTS || look.length() > 1.5 {
                    break;
                }
                let acts = [&out.acts[..], &next.acts[..]].concat();
                out = Input { look, acts, ..next.clone() }.rounded();
                self.waiting.pop_front();
            }
            self.fewest = usize::MAX;
        }
        self.last = out.kept();
        out
    }
}

fn mixed(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ x >> 31
}
