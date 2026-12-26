//! Frames in flight: when one may start, what it may reuse, and when destroyed things really go.
use crate::commands::Commands;
use crate::resources::{Buffer, Image, Memory};
use crate::swapchain::Swapchain;
use crate::timing::{Queries, Timings};
use crate::vk::{self, DeviceTable};
use crate::{check, Gpu, Pipeline, Result, FRAMES};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ptr::null;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) enum Trash {
    Buffer(Buffer),
    Image(Image),
    Pipeline(u64),
    Structure(u64),
}

impl Trash {
    /// Vulkan numbers each kind on its own. Structures come first, because they lie in buffers.
    fn key(&self) -> (u8, u64) {
        match self {
            Trash::Structure(s) => (0, *s),
            Trash::Buffer(b) => (1, b.handle),
            Trash::Image(i) => (2, i.handle),
            Trash::Pipeline(p) => (3, *p),
        }
    }
}

pub(crate) struct Slot {
    pool: u64,
    pub commands: *mut c_void,
    /// The timeline's value once the GPU has finished this slot.
    done: u64,
    arena: Option<Buffer>,
    pub used: u64,
    pub queries: Queries,
}

pub(crate) struct Frames {
    timeline: u64,
    /// The last value that was submitted.
    value: u64,
    pub slots: Vec<Slot>,
    pub current: usize,
    pub recording: bool,
    /// Images that have no layout yet.
    pub fresh: Vec<Image>,
    pub mip_views: Vec<(u64, u64)>,
    trash: Vec<(u64, Trash)>,
    /// Threads make pipelines at the same time.
    living: Mutex<BTreeMap<(u8, u64), Trash>>,
    pub timings: Timings,
    scratch: Option<Buffer>,
}

const ARENA: u64 = 16 << 20;

impl Frames {
    pub fn new(dt: &DeviceTable, device: *mut c_void, family: u32) -> Result<Self> {
        let kind = vk::SemaphoreTypeCreateInfo { semaphore_type: vk::SEMAPHORE_TYPE_TIMELINE, ..Default::default() };
        let info = vk::SemaphoreCreateInfo { next: &kind as *const _ as *const c_void, ..Default::default() };
        let mut timeline = 0;
        check((dt.create_semaphore)(device, &info, null(), &mut timeline), "making a timeline")?;
        let mut slots = Vec::new();
        for _ in 0..FRAMES {
            let info = vk::CommandPoolCreateInfo { queue_family_index: family, ..Default::default() };
            let mut pool = 0;
            check((dt.create_command_pool)(device, &info, null(), &mut pool), "making a command pool")?;
            let info = vk::CommandBufferAllocateInfo { command_pool: pool, command_buffer_count: 1, ..Default::default() };
            let mut commands = std::ptr::null_mut();
            check((dt.allocate_command_buffers)(device, &info, &mut commands), "making a command list")?;
            slots.push(Slot { pool, commands, done: 0, arena: None, used: 0, queries: Queries::new(dt, device)? });
        }
        Ok(Self {
            timeline,
            value: 0,
            slots,
            current: 0,
            recording: false,
            fresh: Vec::new(),
            mip_views: Vec::new(),
            trash: Vec::new(),
            living: Mutex::default(),
            timings: Timings::default(),
            scratch: None,
        })
    }
}

impl Gpu {
    pub(crate) fn start_frames(&mut self) -> Result<()> {
        for i in 0..FRAMES {
            self.frames.slots[i].arena = Some(self.buffer(ARENA, Memory::Upload)?);
        }
        Ok(())
    }

    pub(crate) fn stop_frames(&mut self) {
        for i in 0..FRAMES {
            if let Some(arena) = self.frames.slots[i].arena.take() {
                self.destroy_buffer(&arena);
            }
        }
        if let Some(scratch) = self.frames.scratch.take() {
            self.destroy_buffer(&scratch);
        }
        let living = std::mem::take(&mut *self.living());
        for (_, thing) in living {
            self.frames.trash.push((0, thing));
        }
        self.empty_trash(u64::MAX);
        for slot in &self.frames.slots {
            (self.dt.destroy_command_pool)(self.device, slot.pool, null());
            (self.dt.destroy_query_pool)(self.device, slot.queries.pool, null());
        }
        (self.dt.destroy_semaphore)(self.device, self.frames.timeline, null());
    }

    fn wait_for(&self, value: u64) -> Result<()> {
        let timeline = self.frames.timeline;
        let info = vk::SemaphoreWaitInfo { semaphore_count: 1, semaphores: &timeline, values: &value, ..Default::default() };
        let code = (self.dt.wait_semaphores)(self.device, &info, 5_000_000_000);
        if code == vk::TIMEOUT { Err("the GPU took over 5 seconds for a frame".into()) } else { check(code, "waiting for a frame") }
    }

    /// Starts a frame. Waits if the GPU is `FRAMES` behind.
    pub fn begin(&mut self) -> Result<Commands<'_>> {
        if self.frames.recording {
            return Err("a frame is already being recorded".into());
        }
        let next = (self.frames.current + 1) % FRAMES;
        self.wait_for(self.frames.slots[next].done)?;
        self.frames.current = next;
        let mut done = 0;
        check((self.dt.get_semaphore_counter_value)(self.device, self.frames.timeline, &mut done), "asking for progress")?;
        self.empty_trash(done);
        let tick = self.tick;
        let slot = &mut self.frames.slots[next];
        slot.queries.collect(&self.dt, self.device, tick, &mut self.frames.timings);
        slot.used = 0;
        check((self.dt.reset_command_pool)(self.device, slot.pool, 0), "resetting a command pool")?;
        let info = vk::CommandBufferBeginInfo { flags: vk::COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..Default::default() };
        check((self.dt.begin_command_buffer)(slot.commands, &info), "starting a command list")?;
        self.frames.recording = true;
        Ok(Commands::new(self))
    }

    /// The number of the last frame that was sent, for `is_done`.
    pub fn sent(&self) -> u64 {
        self.frames.value
    }

    /// Whether the GPU has finished that frame. Never waits.
    pub fn is_done(&self, frame: u64) -> bool {
        let mut done = 0;
        (self.dt.get_semaphore_counter_value)(self.device, self.frames.timeline, &mut done) == 0 && done >= frame
    }

    pub(crate) fn finish(&mut self, screen: Option<&mut Swapchain>) -> Result<()> {
        self.frames.recording = false;
        let slot = &self.frames.slots[self.frames.current];
        check((self.dt.end_command_buffer)(slot.commands), "ending a command list")?;
        self.frames.value += 1;
        let value = self.frames.value;
        let all = vk::PIPELINE_STAGE_2_ALL_COMMANDS_BIT;
        let commands = vk::CommandBufferSubmitInfo { command_buffer: slot.commands, ..Default::default() };
        let mut waits = Vec::new();
        let timeline = self.frames.timeline;
        let mut signals = vec![vk::SemaphoreSubmitInfo { semaphore: timeline, value, stage_mask: all, ..Default::default() }];
        if let Some((acquired, drawn)) = screen.as_ref().and_then(|s| s.semaphores()) {
            waits.push(vk::SemaphoreSubmitInfo { semaphore: acquired, stage_mask: all, ..Default::default() });
            signals.push(vk::SemaphoreSubmitInfo { semaphore: drawn, stage_mask: all, ..Default::default() });
        }
        let info = vk::SubmitInfo2 {
            wait_semaphore_info_count: waits.len() as u32,
            wait_semaphore_infos: waits.as_ptr(),
            command_buffer_info_count: 1,
            command_buffer_infos: &commands,
            signal_semaphore_info_count: signals.len() as u32,
            signal_semaphore_infos: signals.as_ptr(),
            ..Default::default()
        };
        check((self.dt.queue_submit2)(self.queue, 1, &info, 0), "sending a frame to the GPU")?;
        let current = self.frames.current;
        self.frames.slots[current].done = value;
        match screen {
            Some(screen) => screen.present(self),
            None => Ok(()),
        }
    }

    /// Runs commands and waits until the GPU has done them. For loading and tests, not for each frame.
    pub fn now<T>(&mut self, work: impl FnOnce(&mut Commands) -> Result<T>) -> Result<T> {
        let mut commands = self.begin()?;
        let out = work(&mut commands)?;
        commands.submit()?;
        self.wait_for(self.frames.value)?;
        Ok(out)
    }

    /// Room for data that this frame's commands read.
    pub(crate) fn arena(&mut self, size: u64) -> Result<crate::Slice> {
        let slot = &mut self.frames.slots[self.frames.current];
        let start = slot.used;
        let end = start.checked_add(size).ok_or("too much data for one frame")?.next_multiple_of(256);
        if let Some(arena) = slot.arena.filter(|a| end <= a.size) {
            slot.used = end;
            let whole = arena.whole();
            return Ok(crate::Slice {
                address: whole.address + start,
                offset: start,
                mapped: whole.mapped + start as usize,
                size,
                ..whole
            });
        }
        let extra = self.buffer(size, Memory::Upload)?;
        self.destroy_buffer(&extra);
        Ok(extra.whole())
    }

    fn living(&self) -> MutexGuard<'_, BTreeMap<(u8, u64), Trash>> {
        self.frames.living.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Remembers what was made, so that nothing is left when the GPU is closed, also after a failure halfway.
    pub(crate) fn owns(&self, thing: Trash) {
        self.living().insert(thing.key(), thing);
    }

    fn discard(&mut self, trash: Trash) {
        self.living().remove(&trash.key());
        // The frame being recorded, or the one after the last, may still use it.
        let last = self.frames.value + 1;
        self.frames.trash.push((last, trash));
    }

    pub fn destroy_buffer(&mut self, buffer: &Buffer) {
        self.discard(Trash::Buffer(*buffer));
    }

    pub fn destroy_image(&mut self, image: &Image) {
        self.frames.fresh.retain(|f| f.handle != image.handle);
        self.discard(Trash::Image(*image));
    }

    pub fn destroy_pipeline(&mut self, pipeline: Pipeline) {
        self.discard(Trash::Pipeline(pipeline.handle));
    }

    pub(crate) fn discard_structure(&mut self, handle: u64) {
        self.discard(Trash::Structure(handle));
    }

    /// Room that ray structures are built in. Only one batch of builds uses it at a time.
    pub(crate) fn scratch(&mut self, size: u64) -> Result<u64> {
        if let Some(there) = self.frames.scratch.filter(|b| b.size >= size) {
            return Ok(there.address);
        }
        let new = self.buffer(size.next_power_of_two().max(1 << 20), Memory::Gpu)?;
        if let Some(old) = self.frames.scratch.replace(new) {
            self.destroy_buffer(&old);
        }
        Ok(new.address)
    }

    fn empty_trash(&mut self, done: u64) {
        let (old, keep): (Vec<_>, Vec<_>) = self.frames.trash.drain(..).partition(|t| t.0 <= done);
        self.frames.trash = keep;
        for (_, trash) in old {
            match trash {
                Trash::Buffer(b) => {
                    (self.dt.destroy_buffer)(self.device, b.handle, null());
                    self.memory.give(&self.dt, self.device, &b.piece);
                }
                Trash::Image(i) => {
                    let (dt, device) = (&self.dt, self.device);
                    self.frames.mip_views.retain(|(image, view)| {
                        if *image == i.handle {
                            (dt.destroy_image_view)(device, *view, null());
                        }
                        *image != i.handle
                    });
                    (self.dt.destroy_image_view)(self.device, i.view, null());
                    (self.dt.destroy_image_view)(self.device, i.target, null());
                    (self.dt.destroy_image)(self.device, i.handle, null());
                    self.memory.give(&self.dt, self.device, &i.piece);
                    self.bindless.release(i.texture, i.storage, i.desc.mips);
                }
                Trash::Pipeline(p) => (self.dt.destroy_pipeline)(self.device, p, null()),
                Trash::Structure(s) => (self.dt.destroy_acceleration_structure_khr)(self.device, s, null()),
            }
        }
    }

    /// How long each part of a recent frame took on the GPU.
    pub fn timings(&self) -> &Timings {
        &self.frames.timings
    }
}

impl<'a> Commands<'a> {
    /// Copies one mip level of one layer from `src` to `dst` directly on the GPU.
    pub fn copy_image(
        &mut self,
        src: &Image,
        src_mip: u32,
        src_layer: u32,
        dst: &Image,
        dst_mip: u32,
        dst_layer: u32,
    ) -> Result<()> {
        let sd = &src.desc;
        let dd = &dst.desc;
        if sd.format != dd.format {
            return Err("copy_image formats must match".into());
        }
        if src_mip >= sd.mips || src_layer >= sd.layers {
            return Err(format!("copy_image src mip {src_mip} layer {src_layer} out of range"));
        }
        if dst_mip >= dd.mips || dst_layer >= dd.layers {
            return Err(format!("copy_image dst mip {dst_mip} layer {dst_layer} out of range"));
        }
        let ext = |d: &crate::ImageDesc, mip: u32| vk::Extent3D {
            width: (d.width >> mip).max(1),
            height: (d.height >> mip).max(1),
            depth: (d.depth >> mip).max(1),
        };
        let se = ext(sd, src_mip);
        let de = ext(dd, dst_mip);
        if se.width != de.width || se.height != de.height || se.depth != de.depth {
            return Err(format!(
                "copy_image mip sizes differ: {}x{}x{} vs {}x{}x{}",
                se.width, se.height, se.depth, de.width, de.height, de.depth
            ));
        }
        if !self.gpu.frames.fresh.is_empty() {
            let fresh = std::mem::take(&mut self.gpu.frames.fresh);
            let (all, both) = (
                vk::PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
                vk::ACCESS_2_MEMORY_READ_BIT | vk::ACCESS_2_MEMORY_WRITE_BIT,
            );
            let barriers: Vec<vk::ImageMemoryBarrier2> = fresh
                .iter()
                .map(|i| vk::ImageMemoryBarrier2 {
                    src_stage_mask: all,
                    src_access_mask: vk::ACCESS_2_MEMORY_WRITE_BIT,
                    dst_stage_mask: all,
                    dst_access_mask: both,
                    old_layout: vk::IMAGE_LAYOUT_UNDEFINED,
                    new_layout: vk::IMAGE_LAYOUT_GENERAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: i.handle,
                    subresource_range: i.range(),
                    ..Default::default()
                })
                .collect();
            self.image_barriers(&barriers);
        }
        let region = vk::ImageCopy {
            src_subresource: vk::ImageSubresourceLayers {
                aspect_mask: sd.format.aspect(),
                mip_level: src_mip,
                base_array_layer: src_layer,
                layer_count: 1,
            },
            dst_subresource: vk::ImageSubresourceLayers {
                aspect_mask: dd.format.aspect(),
                mip_level: dst_mip,
                base_array_layer: dst_layer,
                layer_count: 1,
            },
            extent: se,
            ..Default::default()
        };
        let general = vk::IMAGE_LAYOUT_GENERAL;
        (self.gpu.dt.cmd_copy_image)(self.list, src.handle, general, dst.handle, general, 1, &region);
        Ok(())
    }
}
