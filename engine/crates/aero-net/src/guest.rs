//! A computer that plays along.
use crate::host::{PIECE, WINDOW};
use crate::pack::{self, Frame, Input};
use crate::*;
use aero_world::bytes::{put_words, Reader};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::thread::JoinHandle;

/// A larger state than this is a mistake or a lie.
const MOST_BYTES: usize = 256 << 20;
/// Unpacked.
const MOST_STATE: usize = 1 << 30;
/// Inputs that are sent again until the host has them.
const MOST_INPUTS: usize = 120;
/// Ten seconds: longer than anybody is behind.
const LOGGED: usize = 600;

/// A state on its way here.
struct Load {
    id: u32,
    next: u32,
    bytes: Vec<u8>,
    has: Vec<bool>,
    /// The first piece that is missing, and how many are.
    first: usize,
    missing: usize,
    asked: f64,
    /// Pieces that came since then.
    came: u32,
    expected: u32,
}

pub struct Guest<W: Wire> {
    pub wire: W,
    host: SocketAddr,
    /// Looks up the host's name, which can take seconds.
    asks: Option<JoinHandle<Result<SocketAddr>>>,
    game: u64,
    /// From the host, once it let us in.
    token: Option<u64>,
    player: u32,
    has: u32,
    load: Option<Load>,
    /// A whole state, and the first frame after it.
    state: Option<(Vec<u8>, u32)>,
    frames: VecDeque<Frame>,
    /// The next frame that is played.
    next: u32,
    inputs: VecDeque<Input>,
    first_input: u32,
    /// The last ones, whether the host has them or not, with the number of the first, and how many it had used before
    /// which frame.
    log: VecDeque<Input>,
    first_logged: u32,
    used: VecDeque<(u32, u32)>,
    /// Before which frame, one number for each part of the game, and in how many packets it was sent.
    check: (u32, Vec<u16>, u32),
    began: f64,
    heard: f64,
    sent: f64,
    now: f64,
    /// Why it is over.
    end: Option<String>,
    fewest: usize,
    extra: usize,
}

impl<W: Wire> Guest<W> {
    pub fn new(wire: W, host: SocketAddr, game: u64) -> Guest<W> {
        Guest {
            wire, host, asks: None, game, token: None, player: 0, has: 0, load: None, state: None, frames: VecDeque::new(), next: 0,
            inputs: VecDeque::new(), first_input: 0, log: VecDeque::new(), first_logged: 0, used: VecDeque::new(), check: (0, Vec::new(), 0), began: f64::MIN, heard: f64::MIN, sent: f64::MIN, now: 0.0,
            end: None, fewest: usize::MAX, extra: 0,
        }
    }

    /// To a host with this name or address.
    pub fn to(wire: W, host: &str, game: u64) -> Guest<W> {
        let mut out = Guest::new(wire, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)), game);
        let host = host.to_string();
        out.asks = Some(std::thread::spawn(move || address(&host)));
        out
    }

    /// Reads and answers. Call it once per picture.
    pub fn work(&mut self, now: f64) {
        self.now = now;
        if self.asks.as_ref().is_some_and(|a| !a.is_finished()) || self.end.is_some() {
            return;
        }
        if let Some(asks) = self.asks.take() {
            match asks.join().unwrap_or_else(|_| Err("the host's name can't be looked up".into())) {
                Ok(host) => self.host = host,
                Err(why) => {
                    self.end = Some(why);
                    return;
                }
            }
        }
        if self.began == f64::MIN {
            (self.began, self.heard) = (now, now);
        }
        let mut packet = [0u8; PACKET + 64];
        for _ in 0..8192 {
            let Some((from, count)) = self.wire.receive(&mut packet) else { break };
            // Whoever answers first when we asked everybody.
            if from == self.host || (self.token.is_none() && self.is_looking()) {
                let _ = self.read(from, &packet[..count.min(PACKET + 64)]);
            }
        }
        if now - self.heard > SILENCE && self.end.is_none() {
            self.end = Some(if self.is_looking() { "nobody hosts a game in this network".into() } else if self.token.is_some() { "the host doesn't answer any more".into() } else { format!("nobody plays at {}", self.host) });
        }
        if self.end.is_none() {
            self.tell();
        }
    }

    /// No address was given: everybody in this network is asked.
    fn is_looking(&self) -> bool {
        self.host.ip() == IpAddr::V4(Ipv4Addr::BROADCAST)
    }

    fn read(&mut self, from: SocketAddr, packet: &[u8]) -> Result<()> {
        let mut r = Reader::new(packet);
        if r.u32()? != MAGIC {
            return Err("not ours".into());
        }
        let kind = r.u32()?;
        match (kind, self.token) {
            (REFUSED, None) => {
                self.end = Some(r.text()?);
                return Ok(());
            }
            (WELCOME, None) => {
                self.token = Some(r.u64()?);
                self.host = from;
                self.player = r.u32()?.min(31);
                self.heard = self.now;
                return Ok(());
            }
            _ => {}
        }
        if self.token != Some(r.u64()?) {
            return Err("a stranger".into());
        }
        self.heard = self.now;
        match kind {
            FRAMES => self.take_frames(&mut r),
            CHUNK => self.take_piece(&mut r),
            BYE => {
                self.end = Some("the host ended the game".into());
                Ok(())
            }
            _ => Err("unknown".into()),
        }
    }

    fn take_frames(&mut self, r: &mut Reader) -> Result<()> {
        let (must, input, newest, used, first, count) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, pack::u8_of(r)?);
        while self.first_input < input && self.inputs.pop_front().is_some() {
            self.first_input += 1;
        }
        // Packets overtake each other.
        if self.used.back().is_none_or(|u| u.0 < newest && u.1 <= used) {
            self.used.push_back((newest, used));
            if self.used.len() > LOGGED {
                self.used.pop_front();
            }
        }
        let known = self.load.as_ref().map_or(self.has, |l| l.id);
        if must > known && self.state.is_none() {
            self.load = Some(Load { id: must, next: 0, bytes: Vec::new(), has: Vec::new(), first: 0, missing: usize::MAX, asked: f64::MIN, came: 0, expected: 1 });
        }
        let mut old = Frame { number: first.wrapping_sub(1), ..Frame::default() };
        for _ in 0..count {
            let frame = Frame::read(&old, r)?;
            old = frame.clone();
            let wanted = self.next.wrapping_add(self.frames.len() as u32);
            if self.has != 0 && frame.number == wanted && self.frames.len() < 100_000 {
                self.frames.push_back(frame);
            }
        }
        Ok(())
    }

    fn take_piece(&mut self, r: &mut Reader) -> Result<()> {
        let (id, next, total, index) = (r.u32()?, r.u32()?, r.u32()? as usize, r.u32()? as usize);
        let Some(load) = self.load.as_mut().filter(|l| l.id == id) else { return Ok(()) };
        if load.missing == usize::MAX {
            if total == 0 || total > MOST_BYTES {
                return Err("a state of an impossible size".into());
            }
            (load.next, load.bytes, load.has) = (next, vec![0; total], vec![false; total.div_ceil(PIECE)]);
            load.missing = load.has.len();
        }
        let piece = r.rest();
        let Some(from) = index.checked_mul(PIECE).filter(|f| *f < load.bytes.len()) else { return Err("a piece of nothing".into()) };
        let to = load.bytes.len().min(from + PIECE);
        if load.has[index] || piece.len() != to - from {
            return Ok(());
        }
        load.bytes[from..to].copy_from_slice(piece);
        load.has[index] = true;
        (load.missing, load.came) = (load.missing - 1, load.came + 1);
        while load.has.get(load.first) == Some(&true) {
            load.first += 1;
        }
        if load.missing == 0 {
            let load = self.load.take().ok_or("just looked")?;
            match aero_codec::lz_decompress(&load.bytes, MOST_STATE) {
                Ok(bytes) => {
                    // What was played before doesn't count any more.
                    (self.has, self.next, self.check) = (load.id, load.next, (0, Vec::new(), 0));
                    self.frames.clear();
                    self.state = Some((bytes, load.next));
                }
                // The next packet with frames asks for it again.
                Err(_) => return Err("a damaged state".into()),
            }
        }
        Ok(())
    }

    fn tell(&mut self) {
        let Some(token) = self.token else {
            if self.now - self.sent > 0.25 {
                self.sent = self.now;
                let mut out = Vec::new();
                put_words(&mut out, &[MAGIC, HELLO, self.game as u32, (self.game >> 32) as u32]);
                self.wire.send(self.host, &out);
            }
            return;
        };
        let token = [token as u32, (token >> 32) as u32];
        if let Some(load) = &mut self.load {
            // The next ones as soon as most have come, or if they seem lost.
            if load.came * 4 >= load.expected * 3 || self.now - load.asked > 0.1 {
                (load.asked, load.came) = (self.now, 0);
                let mut out = Vec::new();
                put_words(&mut out, &[MAGIC, WANT, token[0], token[1], load.id, load.first as u32]);
                let mut missing = [0u8; WINDOW as usize / 8];
                load.expected = 0;
                for i in 0..WINDOW as usize {
                    // Before the first piece came, nobody knows how many there are.
                    if if load.has.is_empty() { i == 0 } else { load.has.get(load.first + i) == Some(&false) } {
                        missing[i / 8] |= 1 << (i % 8);
                        load.expected += 1;
                    }
                }
                out.extend_from_slice(&missing);
                self.wire.send(self.host, &out);
            }
        }
        if self.now - self.sent < PACE {
            return;
        }
        self.sent = self.now;
        let mut out = Vec::with_capacity(PACKET);
        put_words(&mut out, &[MAGIC, PLAY, token[0], token[1]]);
        put_words(&mut out, &[self.has, self.next.wrapping_add(self.frames.len() as u32), self.check.0, self.first_input]);
        // Often enough that one of them arrives, and otherwise not at all.
        let parts = if self.check.2 < 4 { &self.check.1[..] } else { &[] };
        pack::put16(&mut out, parts.len() as u16);
        parts.iter().for_each(|p| pack::put16(&mut out, *p));
        self.check.2 += 1;
        let count_at = out.len();
        out.push(0);
        let nothing = Input::default();
        let (mut old, mut count) = (&nothing, 0u8);
        for input in &self.inputs {
            let length = out.len();
            input.put(old, &mut out);
            if out.len() > PACKET {
                out.truncate(length);
                break;
            }
            (old, count) = (input, count + 1);
        }
        out[count_at] = count;
        self.wire.send(self.host, &out);
    }

    /// What the person here pressed in a tick's time.
    pub fn press(&mut self, input: Input) {
        if self.has == 0 {
            return;
        }
        let input = input.rounded();
        if self.inputs.len() >= MOST_INPUTS {
            // The host doesn't hear us. Only the newest matters then, but its number has to follow.
            if let Some(last) = self.inputs.back_mut() {
                *last = input.clone();
            }
            self.log.pop_back();
            self.log.push_back(input);
            return;
        }
        self.inputs.push_back(input.clone());
        self.log.push_back(input);
        if self.log.len() > LOGGED {
            self.log.pop_front();
            self.first_logged += 1;
        }
    }

    /// What the person here pressed and the game doesn't show yet, the oldest first.
    pub fn unseen(&self) -> impl Iterator<Item = &Input> {
        // Between two reports each frame used one.
        let at = self.used.partition_point(|u| u.0 <= self.next);
        let used = at.checked_sub(1).map_or(self.first_logged, |i| {
            let most = self.used.get(at).map_or(self.first_input, |u| u.1);
            self.used[i].1.wrapping_add(self.next - self.used[i].0).min(most)
        });
        self.log.iter().skip(used.saturating_sub(self.first_logged) as usize)
    }

    /// The game as the host has it. It replaces ours, and `next` goes on from there.
    pub fn take_state(&mut self) -> Option<Vec<u8>> {
        self.state.take().map(|s| s.0)
    }

    /// The number of the frame that `next` gives, if it is there.
    pub fn coming(&self) -> Option<u32> {
        if self.state.is_some() { None } else { self.frames.front().map(|f| f.number) }
    }

    pub fn next(&mut self) -> Option<Frame> {
        self.coming()?;
        let frame = self.frames.pop_front()?;
        self.next = frame.number.wrapping_add(1);
        self.fewest = self.fewest.min(self.frames.len());
        Some(frame)
    }

    /// Frames that wait.
    pub fn waiting(&self) -> usize {
        self.frames.len()
    }

    /// The number of the frame that comes next, whether it is there or not.
    pub fn next_number(&self) -> u32 {
        self.next
    }

    /// Whether frames have been waiting all the time lately, so that one more can be played to be nearer to the host.
    pub fn is_late(&mut self) -> bool {
        if self.next % 32 == 0 {
            // One waits as a reserve. The others are caught up with a little at a time, so that nobody sees it.
            self.extra = std::mem::replace(&mut self.fewest, usize::MAX).min(self.frames.len()).saturating_sub(1);
        }
        let is_late = self.extra > 0 && self.next % 3 == 0 && self.frames.len() > 1;
        self.extra -= is_late as usize;
        is_late
    }

    /// What the world looks like before this frame.
    pub fn report(&mut self, frame: u32, mut check: Vec<u16>) {
        check.truncate(MOST_PARTS);
        self.check = (frame, check, 0);
    }

    pub fn player(&self) -> u32 {
        self.player
    }

    pub fn is_playing(&self) -> bool {
        self.has != 0
    }

    pub fn host(&self) -> SocketAddr {
        self.host
    }

    /// How much of the state is there, from 0 to 1.
    pub fn loaded(&self) -> f32 {
        self.load.as_ref().map_or(self.is_playing() as u32 as f32, |l| if l.has.is_empty() { 0.0 } else { 1.0 - l.missing as f32 / l.has.len() as f32 })
    }

    pub fn ended(&self) -> Option<&str> {
        self.end.as_deref()
    }

    pub fn close(&mut self) {
        if let Some(token) = self.token.take() {
            let mut out = Vec::new();
            put_words(&mut out, &[MAGIC, BYE, token as u32, (token >> 32) as u32]);
            (0..2).for_each(|_| self.wire.send(self.host, &out));
        }
        self.end = Some("left".into());
    }
}
