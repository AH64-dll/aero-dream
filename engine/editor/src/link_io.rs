//! Socket framing, pagination, image thumbnail decoding, and binary discovery helpers.

use crate::model::parse::split_more;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MOST_BYTES: usize = 1 << 20;
const MAX_IMG_BYTES: usize = 64 * 1024 * 1024;

/// Framed request matching `aero_live::ask` with socket timeouts so a hung game can't freeze us.
pub fn ask_timeout(path: &str, who: &str, role: &str, commands: &str, timeout_ms: u64) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|_| format!("no game at {path}"))?;
    let dur = Some(Duration::from_millis(timeout_ms));
    let _ = stream.set_read_timeout(dur);
    let _ = stream.set_write_timeout(dur);
    let msg = format!("{who} {role}\n{commands}");
    if msg.len() > MOST_BYTES {
        return Err("command exceeds 1 MiB".into());
    }
    stream.write_all(&(msg.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(msg.as_bytes()).map_err(|e| e.to_string())?;
    let mut head = [0u8; 4];
    read_exact_retry(&mut stream, &mut head).map_err(|e| e.to_string())?;
    let size = u32::from_le_bytes(head) as usize;
    if size > MOST_BYTES {
        return Err("oversized live reply".into());
    }
    let mut buf = vec![0u8; size];
    read_exact_retry(&mut stream, &mut buf).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn read_exact_retry(stream: &mut UnixStream, mut out: &mut [u8]) -> std::io::Result<()> {
    while !out.is_empty() {
        match stream.read(out) {
            Ok(0) => return Err(std::io::Error::new(ErrorKind::UnexpectedEof, "game closed link")),
            Ok(n) => out = &mut out[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn ask_paged(path: &str, cmd: &str, timeout_ms: u64, max_pages: usize) -> Result<String, String> {
    let mut raw = ask_timeout(path, "editor", "builder", cmd, timeout_ms)?;
    let mut out = String::new();
    for _ in 0..max_pages {
        let (chunk, more) = split_more(&raw);
        out.push_str(chunk);
        out.push('\n');
        if !more { break; }
        raw = ask_timeout(path, "editor", "builder", "more", timeout_ms)?;
    }
    Ok(out)
}

pub fn decode_thumb(path: &str, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    let (w, h, rgba) = match ext.as_str() {
        "png" => {
            let img = aero_codec::decode_png(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "jpg" | "jpeg" => {
            let img = aero_codec::decode_jpeg(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "tga" => {
            let img = aero_codec::decode_tga(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "hdr" => {
            let img = aero_codec::decode_hdr(&bytes, MAX_IMG_BYTES).ok()?;
            let mut px = Vec::with_capacity((img.width * img.height * 4) as usize);
            for rgb in img.pixels.chunks_exact(3) {
                for c in rgb {
                    let tm = (c / (1.0 + c)).clamp(0.0, 1.0).powf(1.0 / 2.2);
                    px.push((tm * 255.0) as u8);
                }
                px.push(255);
            }
            (img.width, img.height, px)
        }
        _ => return None,
    };
    Some(downsample(w, h, &rgba, max_dim))
}

fn downsample(w: u32, h: u32, src: &[u8], max_dim: u32) -> (u32, u32, Vec<u8>) {
    if w <= max_dim && h <= max_dim {
        return (w, h, src.to_vec());
    }
    let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            let si = ((sy * w + sx) * 4) as usize;
            let di = ((y * nw + x) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (nw, nh, dst)
}

pub fn locate_aero_run() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["aero-run", "../../release/aero-run", "../release/aero-run"] {
                let near = dir.join(rel);
                if near.is_file() { return Some(near); }
            }
        }
    }
    for rel in [
        "target/core/release/aero-run",
        "target/core/debug/aero-run",
        "../target/core/release/aero-run",
        "../target/core/debug/aero-run",
        "target/release/aero-run",
        "target/debug/aero-run",
    ] {
        let p = PathBuf::from(rel);
        if p.is_file() { return Some(p); }
    }
    None
}

pub fn locate_shaders(folder: &Path) -> Option<PathBuf> {
    for p in [
        folder.join("shaders"),
        folder.join("../shaders"),
        folder.join("../../shaders"),
        PathBuf::from("shaders"),
        PathBuf::from("../shaders"),
    ] {
        if p.is_dir() { return Some(p); }
    }
    None
}
