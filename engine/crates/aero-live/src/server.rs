//! The socket. Only for this machine, only for who can read the game's folder, and only in development.
//!
//! A message is its length as 4 little-endian bytes, then text. A request is `NAME ROLE`, a line end and commands.
use crate::desk::{Desk, Role};
use crate::{Engine, Result};
use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

#[cfg_attr(unix, path = "socket_unix.rs")]
#[cfg_attr(windows, path = "socket_windows.rs")]
mod socket;
pub use socket::Stream;

/// How long a game on this machine may take to take a call.
const CALL: Duration = Duration::from_millis(300);

struct Client {
    id: u64,
    stream: Stream,
    /// Has said the listener's secret, if that has one.
    is_trusted: bool,
    received: Vec<u8>,
    unsent: Vec<u8>,
    gone: bool,
}

pub struct Server {
    path: String,
    listener: socket::Listener,
    clients: Vec<Client>,
    next: u64,
    pub desk: Desk,
    /// When the last call came or was answered.
    heard: Instant,
}

const MOST_BYTES: usize = 1 << 20;
const MOST_CLIENTS: usize = 32;

fn text(e: std::io::Error) -> String {
    e.to_string()
}

impl Server {
    /// What a crashed game left behind is replaced. A game that still answers isn't.
    pub fn open(path: &str) -> Result<Server> {
        if socket::connect(path, CALL).is_ok() {
            return Err(format!("another game already answers at {path}"));
        }
        let listener = socket::Listener::open(path)?;
        Ok(Server { path: path.into(), listener, clients: Vec::new(), next: 1, desk: Desk::new(), heard: Instant::now() })
    }

    /// How long nobody has wanted anything. 0 while somebody waits for an answer.
    pub fn quiet(&self) -> Duration {
        if self.desk.is_waiting() { Duration::ZERO } else { self.heard.elapsed() }
    }

    /// Sleeps until somebody calls, but not longer than this.
    pub fn rest(&self, longest: Duration) {
        socket::rest(&self.listener, self.clients.iter().filter(|c| !c.gone).map(|c| (&c.stream, !c.unsent.is_empty())), longest);
    }

    /// Once per frame. It never waits.
    pub fn work(&mut self, engine: &mut dyn Engine) {
        while let Some(stream) = self.listener.accept() {
            if self.clients.len() >= MOST_CLIENTS || stream.set_nonblocking(true).is_err() {
                continue;
            }
            self.clients.push(Client {
                id: self.next,
                stream,
                is_trusted: false,
                received: Vec::new(),
                unsent: Vec::new(),
                gone: false,
            });
            self.next += 1;
        }
        for client in &mut self.clients {
            client.receive();
            if !client.trust(self.listener.secret()) {
                continue;
            }
            while let Some(message) = client.message() {
                let (head, commands) = message.split_once('\n').unwrap_or((&message, ""));
                let (who, role) = head.split_once(' ').unwrap_or((head, ""));
                if !valid(who, role) {
                    client.gone = true;
                    break;
                }
                let role = if role == "player" { Role::Player } else { Role::Builder };
                self.desk.take(client.id, who, role, commands);
                self.heard = Instant::now();
            }
        }
        for (id, reply) in self.desk.work(engine) {
            self.heard = Instant::now();
            // Whoever has hung up meanwhile gets nothing, but the commands did run.
            if let Some(client) = self.clients.iter_mut().find(|c| c.id == id) {
                client.unsent.extend_from_slice(&(reply.len() as u32).to_le_bytes());
                client.unsent.extend_from_slice(reply.as_bytes());
            }
        }
        self.clients.iter_mut().for_each(Client::send);
        self.clients.retain(|c| !c.gone);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // A game that was opened here while this one closed keeps its own.
        if self.listener.is_at(&self.path) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Client {
    fn receive(&mut self) {
        let mut buffer = [0u8; 4096];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => self.gone = self.unsent.is_empty(),
                Ok(n) => {
                    self.received.extend_from_slice(&buffer[..n]);
                    if self.received.len() <= MOST_BYTES + 4 {
                        continue;
                    }
                    self.gone = true;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => self.gone = true,
            }
            return;
        }
    }

    /// Until the secret has arrived whole, nothing else is read. A wrong one ends the call.
    fn trust(&mut self, secret: &[u8]) -> bool {
        if !self.is_trusted {
            let said = &self.received[..self.received.len().min(secret.len())];
            if said != &secret[..said.len()] {
                self.gone = true;
            } else if said.len() == secret.len() {
                self.received.drain(..secret.len());
                self.is_trusted = true;
            }
        }
        self.is_trusted
    }

    fn message(&mut self) -> Option<String> {
        let head = self.received.get(..4)?;
        let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if length > MOST_BYTES {
            self.gone = true;
            return None;
        }
        let body = String::from_utf8_lossy(self.received.get(4..4 + length)?).to_string();
        self.received.drain(..4 + length);
        Some(body)
    }

    fn send(&mut self) {
        while !self.unsent.is_empty() {
            match self.stream.write(&self.unsent) {
                Ok(n) if n > 0 => drop(self.unsent.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                _ => {
                    self.gone = true;
                    return;
                }
            }
        }
    }
}

fn valid(who: &str, role: &str) -> bool {
    (1..=64).contains(&who.len()) && !who.chars().any(|c| c.is_whitespace() || c.is_control())
        && matches!(role, "builder" | "player")
}

/// Opens the way to a running game. Requests and answers are framed as described above.
pub fn connect(path: &str) -> Result<Stream> {
    socket::connect(path, CALL)
}

/// Longer than anything that a game does for one message.
const PATIENCE: Duration = Duration::from_secs(300);

/// Sends commands to a running game and waits for its answer.
pub fn ask(path: &str, who: &str, role: &str, commands: &str) -> Result<String> {
    ask_within(path, who, role, commands, PATIENCE)
}

/// The same, but a game that hangs is an error after some time.
pub fn ask_within(path: &str, who: &str, role: &str, commands: &str, time: Duration) -> Result<String> {
    if !valid(who, role) || commands.len() + who.len() + role.len() + 2 > MOST_BYTES {
        return Err("expected a short agent name, builder or player, and at most 1 MiB".into());
    }
    let mut stream = connect(path)?;
    stream.set_read_timeout(Some(time)).and_then(|_| stream.set_write_timeout(Some(time))).map_err(text)?;
    let message = format!("{who} {role}\n{commands}");
    stream.write_all(&(message.len() as u32).to_le_bytes()).map_err(text)?;
    stream.write_all(message.as_bytes()).map_err(text)?;
    let ended = |e: std::io::Error| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => format!("no answer for {} seconds: the game hangs", time.as_secs_f32()),
        _ => "the game ended before it answered".to_string(),
    };
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).map_err(ended)?;
    let size = u32::from_le_bytes(head) as usize;
    if size > MOST_BYTES {
        return Err("oversized live reply".into());
    }
    let mut reply = vec![0u8; size];
    stream.read_exact(&mut reply).map_err(ended)?;
    Ok(String::from_utf8_lossy(&reply).to_string())
}
