//! The socket. Only for this machine, only for this user, and only in development.
//!
//! A message is its length as 4 little-endian bytes, then text. A request is `NAME ROLE`, a line end and commands.
use crate::desk::{Desk, Role};
use crate::{Engine, Result};
use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::path::Path;
#[cfg(windows)]
use std::net::{TcpListener, TcpStream};

#[cfg(unix)]
type Listener = UnixListener;
#[cfg(windows)]
type Listener = TcpListener;
#[cfg(unix)]
type Stream = UnixStream;
#[cfg(windows)]
type Stream = TcpStream;

struct Client {
    id: u64,
    stream: Stream,
    received: Vec<u8>,
    unsent: Vec<u8>,
    gone: bool,
}

pub struct Server {
    path: String,
    listener: Listener,
    clients: Vec<Client>,
    next: u64,
    pub desk: Desk,
}

const MOST_BYTES: usize = 1 << 20;
const MOST_CLIENTS: usize = 32;

fn text(e: std::io::Error) -> String {
    e.to_string()
}

impl Server {
    /// A socket that a crashed game left behind is replaced. One that still answers isn't.
    #[cfg(unix)]
    pub fn open(path: &str) -> Result<Server> {
        if short(path, |p| UnixStream::connect(p)).is_ok() {
            return Err(format!("another game already answers at {path}"));
        }
        use std::os::unix::fs::FileTypeExt;
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if !meta.file_type().is_socket() {
                return Err(format!("{path} is not a socket"));
            }
            std::fs::remove_file(path).map_err(text)?;
        }
        let listener = short(path, |p| UnixListener::bind(p)).map_err(|e| format!("{path}: {e}"))?;
        listener.set_nonblocking(true).map_err(text)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(text)?;
        Ok(Server { path: path.into(), listener, clients: Vec::new(), next: 1, desk: Desk::new() })
    }

    /// A socket that a crashed game left behind is replaced. One that still answers isn't.
    #[cfg(windows)]
    pub fn open(path: &str) -> Result<Server> {
        if let Ok(addr) = std::fs::read_to_string(path) {
            if TcpStream::connect(addr.trim()).is_ok() {
                return Err(format!("another game already answers at {path}"));
            }
            let _ = std::fs::remove_file(path);
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("{path}: {e}"))?;
        listener.set_nonblocking(true).map_err(text)?;
        let addr = listener.local_addr().map_err(text)?;
        std::fs::write(path, addr.to_string()).map_err(|e| format!("{path}: {e}"))?;
        Ok(Server { path: path.into(), listener, clients: Vec::new(), next: 1, desk: Desk::new() })
    }

    /// Once per frame. It never waits.
    pub fn work(&mut self, engine: &mut dyn Engine) {
        while let Ok((stream, _)) = self.listener.accept() {
            if self.clients.len() >= MOST_CLIENTS || stream.set_nonblocking(true).is_err() {
                continue;
            }
            self.clients.push(Client { id: self.next, stream, received: Vec::new(), unsent: Vec::new(), gone: false });
            self.next += 1;
        }
        for client in &mut self.clients {
            client.receive();
            while let Some(message) = client.message() {
                let (head, commands) = message.split_once('\n').unwrap_or((&message, ""));
                let (who, role) = head.split_once(' ').unwrap_or((head, ""));
                if !valid(who, role) {
                    client.gone = true;
                    break;
                }
                let role = if role == "player" { Role::Player } else { Role::Builder };
                self.desk.take(client.id, who, role, commands);
            }
        }
        for (id, reply) in self.desk.work(engine) {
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
        let _ = std::fs::remove_file(&self.path);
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

/// Sockets allow only about 100 letters in a path. A longer one goes through its open folder.
#[cfg(unix)]
fn short<T>(path: &str, work: impl FnOnce(&Path) -> std::io::Result<T>) -> std::io::Result<T> {
    use std::os::fd::AsRawFd;
    let path = Path::new(path);
    if path.as_os_str().len() < 100 {
        return work(path);
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return work(path) };
    let folder = std::fs::File::open(folder)?;
    work(&Path::new(&format!("/proc/self/fd/{}", folder.as_raw_fd())).join(name))
}

#[cfg(unix)]
fn connect(path: &str) -> Result<Stream> {
    short(path, |p| UnixStream::connect(p)).map_err(|_| format!("no game is running at {path}"))
}

#[cfg(windows)]
fn connect(path: &str) -> Result<Stream> {
    let addr = std::fs::read_to_string(path).map_err(|_| format!("no game is running at {path}"))?;
    TcpStream::connect(addr.trim()).map_err(|_| format!("no game is running at {path}"))
}

/// Sends commands to a running game and waits for its answer.
pub fn ask(path: &str, who: &str, role: &str, commands: &str) -> Result<String> {
    if !valid(who, role) || commands.len() + who.len() + role.len() + 2 > MOST_BYTES {
        return Err("expected a short agent name, builder or player, and at most 1 MiB".into());
    }
    let mut stream = connect(path)?;
    let message = format!("{who} {role}\n{commands}");
    stream.write_all(&(message.len() as u32).to_le_bytes()).map_err(text)?;
    stream.write_all(message.as_bytes()).map_err(text)?;
    let ended = |_| "the game ended before it answered".to_string();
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
