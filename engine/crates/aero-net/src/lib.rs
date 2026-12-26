//! Playing together. The game is the same on every computer because the same inputs always give the same game, so only
//! what the players press goes over the wire: a thousand flying bricks cost nothing.
//!
//! The host decides which inputs belong to a tick, and doesn't wait for anybody. A guest plays the host's ticks as they
//! come. Who joins, or has another game than the host, gets the whole state.
mod guest;
mod host;
mod pack;
#[cfg(test)]
mod tests;

pub use guest::Guest;
pub use host::{Host, Wrong};
pub use pack::{Frame, Input, MOST_ACTS};

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, String>;

pub const PORT: u16 = 6464;
/// With the host.
pub const MOST_PLAYERS: usize = 16;
/// Every so many ticks, guests say what their world looks like.
pub const CHECKS: u32 = 64;
/// Numbers in a check.
pub(crate) const MOST_PARTS: usize = 200;
/// Larger ones are cut to pieces on their way through the internet, and then get lost more often.
pub(crate) const PACKET: usize = 1200;
pub(crate) const MAGIC: u32 = u32::from_le_bytes(*b"ANT2");
/// Seconds without a word until somebody counts as gone.
pub(crate) const SILENCE: f64 = 10.0;
/// Seconds between packets, a little less than a tick.
pub(crate) const PACE: f64 = 0.014;

/// What a packet is about.
pub(crate) const HELLO: u32 = 1;
pub(crate) const WELCOME: u32 = 2;
pub(crate) const REFUSED: u32 = 3;
pub(crate) const PLAY: u32 = 4;
pub(crate) const WANT: u32 = 5;
pub(crate) const FRAMES: u32 = 6;
pub(crate) const CHUNK: u32 = 7;
pub(crate) const BYE: u32 = 8;

/// Carries packets. They may get lost, come twice or in another order.
pub trait Wire {
    fn send(&mut self, to: SocketAddr, packet: &[u8]);
    /// The next one that came. It never waits.
    fn receive(&mut self, into: &mut [u8]) -> Option<(SocketAddr, usize)>;
}

pub struct Udp {
    socket: UdpSocket,
    /// Packets that are kept back, to try out how it is with somebody far away: from when on they count.
    late: Duration,
    waiting: VecDeque<(Instant, SocketAddr, Vec<u8>)>,
}

impl Udp {
    /// 0 takes any free port.
    pub fn open(port: u16) -> Result<Udp> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|e| format!("port {port}: {e}"))?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        // To look for hosts in the same network. Without it, only `join` without an address fails.
        let _ = socket.set_broadcast(true);
        Ok(Udp { socket, late: Duration::ZERO, waiting: VecDeque::new() })
    }

    /// Everything arrives so many seconds later.
    pub fn late(self, seconds: f32) -> Udp {
        Udp { late: Duration::from_secs_f32(seconds.clamp(0.0, 5.0)), ..self }
    }

    fn take(&mut self, into: &mut [u8]) -> Option<(SocketAddr, usize)> {
        // Errors here are answers to old packets, from computers that no longer listen.
        for _ in 0..64 {
            match self.socket.recv_from(into) {
                Ok((count, from)) => return Some((from, count)),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return None,
                Err(_) => continue,
            }
        }
        None
    }

    pub fn port(&self) -> u16 {
        self.socket.local_addr().map_or(0, |a| a.port())
    }
}

impl Wire for Udp {
    fn send(&mut self, to: SocketAddr, packet: &[u8]) {
        // What can't be sent is lost, as on any wire.
        let _ = self.socket.send_to(packet, to);
    }

    fn receive(&mut self, into: &mut [u8]) -> Option<(SocketAddr, usize)> {
        if self.late.is_zero() {
            return self.take(into);
        }
        while let Some((from, count)) = self.take(into) {
            self.waiting.push_back((Instant::now() + self.late, from, into[..count].to_vec()));
        }
        if self.waiting.front()?.0 > Instant::now() {
            return None;
        }
        let (_, from, packet) = self.waiting.pop_front()?;
        into[..packet.len()].copy_from_slice(&packet);
        Some((from, packet.len()))
    }
}

/// `192.168.1.5`, `example.org:7000`.
pub fn address(words: &str) -> Result<SocketAddr> {
    let full = if words.contains(':') { words.to_string() } else { format!("{words}:{PORT}") };
    let all = full.to_socket_addrs().map_err(|e| format!("{words}: {e}"))?;
    all.into_iter().find(|a| a.is_ipv4()).ok_or_else(|| format!("{words} has no address that can be used"))
}
