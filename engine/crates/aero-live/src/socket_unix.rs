//! A Unix socket in the game's folder, which only this user can open.
use crate::Result;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub type Stream = UnixStream;

pub struct Listener {
    listener: UnixListener,
    /// Which file it is, since another game may put its own there.
    file: Option<(u64, u64)>,
}

fn file_at(path: &str) -> Option<(u64, u64)> {
    std::fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

impl Listener {
    /// A socket that a crashed game left behind is replaced.
    pub fn open(path: &str) -> Result<Self> {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if !meta.file_type().is_socket() {
                return Err(format!("{path} is not a socket"));
            }
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        let listener = short(path, |p| UnixListener::bind(p)).map_err(|e| format!("{path}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        Ok(Self { listener, file: file_at(path) })
    }

    pub fn accept(&self) -> Option<Stream> {
        self.listener.accept().ok().map(|(stream, _)| stream)
    }

    /// Whether the file there is still this one's.
    pub fn is_at(&self, path: &str) -> bool {
        self.file.is_some() && file_at(path) == self.file
    }

    /// What a client has to say first. The file's permissions are enough here.
    pub fn secret(&self) -> &[u8] {
        &[]
    }
}

#[repr(C)]
struct Poll {
    file: i32,
    wanted: i16,
    got: i16,
}

unsafe extern "C" {
    fn poll(files: *mut Poll, count: u64, ms: i32) -> i32;
}

/// Until somebody calls, says something or can be told something, but not longer than this.
pub fn rest<'a>(listener: &Listener, streams: impl Iterator<Item = (&'a Stream, bool)>, longest: Duration) {
    use std::os::fd::AsRawFd;
    const IN: i16 = 1;
    const OUT: i16 = 4;
    let mut all = vec![Poll { file: listener.listener.as_raw_fd(), wanted: IN, got: 0 }];
    all.extend(streams.map(|(s, has_more)| Poll { file: s.as_raw_fd(), wanted: if has_more { IN | OUT } else { IN }, got: 0 }));
    // Sound: the list is ours, and the count is its length.
    unsafe { poll(all.as_mut_ptr(), all.len() as u64, longest.as_millis() as i32) };
}

pub fn connect(path: &str, _patience: Duration) -> Result<Stream> {
    short(path, |p| UnixStream::connect(p)).map_err(|_| format!("no game is running at {path}"))
}

/// Sockets allow only about 100 letters in a path. A longer one goes through its open folder.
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
