//! A port of this machine. Every program and user here can reach it, so the file in the game's folder holds a
//! secret next to the address, and a client has to send that before anything else.
use crate::Result;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

pub type Stream = TcpStream;

pub struct Listener {
    listener: TcpListener,
    secret: Vec<u8>,
}

const SECRET: usize = 32;

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: *const u8, out: *mut u8, size: u32, flags: u32) -> i32;
}

/// Letters, so that it fits into the file's one line.
fn secret() -> Result<String> {
    const FROM_THE_SYSTEM: u32 = 2;
    let mut bytes = [0u8; SECRET / 2];
    let failed = unsafe { BCryptGenRandom(std::ptr::null(), bytes.as_mut_ptr(), bytes.len() as u32, FROM_THE_SYSTEM) };
    if failed != 0 {
        return Err("the system gives no random numbers".into());
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Listener {
    /// The file of a crashed game is replaced. Any other file isn't ours.
    pub fn open(path: &str) -> Result<Self> {
        match std::fs::read(path) {
            Ok(old) if !old.is_empty() && std::str::from_utf8(&old).ok().and_then(parse).is_none() => {
                return Err(format!("{path} is not a game's address"));
            }
            _ => {}
        }
        let failed = |e: std::io::Error| format!("{path}: {e}");
        let listener = TcpListener::bind("127.0.0.1:0").map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let (address, secret) = (listener.local_addr().map_err(failed)?, secret()?);
        // A client never sees half an address.
        let part = format!("{path}.part");
        std::fs::write(&part, format!("{address} {secret}")).map_err(failed)?;
        std::fs::rename(&part, path).map_err(failed)?;
        Ok(Self { listener, secret: secret.into_bytes() })
    }

    pub fn accept(&self) -> Option<Stream> {
        let (stream, _) = self.listener.accept().ok()?;
        // Answers are short and awaited.
        let _ = stream.set_nodelay(true);
        Some(stream)
    }

    /// Whether the file there is still this one's. No other game has its secret.
    pub fn is_at(&self, path: &str) -> bool {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        parse(&text).is_some_and(|(_, secret)| secret.as_bytes() == self.secret)
    }

    pub fn secret(&self) -> &[u8] {
        &self.secret
    }
}

fn parse(text: &str) -> Option<(SocketAddr, &str)> {
    let (address, secret) = text.trim().split_once(' ')?;
    let address: SocketAddr = address.parse().ok()?;
    (address.ip().is_loopback() && secret.len() == SECRET).then_some((address, secret))
}

/// Until somebody may have called. Here that is a short sleep.
pub fn rest<'a>(_listener: &Listener, _streams: impl Iterator<Item = (&'a Stream, bool)>, longest: Duration) {
    std::thread::sleep(longest.min(Duration::from_millis(5)));
}

/// Windows tries a closed port again for two seconds. A game on this machine answers at once.
pub fn connect(path: &str, patience: Duration) -> Result<Stream> {
    let none = || format!("no game is running at {path}");
    let text = std::fs::read_to_string(path).map_err(|_| none())?;
    let (address, secret) = parse(&text).ok_or_else(none)?;
    let mut stream = TcpStream::connect_timeout(&address, patience).map_err(|_| none())?;
    let _ = stream.set_nodelay(true);
    stream.write_all(secret.as_bytes()).map_err(|_| none())?;
    Ok(stream)
}
