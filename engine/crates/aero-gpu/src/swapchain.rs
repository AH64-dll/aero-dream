//! The images that the window shows, made again whenever the window changes.
use crate::vk;
use crate::{check, Gpu, Result, FRAMES};
use std::ptr::{null, null_mut};

pub struct Swapchain {
    surface: u64,
    chain: u64,
    images: Vec<u64>,
    /// Signalled when an image may be drawn to. One more than there are frames, used in turn.
    acquired: Vec<u64>,
    /// Signalled when an image is drawn. One for each image, since it is waited on until that image is shown again.
    drawn: Vec<u64>,
    turn: usize,
    current: Option<u32>,
    stale: bool,
    pub size: [u32; 2],
    pub vsync: bool,
}

impl Gpu {
    /// The Vulkan instance, for a window to make a surface with.
    pub fn instance(&self) -> *mut std::ffi::c_void {
        self.instance
    }

    /// Takes over a surface that was made for `instance`.
    pub fn swapchain(&mut self, surface: u64, size: [u32; 2], vsync: bool) -> Result<Swapchain> {
        let mut ok = 0u32;
        let code = (self.it.get_physical_device_surface_support_khr)(self.physical, self.family, surface, &mut ok);
        check(code, "asking about the window")?;
        if ok == 0 {
            return Err(format!("{} can't draw to this window", self.name));
        }
        let mut acquired = Vec::new();
        for _ in 0..=FRAMES {
            acquired.push(self.semaphore()?);
        }
        let mut screen = Swapchain {
            surface,
            chain: 0,
            images: Vec::new(),
            acquired,
            drawn: Vec::new(),
            turn: 0,
            current: None,
            stale: true,
            size,
            vsync,
        };
        screen.build(self)?;
        Ok(screen)
    }

    fn semaphore(&self) -> Result<u64> {
        let mut semaphore = 0;
        let info = vk::SemaphoreCreateInfo::default();
        check((self.dt.create_semaphore)(self.device, &info, null(), &mut semaphore), "making a semaphore")?;
        Ok(semaphore)
    }
}

impl Swapchain {
    /// Tells it the window's new size in pixels.
    pub fn resize(&mut self, size: [u32; 2]) {
        if size != self.size {
            self.size = size;
            self.stale = true;
        }
    }

    pub fn set_vsync(&mut self, on: bool) {
        self.stale |= on != self.vsync;
        self.vsync = on;
    }

    fn build(&mut self, gpu: &Gpu) -> Result<()> {
        let mut can = vk::SurfaceCapabilitiesKHR::default();
        let code = (gpu.it.get_physical_device_surface_capabilities_khr)(gpu.physical, self.surface, &mut can);
        check(code, "asking about the window")?;
        let mut size = self.size;
        if can.current_extent.width != u32::MAX {
            size = [can.current_extent.width, can.current_extent.height];
        }
        size[0] = size[0].clamp(can.min_image_extent.width, can.max_image_extent.width.max(1));
        size[1] = size[1].clamp(can.min_image_extent.height, can.max_image_extent.height.max(1));
        if size[0] == 0 || size[1] == 0 {
            return Ok(());
        }
        gpu.wait()?;
        let mut modes = [0i32; 16];
        let mut count = 16u32;
        (gpu.it.get_physical_device_surface_present_modes_khr)(gpu.physical, self.surface, &mut count, modes.as_mut_ptr());
        let modes = &modes[..count as usize];
        let free = [vk::PRESENT_MODE_MAILBOX_KHR, vk::PRESENT_MODE_IMMEDIATE_KHR];
        let free = free.iter().find(|m| modes.contains(m)).copied().filter(|_| !self.vsync);
        let mut formats = vec![vk::SurfaceFormatKHR::default(); 64];
        let mut count = 64u32;
        (gpu.it.get_physical_device_surface_formats_khr)(gpu.physical, self.surface, &mut count, formats.as_mut_ptr());
        formats.truncate(count as usize);
        // Our last pass writes sRGB values itself, so the window's format mustn't convert again.
        let wanted = [vk::FORMAT_B8G8R8A8_UNORM, vk::FORMAT_R8G8B8A8_UNORM];
        let format = formats.iter().find(|f| wanted.contains(&f.format)).ok_or("the window has no 8-bit colour format")?;
        let most = if can.max_image_count == 0 { u32::MAX } else { can.max_image_count };
        let old = self.chain;
        let info = vk::SwapchainCreateInfoKHR {
            surface: self.surface,
            min_image_count: (can.min_image_count + 1).max(3).min(most),
            image_format: format.format,
            image_color_space: format.color_space,
            image_extent: vk::Extent2D { width: size[0], height: size[1] },
            image_array_layers: 1,
            image_usage: vk::IMAGE_USAGE_TRANSFER_DST_BIT,
            pre_transform: can.current_transform,
            composite_alpha: vk::COMPOSITE_ALPHA_OPAQUE_BIT_KHR as _,
            present_mode: free.unwrap_or(vk::PRESENT_MODE_FIFO_KHR),
            clipped: 1,
            old_swapchain: old,
            ..Default::default()
        };
        let mut chain = 0;
        check((gpu.dt.create_swapchain_khr)(gpu.device, &info, null(), &mut chain), "making the window's images")?;
        (gpu.dt.destroy_swapchain_khr)(gpu.device, old, null());
        self.chain = chain;
        let mut count = 0u32;
        (gpu.dt.get_swapchain_images_khr)(gpu.device, chain, &mut count, null_mut());
        self.images = vec![0; count as usize];
        check((gpu.dt.get_swapchain_images_khr)(gpu.device, chain, &mut count, self.images.as_mut_ptr()), "listing them")?;
        for semaphore in self.drawn.drain(..) {
            (gpu.dt.destroy_semaphore)(gpu.device, semaphore, null());
        }
        for _ in 0..count {
            self.drawn.push(gpu.semaphore()?);
        }
        self.size = size;
        self.stale = false;
        Ok(())
    }

    /// The next image to draw to and its size, or `None` while the window has no area.
    pub(crate) fn acquire(&mut self, gpu: &Gpu) -> Result<Option<(u64, [u32; 2])>> {
        self.current = None;
        for _ in 0..3 {
            if self.stale {
                self.build(gpu)?;
                if self.stale {
                    return Ok(None);
                }
            }
            self.turn = (self.turn + 1) % self.acquired.len();
            let mut index = 0u32;
            let ready = self.acquired[self.turn];
            let code = (gpu.dt.acquire_next_image_khr)(gpu.device, self.chain, 1_000_000_000, ready, 0, &mut index);
            if code == vk::ERROR_OUT_OF_DATE_KHR {
                self.stale = true;
                continue;
            }
            if code == vk::TIMEOUT || code == vk::NOT_READY {
                return Ok(None);
            }
            check(code, "getting an image to draw to")?;
            self.stale = code == vk::SUBOPTIMAL_KHR;
            self.current = Some(index);
            return Ok(Some((self.images[index as usize], self.size)));
        }
        Ok(None)
    }

    pub(crate) fn semaphores(&self) -> Option<(u64, u64)> {
        self.current.map(|i| (self.acquired[self.turn], self.drawn[i as usize]))
    }

    pub(crate) fn present(&mut self, gpu: &Gpu) -> Result<()> {
        let Some(index) = self.current.take() else { return Ok(()) };
        let info = vk::PresentInfoKHR {
            wait_semaphore_count: 1,
            wait_semaphores: &self.drawn[index as usize],
            swapchain_count: 1,
            swapchains: &self.chain,
            image_indices: &index,
            ..Default::default()
        };
        let code = (gpu.dt.queue_present_khr)(gpu.queue, &info);
        if code == vk::ERROR_OUT_OF_DATE_KHR || code == vk::SUBOPTIMAL_KHR {
            self.stale = true;
            return Ok(());
        }
        check(code, "showing a frame")
    }

    /// Call this before the window closes.
    pub fn destroy(self, gpu: &Gpu) {
        let _ = gpu.wait();
        for semaphore in self.acquired.iter().chain(&self.drawn) {
            (gpu.dt.destroy_semaphore)(gpu.device, *semaphore, null());
        }
        (gpu.dt.destroy_swapchain_khr)(gpu.device, self.chain, null());
        (gpu.it.destroy_surface_khr)(gpu.instance, self.surface, null());
    }
}
