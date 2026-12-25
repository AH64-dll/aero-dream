//! Single-pipeline `aero-gpu` backend for `aero-draw`.
use crate::shaders::{DRAW_FRAG_GLSL, DRAW_VERT_GLSL};
use crate::{Batch, DrawItem};
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory, Pass, Pipeline, RasterDesc, Result, Shader, Stage, Target};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage};

const AERO_GLSL: &str = include_str!("../../../shaders/aero.glsl");

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    items: u64,
    inv_viewport: [f32; 2],
    depth_tex: u32,
    pad: u32,
}

/// GPU 2D renderer owning exactly one graphics pipeline, a 1x1 white texture, and a growable buffer.
pub struct Draw2d {
    pipeline: Pipeline,
    target_format: Format,
    pub white: Image,
    items_buf: Buffer,
    capacity: usize,
}

impl Draw2d {
    /// Compile the single bindless 2D shader pipeline using `aero-shader`.
    pub fn new(gpu: &mut Gpu, target_format: Format) -> Result<Self> {
        let inc = |path: &str, _from: &str, _sys: bool| -> std::result::Result<String, String> {
            if path == "aero.glsl" { Ok(AERO_GLSL.into()) } else { Err(format!("missing include {path}")) }
        };
        let opts = ShOpts::default();
        let vs = compile(DRAW_VERT_GLSL, "draw2d.vert", ShStage::Vertex, &opts, Some(&inc))
            .map_err(|e| format!("draw2d.vert:\n{e}"))?;
        let fs = compile(DRAW_FRAG_GLSL, "draw2d.frag", ShStage::Fragment, &opts, Some(&inc))
            .map_err(|e| format!("draw2d.frag:\n{e}"))?;
        aero_shader::validate(&vs.spirv).map_err(|e| e.join("\n"))?;
        aero_shader::validate(&fs.spirv).map_err(|e| e.join("\n"))?;
        let shaders = [Shader { stage: Stage::Vertex, code: &vs.spirv }, Shader { stage: Stage::Fragment, code: &fs.spirv }];
        let pipeline = gpu.raster(&RasterDesc {
            shaders: &shaders,
            colors: &[target_format],
            blend: true,
            ..Default::default()
        })?;
        let white = gpu.image(&ImageDesc { width: 1, height: 1, format: Format::Rgba8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&white, 0, 0, &[255, 255, 255, 255]))?;
        let capacity = 4096usize;
        let items_buf = gpu.buffer((capacity * std::mem::size_of::<DrawItem>()) as u64, Memory::Upload)?;
        Ok(Self { pipeline, target_format, white, items_buf, capacity })
    }

    /// Create an R8 texture from raw bytes (for SDF or coverage font atlases).
    pub fn upload_r8(&mut self, gpu: &mut Gpu, width: u32, height: u32, bytes: &[u8]) -> Result<Image> {
        let img = gpu.image(&ImageDesc { width, height, format: Format::R8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&img, 0, 0, bytes))?;
        Ok(img)
    }

    /// Create an RGBA8 sRGB texture from raw bytes.
    pub fn upload_rgba8_srgb(&mut self, gpu: &mut Gpu, width: u32, height: u32, bytes: &[u8]) -> Result<Image> {
        let img = gpu.image(&ImageDesc { width, height, format: Format::Rgba8Srgb, ..Default::default() })?;
        gpu.now(|c| c.write_image(&img, 0, 0, bytes))?;
        Ok(img)
    }

    /// Upload `items` into the persistent upload buffer, growing it when needed.
    pub fn upload_items(&mut self, gpu: &mut Gpu, items: &[DrawItem]) -> Result<u64> {
        if items.is_empty() {
            return Ok(self.items_buf.address);
        }
        if items.len() > self.capacity {
            let next = items.len().next_power_of_two();
            let buf = gpu.buffer((next * std::mem::size_of::<DrawItem>()) as u64, Memory::Upload)?;
            gpu.destroy_buffer(&self.items_buf);
            self.items_buf = buf;
            self.capacity = next;
        }
        self.items_buf.write(0, items);
        Ok(self.items_buf.address)
    }

    /// Record a single pass drawing the entire `batch` onto `target` with optional depth occlusion.
    pub fn record(
        &self,
        cmd: &mut Commands,
        target: &Image,
        clear: Option<[f32; 4]>,
        depth_image: Option<&Image>,
        items_addr: u64,
        count: u32,
    ) {
        let sz = target.size();
        let tgt = match clear {
            Some(c) => Target::clear(target, c),
            None => Target::keep(target),
        };
        let push = Push {
            items: items_addr,
            inv_viewport: [1.0 / sz[0].max(1) as f32, 1.0 / sz[1].max(1) as f32],
            depth_tex: depth_image.map_or(0, |d| d.texture),
            pad: 0,
        };
        cmd.begin(&Pass { colors: &[tgt], ..Default::default() });
        if count > 0 {
            cmd.draw(&self.pipeline, &push, 6, count);
        }
        cmd.end();
    }

    /// Convenience: upload `batch` and render it in one pass onto `target`.
    pub fn draw_into(
        &mut self,
        gpu: &mut Gpu,
        target: &Image,
        clear: Option<[f32; 4]>,
        depth_image: Option<&Image>,
        batch: &Batch,
    ) -> Result<()> {
        let addr = self.upload_items(gpu, &batch.items)?;
        let count = batch.items.len() as u32;
        gpu.now(|cmd| {
            self.record(cmd, target, clear, depth_image, addr, count);
            Ok(())
        })
    }

    pub fn format(&self) -> Format {
        self.target_format
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.white);
        gpu.destroy_buffer(&self.items_buf);
        gpu.destroy_pipeline(self.pipeline);
    }
}
