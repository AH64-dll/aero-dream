//! Concise single-line agent import reports for every asset kind.
use crate::types::{
    AudioAsset, FontAsset, LevelAsset, LoadedAsset, ModelAsset, ProcMaterialAsset, TextureAsset,
};

fn fmt_commas(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Builds a concise report like:
/// `robot.glb: 12 parts, 48,200 triangles, 3 clips (idle walk run), 41 bones, 2 textures missing: skin.png`
pub fn format_report(name: &str, asset: &LoadedAsset) -> String {
    match asset {
        LoadedAsset::Model(m) => format_model_report(name, m),
        LoadedAsset::Texture(t) => format_texture_report(name, t),
        LoadedAsset::Audio(a) => format_audio_report(name, a),
        LoadedAsset::Font(f) => format_font_report(name, f),
        LoadedAsset::ProcMaterial(p) => format_proc_report(name, p),
        LoadedAsset::Json { bytes, .. } => format!("{name}: json, {} bytes", fmt_commas(*bytes)),
        LoadedAsset::Level(l) => format_level_report(name, l),
        LoadedAsset::StandIn { kind, .. } => format!("{name}: stand-in ({kind})"),
    }
}

fn format_model_report(name: &str, m: &ModelAsset) -> String {
    let mut bits = Vec::new();
    let parts = m.cooked.part_count();
    bits.push(format!("{parts} {}", if parts == 1 { "part" } else { "parts" }));
    bits.push(format!("{} triangles", fmt_commas(m.triangles)));
    let clips: Vec<&str> = m.cooked.clips().iter().map(|c| m.cooked.string(c.name)).collect();
    if !clips.is_empty() {
        let shown: Vec<&str> = clips
            .iter()
            .take(6)
            .map(|&s| if s.is_empty() { "unnamed" } else { s })
            .collect();
        let suffix = if clips.len() > 6 { " ..." } else { "" };
        bits.push(format!(
            "{} {} ({}{suffix})",
            clips.len(),
            if clips.len() == 1 { "clip" } else { "clips" },
            shown.join(" ")
        ));
    }
    if m.bone_count > 0 {
        bits.push(format!("{} {}", m.bone_count, if m.bone_count == 1 { "bone" } else { "bones" }));
    }
    if !m.missing_textures.is_empty() {
        let n = m.missing_textures.len();
        let shown: Vec<&str> = m.missing_textures.iter().take(4).map(String::as_str).collect();
        let suffix = if n > 4 { " ..." } else { "" };
        bits.push(format!(
            "{n} {} missing: {}{suffix}",
            if n == 1 { "texture" } else { "textures" },
            shown.join(", ")
        ));
    }
    format!("{name}: {}", bits.join(", "))
}

fn format_texture_report(name: &str, t: &TextureAsset) -> String {
    let fmt = match t.format {
        Some(aero_codec::BcFormat::Bc1) => "BC1",
        Some(aero_codec::BcFormat::Bc3) => "BC3",
        Some(aero_codec::BcFormat::Bc4) => "BC4",
        Some(aero_codec::BcFormat::Bc5) => "BC5",
        Some(aero_codec::BcFormat::Bc7) => "BC7",
        None => "RGBA8",
    };
    let space = if t.srgb { " sRGB" } else { "" };
    format!(
        "{name}: {}x{}, {fmt}{space}, {} mips, {} bytes",
        t.width,
        t.height,
        t.mips.len(),
        fmt_commas(t.byte_size())
    )
}

fn format_audio_report(name: &str, a: &AudioAsset) -> String {
    let b = &a.buffer;
    let frames = b.samples.len() / (b.channels.max(1) as usize);
    let secs = frames as f32 / b.sample_rate.max(1) as f32;
    format!(
        "{name}: {} Hz, {} ch, {:.2}s, {} bytes cached",
        b.sample_rate,
        b.channels,
        secs,
        fmt_commas(a.compressed_len)
    )
}

fn format_font_report(name: &str, f: &FontAsset) -> String {
    format!(
        "{name}: font {} bytes, SDF atlas {}x{}",
        fmt_commas(f.bytes.len()),
        f.atlas_w,
        f.atlas_h
    )
}

fn format_proc_report(name: &str, p: &ProcMaterialAsset) -> String {
    format!(
        "{name}: proc {}x{} (albedo BC7, normal BC5, roughness BC4, height BC4)",
        p.width, p.height
    )
}

fn format_level_report(name: &str, l: &LevelAsset) -> String {
    format!("{name}: level '{}', {} entities", l.name, l.entities.len())
}
