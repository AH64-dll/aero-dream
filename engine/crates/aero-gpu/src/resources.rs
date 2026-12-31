//! Buffers, images, samplers, and the one table through which shaders find images by number.
use crate::frame::Trash;
use crate::memory::Piece;
use crate::vk::{self, DeviceTable};
use crate::{check, Gpu, Result};
use std::ffi::c_void;
use std::ptr::null;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Memory {
    /// Fast for the GPU. The CPU can't touch it.
    Gpu,
    /// The CPU writes it and the GPU reads it.
    Upload,
    /// The GPU writes it and the CPU reads it.
    Readback,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buffer {
    pub(crate) handle: u64,
    /// What shaders use.
    pub address: u64,
    pub size: u64,
    pub(crate) piece: Piece,
}

/// Part of a buffer that the CPU can write now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub address: u64,
    pub(crate) buffer: u64,
    pub(crate) offset: u64,
    pub(crate) mapped: usize,
    pub size: u64,
}

impl Slice {
    /// Copies plain values in, starting `at` bytes from the front.
    pub fn write<T: Copy>(&self, at: u64, values: &[T]) {
        let bytes = (values.len() * std::mem::size_of::<T>()) as u64;
        assert!(at.checked_add(bytes).is_some_and(|end| end <= self.size), "a write past the end of a GPU buffer");
        // Sound because the range was just checked, and nothing on the CPU has a reference into it.
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr() as *const u8, (self.mapped + at as usize) as *mut u8, bytes as usize) };
    }
}

impl Slice {
    /// What was written there. Slow on graphics cards, where this memory is made for writing.
    pub fn read<T: Copy + Default>(&self, at: u64, to: &mut [T]) {
        let bytes = std::mem::size_of_val(to) as u64;
        assert!(at.checked_add(bytes).is_some_and(|end| end <= self.size), "a read past the end of a GPU buffer");
        // Sound because the range was just checked, and any bytes are plain values.
        unsafe { std::ptr::copy_nonoverlapping((self.mapped + at as usize) as *const u8, to.as_mut_ptr() as *mut u8, bytes as usize) };
    }
}

impl Buffer {
    pub fn whole(&self) -> Slice {
        Slice { address: self.address, buffer: self.handle, offset: 0, mapped: self.piece.mapped, size: self.size }
    }
    /// Copies plain values into an `Upload` buffer.
    pub fn write<T: Copy>(&self, at: u64, values: &[T]) {
        assert!(self.piece.mapped != 0, "the CPU can't write this buffer");
        self.whole().write(at, values);
    }
    /// Copies plain values out of a `Readback` buffer, once the GPU has finished with it.
    pub fn read<T: Copy + Default>(&self, at: u64, count: usize) -> Vec<T> {
        let bytes = (count * std::mem::size_of::<T>()) as u64;
        assert!(self.piece.mapped != 0 && at + bytes <= self.size, "a read outside a GPU buffer");
        let mut out = vec![T::default(); count];
        let from = (self.piece.mapped + at as usize) as *const u8;
        unsafe { std::ptr::copy_nonoverlapping(from, out.as_mut_ptr() as *mut u8, bytes as usize) };
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Format {
    #[default]
    Rgba8,
    Rgba8Srgb,
    Bgra8,
    Rgba16f,
    Rgba32f,
    Rg11b10f,
    Rgb10a2,
    R8,
    Rg8,
    R16f,
    Rg16f,
    Rg16,
    R32f,
    R32u,
    Rg32u,
    Depth,
    Bc1Srgb,
    Bc3Srgb,
    Bc4,
    Bc5,
    Bc7,
    Bc7Srgb,
}

impl Format {
    pub(crate) fn code(self) -> i32 {
        match self {
            Format::Rgba8 => vk::FORMAT_R8G8B8A8_UNORM,
            Format::Rgba8Srgb => vk::FORMAT_R8G8B8A8_SRGB,
            Format::Bgra8 => vk::FORMAT_B8G8R8A8_UNORM,
            Format::Rgba16f => vk::FORMAT_R16G16B16A16_SFLOAT,
            Format::Rgba32f => vk::FORMAT_R32G32B32A32_SFLOAT,
            Format::Rg11b10f => vk::FORMAT_B10G11R11_UFLOAT_PACK32,
            Format::Rgb10a2 => vk::FORMAT_A2B10G10R10_UNORM_PACK32,
            Format::R8 => vk::FORMAT_R8_UNORM,
            Format::Rg8 => vk::FORMAT_R8G8_UNORM,
            Format::R16f => vk::FORMAT_R16_SFLOAT,
            Format::Rg16f => vk::FORMAT_R16G16_SFLOAT,
            Format::Rg16 => vk::FORMAT_R16G16_UNORM,
            Format::R32f => vk::FORMAT_R32_SFLOAT,
            Format::R32u => vk::FORMAT_R32_UINT,
            Format::Rg32u => vk::FORMAT_R32G32_UINT,
            Format::Depth => vk::FORMAT_D32_SFLOAT,
            Format::Bc1Srgb => vk::FORMAT_BC1_RGBA_SRGB_BLOCK,
            Format::Bc3Srgb => vk::FORMAT_BC3_SRGB_BLOCK,
            Format::Bc4 => vk::FORMAT_BC4_UNORM_BLOCK,
            Format::Bc5 => vk::FORMAT_BC5_UNORM_BLOCK,
            Format::Bc7 => vk::FORMAT_BC7_UNORM_BLOCK,
            Format::Bc7Srgb => vk::FORMAT_BC7_SRGB_BLOCK,
        }
    }

    pub fn is_compressed(self) -> bool {
        matches!(self, Format::Bc1Srgb | Format::Bc3Srgb | Format::Bc4 | Format::Bc5 | Format::Bc7 | Format::Bc7Srgb)
    }

    /// Bytes for a pixel, or for a 4 by 4 block if it is compressed.
    pub fn bytes(self) -> u64 {
        match self {
            Format::R8 => 1,
            Format::Rg8 | Format::R16f => 2,
            Format::Rgba16f | Format::Rg32u | Format::Bc1Srgb | Format::Bc4 => 8,
            Format::Rgba32f | Format::Bc3Srgb | Format::Bc5 | Format::Bc7 | Format::Bc7Srgb => 16,
            _ => 4,
        }
    }

    /// Bytes for one mip level of one layer.
    pub fn level_bytes(self, width: u32, height: u32) -> u64 {
        let across = |n: u32| if self.is_compressed() { n.div_ceil(4) as u64 } else { n as u64 };
        across(width) * across(height) * self.bytes()
    }

    pub(crate) fn aspect(self) -> u32 {
        if self == Format::Depth { vk::IMAGE_ASPECT_DEPTH_BIT } else { vk::IMAGE_ASPECT_COLOR_BIT }
    }

    fn can_store(self) -> bool {
        !self.is_compressed() && !matches!(self, Format::Depth | Format::Rgba8Srgb | Format::Bgra8)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ImageDesc {
    pub width: u32,
    pub height: u32,
    /// More than 1 makes a 3D image.
    pub depth: u32,
    pub mips: u32,
    /// More than 1 makes an array.
    pub layers: u32,
    /// The six layers of a cube.
    pub cube: bool,
    pub format: Format,
    /// Can be drawn into.
    pub target: bool,
}

impl Default for ImageDesc {
    fn default() -> Self {
        Self { width: 1, height: 1, depth: 1, mips: 1, layers: 1, cube: false, format: Format::Rgba8, target: false }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Image {
    pub(crate) handle: u64,
    /// All mips.
    pub(crate) view: u64,
    /// The first mip, to draw into.
    pub(crate) target: u64,
    /// The number of this image in `textures[]`.
    pub texture: u32,
    /// The number of mip 0 in `images[]`. Mip `n` is `storage + n`. Zero if shaders can't write this format.
    pub storage: u32,
    pub desc: ImageDesc,
    pub(crate) piece: Piece,
}

impl Image {
    pub fn size(&self) -> [u32; 2] {
        [self.desc.width, self.desc.height]
    }
    pub(crate) fn range(&self) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange {
            aspect_mask: self.desc.format.aspect(),
            level_count: self.desc.mips,
            layer_count: self.desc.layers,
            ..Default::default()
        }
    }
}

const TEXTURES: u32 = 32_768;
const STORAGE: u32 = 16_384;
const SAMPLERS: u32 = 8;

/// Numbers that can be reused. Runs are for the mips of one image.
struct Numbers {
    next: u32,
    end: u32,
    free: Vec<(u32, u32)>,
}

impl Numbers {
    fn take(&mut self, count: u32) -> Result<u32> {
        if let Some(i) = self.free.iter().position(|f| f.1 == count) {
            return Ok(self.free.swap_remove(i).0);
        }
        if self.next + count > self.end {
            return Err("too many images at once".into());
        }
        self.next += count;
        Ok(self.next - count)
    }
}

pub(crate) struct Bindless {
    pub layout: u64,
    pub pipeline_layout: u64,
    pool: u64,
    pub set: u64,
    samplers: Vec<u64>,
    textures: Numbers,
    storage: Numbers,
}

pub(crate) const PUSH_BYTES: u32 = 128;

impl Bindless {
    pub fn new(dt: &DeviceTable, device: *mut c_void) -> Result<Self> {
        let kinds = [
            (vk::DESCRIPTOR_TYPE_SAMPLED_IMAGE, TEXTURES),
            (vk::DESCRIPTOR_TYPE_STORAGE_IMAGE, STORAGE),
            (vk::DESCRIPTOR_TYPE_SAMPLER, SAMPLERS),
        ];
        let bindings: Vec<vk::DescriptorSetLayoutBinding> = (0..3)
            .map(|i| vk::DescriptorSetLayoutBinding {
                binding: i as u32,
                descriptor_type: kinds[i].0,
                descriptor_count: kinds[i].1,
                stage_flags: vk::SHADER_STAGE_ALL,
                ..Default::default()
            })
            .collect();
        let loose = vk::DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT
            | vk::DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT
            | vk::DESCRIPTOR_BINDING_UPDATE_UNUSED_WHILE_PENDING_BIT;
        let flags = [loose, loose, vk::DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT];
        let extra = vk::DescriptorSetLayoutBindingFlagsCreateInfo { binding_count: 3, binding_flags: flags.as_ptr(), ..Default::default() };
        let info = vk::DescriptorSetLayoutCreateInfo {
            next: &extra as *const _ as *const c_void,
            flags: vk::DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT,
            binding_count: 3,
            bindings: bindings.as_ptr(),
            ..Default::default()
        };
        let mut layout = 0;
        check((dt.create_descriptor_set_layout)(device, &info, null(), &mut layout), "making the image table's layout")?;
        let push = vk::PushConstantRange { stage_flags: vk::SHADER_STAGE_ALL, offset: 0, size: PUSH_BYTES };
        let info = vk::PipelineLayoutCreateInfo {
            set_layout_count: 1,
            set_layouts: &layout,
            push_constant_range_count: 1,
            push_constant_ranges: &push,
            ..Default::default()
        };
        let mut pipeline_layout = 0;
        check((dt.create_pipeline_layout)(device, &info, null(), &mut pipeline_layout), "making the pipeline layout")?;
        let sizes: Vec<vk::DescriptorPoolSize> =
            kinds.iter().map(|k| vk::DescriptorPoolSize { kind: k.0, descriptor_count: k.1 }).collect();
        let info = vk::DescriptorPoolCreateInfo {
            flags: vk::DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT,
            max_sets: 1,
            pool_size_count: 3,
            pool_sizes: sizes.as_ptr(),
            ..Default::default()
        };
        let mut pool = 0;
        check((dt.create_descriptor_pool)(device, &info, null(), &mut pool), "making the image table")?;
        let info = vk::DescriptorSetAllocateInfo { descriptor_pool: pool, descriptor_set_count: 1, set_layouts: &layout, ..Default::default() };
        let mut set = 0;
        check((dt.allocate_descriptor_sets)(device, &info, &mut set), "making the image table")?;
        let textures = Numbers { next: 1, end: TEXTURES, free: Vec::new() };
        let storage = Numbers { next: 1, end: STORAGE, free: Vec::new() };
        let mut all = Self { layout, pipeline_layout, pool, set, samplers: Vec::new(), textures, storage };
        all.make_samplers(dt, device)?;
        Ok(all)
    }

    /// The fixed samplers. `shaders/aero.glsl` has their names in the same order.
    fn make_samplers(&mut self, dt: &DeviceTable, device: *mut c_void) -> Result<()> {
        let (linear, nearest) = (vk::FILTER_LINEAR, vk::FILTER_NEAREST);
        let (repeat, clamp) = (vk::SAMPLER_ADDRESS_MODE_REPEAT, vk::SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE);
        let base = |filter: i32, address: i32| vk::SamplerCreateInfo {
            mag_filter: filter,
            min_filter: filter,
            mipmap_mode: if filter == linear { vk::SAMPLER_MIPMAP_MODE_LINEAR } else { vk::SAMPLER_MIPMAP_MODE_NEAREST },
            address_mode_u: address,
            address_mode_v: address,
            address_mode_w: address,
            max_lod: 16.0,
            ..Default::default()
        };
        let least = vk::SamplerReductionModeCreateInfo { reduction_mode: vk::SAMPLER_REDUCTION_MODE_MIN, ..Default::default() };
        let all = [
            vk::SamplerCreateInfo { anisotropy_enable: 1, max_anisotropy: 8.0, ..base(linear, repeat) },
            base(linear, clamp),
            base(nearest, clamp),
            base(nearest, repeat),
            // The farthest of four depths, since depth is reversed.
            vk::SamplerCreateInfo {
                next: &least as *const _ as *const c_void,
                mipmap_mode: vk::SAMPLER_MIPMAP_MODE_NEAREST,
                ..base(linear, clamp)
            },
            // For shadows: 1 where the reference depth is nearer to the light.
            vk::SamplerCreateInfo { compare_enable: 1, compare_op: vk::COMPARE_OP_GREATER_OR_EQUAL, ..base(linear, clamp) },
            base(linear, repeat),
        ];
        for (i, info) in all.iter().enumerate() {
            let mut sampler = 0;
            check((dt.create_sampler)(device, info, null(), &mut sampler), "making a sampler")?;
            self.samplers.push(sampler);
            let one = vk::DescriptorImageInfo { sampler, ..Default::default() };
            self.write(dt, device, 2, i as u32, vk::DESCRIPTOR_TYPE_SAMPLER, &one);
        }
        Ok(())
    }

    fn write(&self, dt: &DeviceTable, device: *mut c_void, binding: u32, at: u32, kind: i32, info: &vk::DescriptorImageInfo) {
        let write = vk::WriteDescriptorSet {
            dst_set: self.set,
            dst_binding: binding,
            dst_array_element: at,
            descriptor_count: 1,
            descriptor_type: kind,
            image_info: info,
            ..Default::default()
        };
        (dt.update_descriptor_sets)(device, 1, &write, 0, null());
    }

    pub fn release(&mut self, texture: u32, storage: u32, mips: u32) {
        if texture != 0 {
            self.textures.free.push((texture, 1));
        }
        if storage != 0 {
            self.storage.free.push((storage, mips));
        }
    }

    pub fn destroy(&mut self, dt: &DeviceTable, device: *mut c_void) {
        for sampler in &self.samplers {
            (dt.destroy_sampler)(device, *sampler, null());
        }
        (dt.destroy_descriptor_pool)(device, self.pool, null());
        (dt.destroy_pipeline_layout)(device, self.pipeline_layout, null());
        (dt.destroy_descriptor_set_layout)(device, self.layout, null());
    }
}

impl Gpu {
    pub fn buffer(&mut self, size: u64, memory: Memory) -> Result<Buffer> {
        let size = size.max(16).next_multiple_of(16);
        let mut usage = vk::BUFFER_USAGE_STORAGE_BUFFER_BIT
            | vk::BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT
            | vk::BUFFER_USAGE_INDIRECT_BUFFER_BIT
            | vk::BUFFER_USAGE_INDEX_BUFFER_BIT
            | vk::BUFFER_USAGE_TRANSFER_SRC_BIT
            | vk::BUFFER_USAGE_TRANSFER_DST_BIT;
        if self.has_ray_query {
            usage |= vk::BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR
                | vk::BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR;
        }
        let info = vk::BufferCreateInfo { size, usage, ..Default::default() };
        let mut handle = 0;
        check((self.dt.create_buffer)(self.device, &info, null(), &mut handle), "making a buffer")?;
        let mut needs = vk::MemoryRequirements::default();
        (self.dt.get_buffer_memory_requirements)(self.device, handle, &mut needs);
        let host = vk::MEMORY_PROPERTY_HOST_VISIBLE_BIT | vk::MEMORY_PROPERTY_HOST_COHERENT_BIT;
        let local = vk::MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
        let wishes: &[u32] = match memory {
            Memory::Gpu => &[local],
            Memory::Upload => &[host | local, host],
            Memory::Readback => &[host | vk::MEMORY_PROPERTY_HOST_CACHED_BIT, host],
        };
        let piece = match self.memory.take(&self.dt, self.device, &needs, wishes, false) {
            Ok(piece) => piece,
            Err(why) => {
                (self.dt.destroy_buffer)(self.device, handle, null());
                return Err(why);
            }
        };
        check((self.dt.bind_buffer_memory)(self.device, handle, piece.memory, piece.offset), "placing a buffer")?;
        let info = vk::BufferDeviceAddressInfo { buffer: handle, ..Default::default() };
        let address = (self.dt.get_buffer_device_address)(self.device, &info);
        let buffer = Buffer { handle, address, size, piece };
        self.owns(Trash::Buffer(buffer));
        Ok(buffer)
    }

    pub fn image(&mut self, desc: &ImageDesc) -> Result<Image> {
        let most = desc.width.max(desc.height).max(desc.depth);
        if desc.width == 0 || desc.height == 0 || desc.depth == 0 || most > 16_384 || desc.layers == 0 {
            return Err(format!("an image can't be {}x{}x{}", desc.width, desc.height, desc.depth));
        }
        let desc = ImageDesc { mips: desc.mips.clamp(1, 32 - most.leading_zeros()), ..*desc };
        let store = desc.format.can_store();
        let mut usage = vk::IMAGE_USAGE_SAMPLED_BIT | vk::IMAGE_USAGE_TRANSFER_SRC_BIT | vk::IMAGE_USAGE_TRANSFER_DST_BIT;
        if store {
            usage |= vk::IMAGE_USAGE_STORAGE_BIT;
        }
        if desc.target {
            let depth = desc.format == Format::Depth;
            usage |= if depth { vk::IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT } else { vk::IMAGE_USAGE_COLOR_ATTACHMENT_BIT };
        }
        let info = vk::ImageCreateInfo {
            flags: if desc.cube { vk::IMAGE_CREATE_CUBE_COMPATIBLE_BIT } else { 0 },
            image_type: if desc.depth > 1 { vk::IMAGE_TYPE_3D } else { vk::IMAGE_TYPE_2D },
            format: desc.format.code(),
            extent: vk::Extent3D { width: desc.width, height: desc.height, depth: desc.depth },
            mip_levels: desc.mips,
            array_layers: desc.layers,
            samples: vk::SAMPLE_COUNT_1_BIT as _,
            usage,
            ..Default::default()
        };
        let mut handle = 0;
        check((self.dt.create_image)(self.device, &info, null(), &mut handle), "making an image")?;
        let mut needs = vk::MemoryRequirements::default();
        (self.dt.get_image_memory_requirements)(self.device, handle, &mut needs);
        let local = [vk::MEMORY_PROPERTY_DEVICE_LOCAL_BIT];
        let piece = match self.memory.take(&self.dt, self.device, &needs, &local, true) {
            Ok(piece) => piece,
            Err(why) => {
                (self.dt.destroy_image)(self.device, handle, null());
                return Err(why);
            }
        };
        check((self.dt.bind_image_memory)(self.device, handle, piece.memory, piece.offset), "placing an image")?;
        let mut image = Image { handle, view: 0, target: 0, texture: 0, storage: 0, desc, piece };
        let made = self.make_views(&mut image, store);
        self.owns(Trash::Image(image));
        if let Err(why) = made {
            self.destroy_image(&image);
            return Err(why);
        }
        self.frames.fresh.push(image);
        Ok(image)
    }

    fn make_views(&mut self, image: &mut Image, store: bool) -> Result<()> {
        let desc = image.desc;
        let kind = match (desc.depth > 1, desc.cube, desc.layers > 1) {
            (true, _, _) => vk::IMAGE_VIEW_TYPE_3D,
            (_, true, _) if desc.layers > 6 => vk::IMAGE_VIEW_TYPE_CUBE_ARRAY,
            (_, true, _) => vk::IMAGE_VIEW_TYPE_CUBE,
            (_, _, true) => vk::IMAGE_VIEW_TYPE_2D_ARRAY,
            _ => vk::IMAGE_VIEW_TYPE_2D,
        };
        image.view = self.view(image, kind, 0, desc.mips)?;
        // Shaders write a cube as an array of its sides.
        let flat = if desc.cube { vk::IMAGE_VIEW_TYPE_2D_ARRAY } else { kind };
        if desc.target {
            image.target = self.view(image, flat, 0, 1)?;
        }
        image.texture = self.bindless.textures.take(1)?;
        let general = vk::IMAGE_LAYOUT_GENERAL;
        let info = vk::DescriptorImageInfo { image_view: image.view, image_layout: general, ..Default::default() };
        self.bindless.write(&self.dt, self.device, 0, image.texture, vk::DESCRIPTOR_TYPE_SAMPLED_IMAGE, &info);
        if store {
            image.storage = self.bindless.storage.take(desc.mips)?;
            for mip in 0..desc.mips {
                let view = self.view(image, flat, mip, 1)?;
                self.frames.mip_views.push((image.handle, view));
                let info = vk::DescriptorImageInfo { image_view: view, image_layout: general, ..Default::default() };
                let kind = vk::DESCRIPTOR_TYPE_STORAGE_IMAGE;
                self.bindless.write(&self.dt, self.device, 1, image.storage + mip, kind, &info);
            }
        }
        Ok(())
    }

    fn view(&self, image: &Image, kind: i32, mip: u32, mips: u32) -> Result<u64> {
        let range = vk::ImageSubresourceRange { base_mip_level: mip, level_count: mips, ..image.range() };
        let info = vk::ImageViewCreateInfo {
            image: image.handle,
            view_type: kind,
            format: image.desc.format.code(),
            subresource_range: range,
            ..Default::default()
        };
        let mut view = 0;
        check((self.dt.create_image_view)(self.device, &info, null(), &mut view), "making an image view")?;
        Ok(view)
    }

    /// Bytes of GPU memory in use.
    pub fn memory_used(&self) -> u64 {
        self.memory.used
    }
}
