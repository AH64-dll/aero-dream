//! What a frame tells the GPU to do.
use crate::resources::PUSH_BYTES;
use crate::vk::{self, DeviceTable};
use crate::{Buffer, Gpu, Image, Pipeline, Result, Slice, Swapchain};
use std::ffi::c_void;
use std::ptr::null;

/// An image to draw into.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Target<'a> {
    pub image: &'a Image,
    /// Fills it first. For depth, only the first number counts, and 0 is far away.
    pub clear: Option<[u32; 4]>,
}

impl<'a> Target<'a> {
    pub fn keep(image: &'a Image) -> Self {
        Self { image, clear: None }
    }
    pub fn clear(image: &'a Image, color: [f32; 4]) -> Self {
        Self { image, clear: Some([color[0].to_bits(), color[1].to_bits(), color[2].to_bits(), color[3].to_bits()]) }
    }
    /// For images that hold whole numbers.
    pub fn clear_whole(image: &'a Image, value: [u32; 4]) -> Self {
        Self { image, clear: Some(value) }
    }
}

/// Where the triangles go.
#[derive(Clone, Copy, Default)]
pub struct Pass<'a> {
    pub colors: &'a [Target<'a>],
    pub depth: Option<Target<'a>>,
    /// Compare with the depth image but don't change it.
    pub depth_read_only: bool,
    /// The part to draw in: x, y, width, height. All of it if this is `None`.
    pub area: Option<[u32; 4]>,
    /// Pushes depth away from the light, for shadow maps: a constant and a part by slope.
    pub bias: [f32; 2],
}

/// The frame being recorded. Dropping it without `submit` or `present` sends it too.
pub struct Commands<'a> {
    pub gpu: &'a mut Gpu,
    pub(crate) list: *mut c_void,
    sent: bool,
}

impl<'a> Commands<'a> {
    /// Who made some data, or who needs it. Join several with `|`.
    pub const COMPUTE: u64 = vk::PIPELINE_STAGE_2_COMPUTE_SHADER_BIT;
    pub const COPY: u64 = vk::PIPELINE_STAGE_2_ALL_TRANSFER_BIT;
    /// Everything about drawing: its shaders, colour and depth.
    pub const RASTER: u64 = vk::PIPELINE_STAGE_2_ALL_GRAPHICS_BIT;
    /// Arguments of indirect commands.
    pub const INDIRECT: u64 = vk::PIPELINE_STAGE_2_DRAW_INDIRECT_BIT;
    pub const ALL: u64 = vk::PIPELINE_STAGE_2_ALL_COMMANDS_BIT;

    pub(crate) fn new(gpu: &'a mut Gpu) -> Self {
        let list = gpu.frames.slots[gpu.frames.current].commands;
        let current = gpu.frames.current;
        gpu.frames.slots[current].queries.first(&gpu.dt, list);
        let (set, layout) = (gpu.bindless.set, gpu.bindless.pipeline_layout);
        for point in [vk::PIPELINE_BIND_POINT_COMPUTE, vk::PIPELINE_BIND_POINT_GRAPHICS] {
            (gpu.dt.cmd_bind_descriptor_sets)(list, point, layout, 0, 1, &set, 0, null());
        }
        Self { gpu, list, sent: false }
    }

    fn dt(&self) -> &DeviceTable {
        &self.gpu.dt
    }

    /// Gives new images their layout. Every command that may touch one comes through here.
    fn settle(&mut self) {
        if self.gpu.frames.fresh.is_empty() {
            return;
        }
        let fresh = std::mem::take(&mut self.gpu.frames.fresh);
        let barriers: Vec<vk::ImageMemoryBarrier2> = fresh
            .iter()
            .map(|i| layout_change(i.handle, i.range(), vk::IMAGE_LAYOUT_UNDEFINED, vk::IMAGE_LAYOUT_GENERAL))
            .collect();
        self.image_barriers(&barriers);
    }

    pub(crate) fn image_barriers(&self, barriers: &[vk::ImageMemoryBarrier2]) {
        let info = vk::DependencyInfo {
            image_memory_barrier_count: barriers.len() as u32,
            image_memory_barriers: barriers.as_ptr(),
            ..Default::default()
        };
        (self.dt().cmd_pipeline_barrier2)(self.list, &info);
    }

    /// Work in `to` waits for earlier work in `from` and sees what it wrote.
    pub fn barrier(&mut self, from: u64, to: u64) {
        let (read, write) = (vk::ACCESS_2_MEMORY_READ_BIT, vk::ACCESS_2_MEMORY_WRITE_BIT);
        // Without rays nothing is built for them, and their stage may not even be named.
        let to = if self.gpu.has_ray_query { to } else { to & !Self::RAYS };
        let one = vk::MemoryBarrier2 {
            src_stage_mask: from,
            src_access_mask: write,
            dst_stage_mask: to,
            dst_access_mask: read | write,
            ..Default::default()
        };
        let info = vk::DependencyInfo { memory_barrier_count: 1, memory_barriers: &one, ..Default::default() };
        (self.dt().cmd_pipeline_barrier2)(self.list, &info);
    }

    /// Copies values to memory that this frame's shaders can read, and gives the address.
    pub fn data<T: Copy>(&mut self, values: &[T]) -> Result<u64> {
        let slice = self.room((values.len() * std::mem::size_of::<T>()) as u64)?;
        slice.write(0, values);
        Ok(slice.address)
    }

    /// Room to write for this frame only.
    pub fn room(&mut self, bytes: u64) -> Result<Slice> {
        // Its size is what was asked for. Else `copy` would write what lies behind it over the target's next words.
        Ok(Slice { size: bytes, ..self.gpu.arena(bytes.max(16))? })
    }

    pub fn copy(&mut self, from: &Slice, to: &Buffer, at: u64) {
        assert!(at + from.size <= to.size, "a copy past the end of a GPU buffer");
        if from.size == 0 {
            return;
        }
        let region = vk::BufferCopy { src_offset: from.offset, dst_offset: at, size: from.size };
        (self.dt().cmd_copy_buffer)(self.list, from.buffer, to.handle, 1, &region);
    }

    /// Several pieces at once: where each is in `from`, where it goes, and its size. They must not overlap.
    pub fn copy_parts(&mut self, from: &Slice, to: &Buffer, parts: &[(u64, u64, u64)]) {
        let region = |&(a, b, size): &(u64, u64, u64)| {
            assert!(a + size <= from.size && b + size <= to.size, "a copy past the end of a GPU buffer");
            vk::BufferCopy { src_offset: from.offset + a, dst_offset: b, size }
        };
        let regions: Vec<_> = parts.iter().filter(|p| p.2 > 0).map(region).collect();
        if !regions.is_empty() {
            (self.dt().cmd_copy_buffer)(self.list, from.buffer, to.handle, regions.len() as u32, regions.as_ptr());
        }
    }

    pub fn copy_buffer(&mut self, from: &Buffer, to: &Buffer, size: u64) {
        let size = size.min(from.size).min(to.size);
        let region = vk::BufferCopy { src_offset: 0, dst_offset: 0, size };
        (self.dt().cmd_copy_buffer)(self.list, from.handle, to.handle, 1, &region);
    }

    /// Fills a buffer with one repeated word.
    pub fn fill(&mut self, buffer: &Buffer, value: u32) {
        (self.dt().cmd_fill_buffer)(self.list, buffer.handle, 0, vk::WHOLE_SIZE, value);
    }

    fn region(image: &Image, offset: u64, mip: u32, layer: u32) -> vk::BufferImageCopy {
        let d = &image.desc;
        vk::BufferImageCopy {
            buffer_offset: offset,
            image_subresource: vk::ImageSubresourceLayers {
                aspect_mask: d.format.aspect(),
                mip_level: mip,
                base_array_layer: layer,
                layer_count: 1,
            },
            image_extent: vk::Extent3D {
                width: (d.width >> mip).max(1),
                height: (d.height >> mip).max(1),
                depth: (d.depth >> mip).max(1),
            },
            ..Default::default()
        }
    }

    /// Fills one mip of one layer with tightly packed rows.
    pub fn write_image(&mut self, image: &Image, mip: u32, layer: u32, bytes: &[u8]) -> Result<()> {
        self.write_image_of(image, mip, layer, bytes)
    }

    /// The same from numbers that are more than a byte each.
    pub fn write_image_of<T: Copy>(&mut self, image: &Image, mip: u32, layer: u32, all: &[T]) -> Result<()> {
        let region = Self::region(image, 0, mip, layer);
        let e = region.image_extent;
        let needs = image.desc.format.level_bytes(e.width, e.height) * e.depth as u64;
        let bytes = (all.len() * std::mem::size_of::<T>()) as u64;
        if bytes != needs || mip >= image.desc.mips || layer >= image.desc.layers {
            return Err(format!("mip {mip} of layer {layer} needs {needs} bytes, not {bytes}"));
        }
        self.settle();
        let slice = self.room(needs)?;
        slice.write(0, all);
        let region = vk::BufferImageCopy { buffer_offset: slice.offset, ..region };
        (self.dt().cmd_copy_buffer_to_image)(self.list, slice.buffer, image.handle, vk::IMAGE_LAYOUT_GENERAL, 1, &region);
        Ok(())
    }

    /// Fills the upper left `size` pixels of an image with tightly packed rows that were written to `from`.
    pub fn copy_to_image(&mut self, from: &Slice, image: &Image, size: [u32; 2]) {
        let [w, h] = [size[0].min(image.desc.width), size[1].min(image.desc.height)];
        assert!(from.size >= image.desc.format.level_bytes(size[0], h), "fewer rows than the image needs");
        self.settle();
        let whole = Self::region(image, from.offset, 0, 0);
        let region = vk::BufferImageCopy { buffer_row_length: size[0], image_extent: vk::Extent3D { width: w, height: h, depth: 1 }, ..whole };
        (self.dt().cmd_copy_buffer_to_image)(self.list, from.buffer, image.handle, vk::IMAGE_LAYOUT_GENERAL, 1, &region);
    }

    /// Copies mip 0 of layer 0 to a buffer, tightly packed.
    pub fn read_image(&mut self, image: &Image, to: &Buffer) {
        self.settle();
        let region = Self::region(image, 0, 0, 0);
        (self.dt().cmd_copy_image_to_buffer)(self.list, image.handle, vk::IMAGE_LAYOUT_GENERAL, to.handle, 1, &region);
    }

    pub fn clear_image(&mut self, image: &Image, value: [f32; 4]) {
        self.settle();
        let (color, range) = (value.map(f32::to_bits), image.range());
        (self.dt().cmd_clear_color_image)(self.list, image.handle, vk::IMAGE_LAYOUT_GENERAL, &color, 1, &range);
    }

    fn ready<T: Copy>(&mut self, pipeline: &Pipeline, push: &T) {
        self.settle();
        let size = std::mem::size_of::<T>() as u32;
        assert!(size <= PUSH_BYTES && size % 4 == 0, "push constants take up to 128 bytes, in words");
        (self.dt().cmd_bind_pipeline)(self.list, pipeline.point, pipeline.handle);
        let (layout, at) = (self.gpu.bindless.pipeline_layout, push as *const T as *const c_void);
        (self.dt().cmd_push_constants)(self.list, layout, vk::SHADER_STAGE_ALL, 0, size, at as _);
    }

    pub fn dispatch<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, groups: [u32; 3]) {
        self.ready(pipeline, push);
        (self.dt().cmd_dispatch)(self.list, groups[0], groups[1], groups[2]);
    }

    /// Takes the three group counts from a buffer.
    pub fn dispatch_indirect<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, counts: &Buffer, at: u64) {
        self.ready(pipeline, push);
        (self.dt().cmd_dispatch_indirect)(self.list, counts.handle, at);
    }

    /// Everything drawn until `end` goes to these images. No dispatch, copy or barrier may come between.
    pub fn begin(&mut self, pass: &Pass) {
        self.settle();
        let attach = |t: &Target| vk::RenderingAttachmentInfo {
            image_view: t.image.target,
            image_layout: vk::IMAGE_LAYOUT_GENERAL,
            load_op: if t.clear.is_some() { vk::ATTACHMENT_LOAD_OP_CLEAR } else { vk::ATTACHMENT_LOAD_OP_LOAD },
            store_op: vk::ATTACHMENT_STORE_OP_STORE,
            clear_value: t.clear.unwrap_or([0; 4]),
            ..Default::default()
        };
        let colors: Vec<vk::RenderingAttachmentInfo> = pass.colors.iter().map(attach).collect();
        let depth = pass.depth.as_ref().map(attach);
        let size = pass.colors.first().or(pass.depth.as_ref()).map_or([1, 1], |t| t.image.size());
        let [x, y, w, h] = pass.area.unwrap_or([0, 0, size[0], size[1]]);
        let area = vk::Rect2D {
            offset: vk::Offset2D { x: x as i32, y: y as i32 },
            extent: vk::Extent2D { width: w, height: h },
        };
        let info = vk::RenderingInfo {
            render_area: area,
            layer_count: 1,
            color_attachment_count: colors.len() as u32,
            color_attachments: colors.as_ptr(),
            depth_attachment: depth.as_ref().map_or(null(), |d| d as *const _),
            ..Default::default()
        };
        let (dt, list) = (self.dt(), self.list);
        (dt.cmd_begin_rendering)(list, &info);
        let port = vk::Viewport { x: x as f32, y: y as f32, width: w as f32, height: h as f32, min_depth: 0.0, max_depth: 1.0 };
        (dt.cmd_set_viewport)(list, 0, 1, &port);
        (dt.cmd_set_scissor)(list, 0, 1, &area);
        (dt.cmd_set_depth_test_enable)(list, pass.depth.is_some() as u32);
        (dt.cmd_set_depth_write_enable)(list, (pass.depth.is_some() && !pass.depth_read_only) as u32);
        (dt.cmd_set_depth_compare_op)(list, vk::COMPARE_OP_GREATER_OR_EQUAL);
        (dt.cmd_set_depth_bias)(list, pass.bias[0], 0.0, pass.bias[1]);
    }

    pub fn scissor(&mut self, x: i32, y: i32, width: u32, height: u32) {
        let area = vk::Rect2D { offset: vk::Offset2D { x, y }, extent: vk::Extent2D { width, height } };
        (self.dt().cmd_set_scissor)(self.list, 0, 1, &area);
    }

    pub fn end(&mut self) {
        (self.dt().cmd_end_rendering)(self.list);
    }

    pub fn draw<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, vertices: u32, instances: u32) {
        self.ready(pipeline, push);
        (self.dt().cmd_draw)(self.list, vertices, instances, 0, 0);
    }

    /// Triangles whose corners are 32-bit numbers in `corners`: `count` of them from the one with the number `first` on.
    pub fn draw_indexed<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, corners: &Slice, first: u32, count: u32) {
        assert!((first as u64 + count as u64) * 4 <= corners.size, "corners past the end of a GPU buffer");
        self.ready(pipeline, push);
        (self.dt().cmd_bind_index_buffer)(self.list, corners.buffer, corners.offset, vk::INDEX_TYPE_UINT32);
        (self.dt().cmd_draw_indexed)(self.list, count, 1, first, 0, 0);
    }

    pub fn draw_indirect<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, arguments: &Buffer, at: u64, count: u32) {
        self.ready(pipeline, push);
        (self.dt().cmd_draw_indirect)(self.list, arguments.handle, at, count, 16);
    }

    pub fn draw_mesh<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, groups: [u32; 3]) {
        self.ready(pipeline, push);
        (self.dt().cmd_draw_mesh_tasks_ext)(self.list, groups[0], groups[1], groups[2]);
    }

    pub fn draw_mesh_indirect<T: Copy>(&mut self, pipeline: &Pipeline, push: &T, arguments: &Buffer, at: u64) {
        self.ready(pipeline, push);
        (self.dt().cmd_draw_mesh_tasks_indirect_ext)(self.list, arguments.handle, at, 1, 12);
    }

    /// Measures what `work` records. See `Gpu::timings`.
    pub fn zone<T>(&mut self, name: &'static str, work: impl FnOnce(&mut Self) -> T) -> T {
        let (current, list) = (self.gpu.frames.current, self.list);
        let gpu = &mut *self.gpu;
        let zone = gpu.frames.slots[current].queries.open(&gpu.dt, list, name);
        let out = work(self);
        self.gpu.frames.slots[current].queries.close(&self.gpu.dt, list, zone);
        out
    }

    fn close(&mut self) {
        self.settle();
        // What it wrote for the CPU has to get there.
        self.barrier(Self::ALL, vk::PIPELINE_STAGE_2_HOST_BIT);
        self.sent = true;
        self.gpu.frames.slots[self.gpu.frames.current].queries.last(&self.gpu.dt, self.list);
    }

    pub fn submit(mut self) -> Result<()> {
        self.close();
        self.gpu.finish(None)
    }

    /// Stretches an image over the window and shows it. If the window has just changed, shows nothing.
    pub fn present(mut self, image: &Image, screen: &mut Swapchain) -> Result<()> {
        self.settle();
        if let Some((target, size)) = screen.acquire(self.gpu)? {
            let range = vk::ImageSubresourceRange { aspect_mask: 1, level_count: 1, layer_count: 1, ..Default::default() };
            let (undefined, copy) = (vk::IMAGE_LAYOUT_UNDEFINED, vk::IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL);
            self.image_barriers(&[layout_change(target, range, undefined, copy)]);
            let layers = vk::ImageSubresourceLayers { aspect_mask: 1, layer_count: 1, ..Default::default() };
            let corner = |s: [u32; 2]| vk::Offset3D { x: s[0] as i32, y: s[1] as i32, z: 1 };
            let zero = vk::Offset3D::default();
            let region = vk::ImageBlit {
                src_subresource: layers,
                src_offsets: [zero, corner(image.size())],
                dst_subresource: layers,
                dst_offsets: [zero, corner(size)],
            };
            let (from, general) = (image.handle, vk::IMAGE_LAYOUT_GENERAL);
            (self.dt().cmd_blit_image)(self.list, from, general, target, copy, 1, &region, vk::FILTER_LINEAR);
            self.image_barriers(&[layout_change(target, range, copy, vk::IMAGE_LAYOUT_PRESENT_SRC_KHR)]);
        }
        self.close();
        self.gpu.finish(Some(screen))
    }
}

impl Drop for Commands<'_> {
    fn drop(&mut self) {
        if !self.sent {
            self.close();
            let _ = self.gpu.finish(None);
        }
    }
}

fn layout_change(image: u64, range: vk::ImageSubresourceRange, from: i32, to: i32) -> vk::ImageMemoryBarrier2 {
    let (all, both) = (vk::PIPELINE_STAGE_2_ALL_COMMANDS_BIT, vk::ACCESS_2_MEMORY_READ_BIT | vk::ACCESS_2_MEMORY_WRITE_BIT);
    vk::ImageMemoryBarrier2 {
        src_stage_mask: all,
        src_access_mask: vk::ACCESS_2_MEMORY_WRITE_BIT,
        dst_stage_mask: all,
        dst_access_mask: both,
        old_layout: from,
        new_layout: to,
        src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
        dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
        image,
        subresource_range: range,
        ..Default::default()
    }
}
