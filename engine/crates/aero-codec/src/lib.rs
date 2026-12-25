//! Pure-Rust codecs for assets: hashing, compression, JSON, images, audio, and block textures.
//!
//! Example:
//! ```
//! let packed = aero_codec::lz_compress(b"hello hello hello hello");
//! let raw = aero_codec::lz_decompress(&packed, 1024).unwrap();
//! assert_eq!(raw, b"hello hello hello hello");
//! ```
pub mod bc;
pub mod bc7;
mod bc7_common;
pub mod bc7_dec;
mod bc7_tables;
pub mod bc_dec;
pub mod dds;
pub mod deflate;
mod deflate_huff;
pub mod error;
pub mod hash;
pub mod hdr;
pub mod image;
pub mod inflate;
mod inflate_huff;
pub mod jpeg;
mod jpeg_huff;
mod jpeg_scan;
pub mod json;
pub mod ktx2;
pub mod lz;
pub mod mip;
pub mod ogg;
pub mod png;
mod png_filter;
pub mod tga;
mod vorbis_bits;
mod vorbis_decode;
mod vorbis_setup;
pub mod wav;
pub mod zlib_gzip;
#[cfg(test)]
mod tests_bc_ogg;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_media;

pub use bc::{encode_bc1, encode_bc3, encode_bc4, encode_bc5, BcFormat};
pub use bc7::encode_bc7;
pub use bc7_dec::decode_bc7;
pub use bc_dec::{decode_bc1, decode_bc3, decode_bc4, decode_bc5};
pub use dds::{decode_dds, CompressedTexture};
pub use deflate::deflate_compress;
pub use error::{CodecError, ErrorKind, Result};
pub use hash::{
    adler32, adler32_update, crc32, crc32_update, hash64, hash64_seeded, sha256, Crc32, Sha256,
};
pub use hdr::decode_hdr;
pub use image::{AudioBuffer, HdrImage, RgbaImage};
pub use inflate::{deflate_decompress, deflate_decompress_prefix};
pub use jpeg::decode_jpeg;
pub use json::{parse_json, write_json, JsonValue};
pub use ktx2::decode_ktx2;
pub use lz::{lz_compress, lz_decompress, lz_decompress_unchecked};
pub use mip::{
    alpha_coverage, generate_cutout_mip_chain, generate_mip_chain, generate_normal_and_orm_mips,
    pack_orm, MipKind,
};
pub use ogg::{decode_ogg_vorbis, OggVorbisStream};
pub use png::{decode_png, decode_png_raw, encode_png, encode_png_rgba8, PngColor, PngImage};
pub use tga::decode_tga;
pub use wav::{decode_wav, encode_wav, WavFormat};
pub use zlib_gzip::{gzip_compress, gzip_decompress, zlib_compress, zlib_decompress};
