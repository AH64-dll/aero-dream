//! Finds a GPU, opens it, and owns everything that belongs to it.
use crate::frame::Frames;
use crate::memory::Allocator;
use crate::resources::Bindless;
use crate::vk::{self, DeviceTable, InstanceTable};
use crate::load::{loader, NEEDS};
use crate::{check, Result};
use std::ffi::{c_char, c_void, CString};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prefer {
    /// A separate card, else whatever there is.
    Fast,
    /// The GPU inside the processor, else whatever there is.
    Integrated,
    /// The CPU driver, for tests.
    Software,
}

pub struct Options {
    pub prefer: Prefer,
    /// Report wrong use of Vulkan. Needs the Khronos validation layer. `messages` counts what it says.
    pub validate: bool,
    /// As on a card that can't trace rays.
    pub no_rays: bool,
    /// As on an older card, which has no mesh shaders.
    pub no_mesh: bool,
    /// Extensions that the window needs, from `Window::extensions`.
    pub extensions: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self { prefer: Prefer::Fast, validate: false, no_rays: false, no_mesh: false, extensions: Vec::new() }
    }
}

pub struct Gpu {
    pub(crate) instance: *mut c_void,
    pub(crate) it: InstanceTable,
    pub(crate) physical: *mut c_void,
    pub(crate) device: *mut c_void,
    pub(crate) dt: DeviceTable,
    pub(crate) queue: *mut c_void,
    pub(crate) family: u32,
    pub(crate) memory: Allocator,
    pub(crate) bindless: Bindless,
    pub(crate) frames: Frames,
    pub(crate) cache: u64,
    messenger: u64,
    pub name: String,
    pub has_ray_query: bool,
    /// Whether rays are traced now: a player may turn them off.
    pub traces: bool,
    /// A graphics card of its own, not a small chip beside the processor.
    pub is_fast: bool,
    /// No graphics card at all: the processor does its work, on the same cores as the game.
    pub is_processor: bool,
    pub has_mesh_shader: bool,
    /// Nanoseconds for one step of a GPU timestamp.
    pub(crate) tick: f32,
}

// Every use goes through `&mut self` or only reads, and Vulkan allows that from any thread.
unsafe impl Send for Gpu {}

const MESH_SHADER: &str = "VK_EXT_mesh_shader";
const RAYS: [&str; 3] = ["VK_KHR_acceleration_structure", "VK_KHR_ray_query", "VK_KHR_deferred_host_operations"];
const VALIDATION: &str = "VK_LAYER_KHRONOS_validation";

static MESSAGES: AtomicUsize = AtomicUsize::new(0);

extern "C" fn on_message(level: u32, _: u32, data: *const vk::DebugUtilsMessengerCallbackDataEXT, _: *const c_void) -> u32 {
    if data.is_null() {
        return 0;
    }
    // Sound because the layer passes a struct with a text that ends in 0.
    let text = unsafe { text((*data).message) };
    if level >= vk::DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT {
        MESSAGES.fetch_add(1, Ordering::Relaxed);
        eprintln!("vulkan: {text}");
    }
    0
}

/// # Safety
/// `at` is null or points to bytes that end in 0.
pub(crate) unsafe fn text(at: *const c_char) -> String {
    let mut bytes = Vec::new();
    let mut at = at as *const u8;
    if !at.is_null() {
        while unsafe { *at } != 0 {
            bytes.push(unsafe { *at });
            at = unsafe { at.add(1) };
        }
    }
    String::from_utf8_lossy(&bytes).to_string()
}

fn fixed(bytes: &[c_char]) -> String {
    let bytes: Vec<u8> = bytes.iter().map(|b| *b as u8).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).to_string()
}

/// Texts for C, and an array of pointers to them.
struct Names {
    _texts: Vec<CString>,
    pointers: Vec<*const c_char>,
}

impl Names {
    fn new(all: &[String]) -> Result<Self> {
        let mut texts = Vec::new();
        for one in all {
            texts.push(CString::new(one.as_str()).map_err(|_| format!("'{one}' has a zero byte"))?);
        }
        let pointers = texts.iter().map(|t| t.as_c_str().as_ptr()).collect();
        Ok(Self { _texts: texts, pointers })
    }
}

fn find_instance(instance: *mut c_void, name: &str) -> *const c_void {
    match CString::new(name) {
        Ok(name) => loader().map_or(null(), |l| (l.get_instance_proc_addr)(instance, name.as_c_str().as_ptr())),
        Err(_) => null(),
    }
}

fn layers() -> Vec<String> {
    let Ok(loader) = loader() else { return Vec::new() };
    let mut count = 0u32;
    (loader.enumerate_layers)(&mut count, null_mut());
    let mut all = vec![vk::LayerProperties::default(); count as usize];
    (loader.enumerate_layers)(&mut count, all.as_mut_ptr());
    all.iter().map(|l| fixed(&l.layer_name)).collect()
}

fn extensions(it: &InstanceTable, physical: *mut c_void) -> Vec<String> {
    let mut count = 0u32;
    (it.enumerate_device_extension_properties)(physical, null(), &mut count, null_mut());
    let mut all = vec![vk::ExtensionProperties::default(); count as usize];
    (it.enumerate_device_extension_properties)(physical, null(), &mut count, all.as_mut_ptr());
    all.iter().map(|e| fixed(&e.extension_name)).collect()
}

struct Candidate {
    physical: *mut c_void,
    name: String,
    family: u32,
    rays: bool,
    is_fast: bool,
    is_processor: bool,
    mesh_shader: bool,
    tick: f32,
    score: i32,
}

/// What the engine can't do without and this card doesn't have.
fn lacks(it: &InstanceTable, physical: *mut c_void) -> Vec<&'static str> {
    let mut v13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut v12 = vk::PhysicalDeviceVulkan12Features { next: &mut v13 as *mut _ as *mut c_void, ..Default::default() };
    let mut all = vk::PhysicalDeviceFeatures2 { next: &mut v12 as *mut _ as *mut c_void, ..Default::default() };
    (it.get_physical_device_features2)(physical, &mut all);
    let f = &all.features;
    let needs = [
        (f.image_cube_array, "image_cube_array"),
        (f.independent_blend, "independent_blend"),
        (f.depth_clamp, "depth_clamp"),
        (f.depth_bias_clamp, "depth_bias_clamp"),
        (f.sampler_anisotropy, "sampler_anisotropy"),
        (f.texture_compression_bc, "BC textures"),
        (f.fragment_stores_and_atomics, "fragment_stores_and_atomics"),
        (f.shader_image_gather_extended, "shader_image_gather_extended"),
        (f.shader_storage_image_read_without_format, "reading images without a format"),
        (f.shader_storage_image_write_without_format, "writing images without a format"),
        (f.shader_int64, "64-bit integers in shaders"),
        (v12.descriptor_indexing, "descriptor_indexing"),
        (v12.shader_sampled_image_array_non_uniform_indexing, "non-uniform indexing of images"),
        (v12.descriptor_binding_partially_bound, "partly bound descriptors"),
        (v12.descriptor_binding_update_unused_while_pending, "descriptor updates while drawing"),
        (v12.runtime_descriptor_array, "runtime_descriptor_array"),
        (v12.scalar_block_layout, "scalar_block_layout"),
        (v12.host_query_reset, "host_query_reset"),
        (v12.timeline_semaphore, "timeline_semaphore"),
        (v12.buffer_device_address, "buffer_device_address"),
        (v13.synchronization2, "synchronization2"),
        (v13.dynamic_rendering, "dynamic_rendering"),
    ];
    needs.iter().filter(|n| n.0 == 0).map(|n| n.1).collect()
}

fn consider(it: &InstanceTable, physical: *mut c_void, prefer: Prefer) -> std::result::Result<Candidate, String> {
    let mut properties = vk::PhysicalDeviceProperties2::default();
    (it.get_physical_device_properties2)(physical, &mut properties);
    let p = &properties.properties;
    let name = fixed(&p.device_name);
    if p.api_version < (1 << 22 | 3 << 12) {
        return Err(format!("{name} has no Vulkan 1.3 (a newer driver may bring it)"));
    }
    let lacks = lacks(it, physical);
    if !lacks.is_empty() {
        return Err(format!("{name} lacks {}", lacks.join(", ")));
    }
    let has = extensions(it, physical);
    let mesh_shader = has.iter().any(|h| h == MESH_SHADER);
    let mut count = 0u32;
    (it.get_physical_device_queue_family_properties)(physical, &mut count, null_mut());
    let mut families = vec![vk::QueueFamilyProperties::default(); count as usize];
    (it.get_physical_device_queue_family_properties)(physical, &mut count, families.as_mut_ptr());
    let both = vk::QUEUE_GRAPHICS_BIT | vk::QUEUE_COMPUTE_BIT;
    let family = families.iter().position(|f| f.queue_flags & both == both && f.timestamp_valid_bits > 0);
    let family = family.ok_or_else(|| format!("{name} has no queue for graphics and compute"))? as u32;
    let kind = match p.device_type {
        vk::PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => Prefer::Fast,
        vk::PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => Prefer::Integrated,
        _ => Prefer::Software,
    };
    let score = if kind == prefer { 10 } else { 0 }
        + match kind {
            Prefer::Fast => 3,
            Prefer::Integrated => 2,
            Prefer::Software => 1,
        };
    let rays = RAYS.iter().all(|r| has.iter().any(|h| h == r));
    let is_fast = kind == Prefer::Fast;
    let is_processor = p.device_type == vk::PHYSICAL_DEVICE_TYPE_CPU;
    Ok(Candidate { physical, name, family, rays, is_fast, is_processor, mesh_shader, tick: p.limits.timestamp_period, score })
}

/// Whether the computer has Vulkan and a card for it, else what it needs. It opens none, so this takes nothing from the card.
pub fn has_vulkan() -> Result<()> {
    let (instance, it) = start(&Options::default())?;
    let found = choose(&it, instance, Prefer::Fast).map(drop);
    (it.destroy_instance)(instance, null());
    found
}

/// Whether there is a card that can draw a game, else what to do about it. Slow, so ask when something went wrong.
pub fn is_there() -> Result<()> {
    Gpu::new(&Options::default()).map(drop)
}

/// Vulkan itself, before any card.
fn start(options: &Options) -> Result<(*mut c_void, InstanceTable)> {
    let loader = loader()?;
    let app = vk::ApplicationInfo { api_version: 1 << 22 | 3 << 12, ..Default::default() };
    let mut wanted = options.extensions.clone();
    let mut layer = Vec::new();
    if options.validate {
        if !layers().iter().any(|l| l == VALIDATION) {
            return Err("the Vulkan validation layer isn't installed (set VK_LAYER_PATH to its folder)".into());
        }
        layer.push(VALIDATION.to_string());
        wanted.push("VK_EXT_debug_utils".into());
    }
    let (layer, wanted) = (Names::new(&layer)?, Names::new(&wanted)?);
    let info = vk::InstanceCreateInfo {
        application_info: &app,
        enabled_layer_count: layer.pointers.len() as u32,
        enabled_layer_names: layer.pointers.as_ptr(),
        enabled_extension_count: wanted.pointers.len() as u32,
        enabled_extension_names: wanted.pointers.as_ptr(),
        ..Default::default()
    };
    let mut instance = null_mut();
    let code = (loader.create_instance)(&info, null(), &mut instance);
    if code == vk::ERROR_INCOMPATIBLE_DRIVER {
        return Err(format!("{NEEDS} (There is none.)"));
    }
    check(code, "starting Vulkan")?;
    let it = InstanceTable::load(|name| find_instance(instance, name));
    Ok((instance, it))
}

/// The best card that can draw a game.
fn choose(it: &InstanceTable, instance: *mut c_void, prefer: Prefer) -> Result<Candidate> {
    let mut count = 0u32;
    check((it.enumerate_physical_devices)(instance, &mut count, null_mut()), "listing GPUs")?;
    let mut all = vec![null_mut(); count as usize];
    check((it.enumerate_physical_devices)(instance, &mut count, all.as_mut_ptr()), "listing GPUs")?;
    let mut best: Option<Candidate> = None;
    let mut refused = Vec::new();
    for physical in all {
        match consider(it, physical, prefer) {
            Ok(one) if best.as_ref().map_or(true, |b| one.score > b.score) => best = Some(one),
            Ok(_) => {}
            Err(why) => refused.push(why),
        }
    }
    best.ok_or_else(|| if refused.is_empty() {
        format!("{NEEDS} (There is none.)")
    } else {
        format!("{NEEDS} ({}.)", refused.join("; "))
    })
}

impl Gpu {
    pub fn new(options: &Options) -> Result<Self> {
        let (instance, it) = start(options)?;
        match Self::open(instance, it, options) {
            Ok(gpu) => Ok(gpu),
            Err(why) => {
                (it.destroy_instance)(instance, null());
                Err(why)
            }
        }
    }

    fn open(instance: *mut c_void, it: InstanceTable, options: &Options) -> Result<Self> {
        let mut messenger = 0;
        if options.validate {
            let call = on_message as extern "C" fn(u32, u32, *const vk::DebugUtilsMessengerCallbackDataEXT, *const c_void) -> u32;
            let info = vk::DebugUtilsMessengerCreateInfoEXT {
                message_severity: vk::DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT | vk::DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT,
                message_type: vk::DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT,
                // Sound because both are addresses.
                user_callback: unsafe { std::mem::transmute(call) },
                ..Default::default()
            };
            check((it.create_debug_utils_messenger_ext)(instance, &info, null(), &mut messenger), "listening to the layer")?;
        }
        let mut best = choose(&it, instance, options.prefer)?;
        best.rays &= !options.no_rays;
        best.mesh_shader &= !options.no_mesh;
        let device = create_device(&it, &best, !options.extensions.is_empty())?;
        let dt = DeviceTable::load(|name| match CString::new(name) {
            Ok(name) => (it.get_device_proc_addr)(device, name.as_c_str().as_ptr()),
            Err(_) => null(),
        });
        let mut queue = null_mut();
        (dt.get_device_queue)(device, best.family, 0, &mut queue);
        let mut cache = 0;
        let info = vk::PipelineCacheCreateInfo::default();
        check((dt.create_pipeline_cache)(device, &info, null(), &mut cache), "making a pipeline cache")?;
        let memory = Allocator::new(&it, best.physical);
        let bindless = Bindless::new(&dt, device)?;
        let frames = Frames::new(&dt, device, best.family)?;
        let mut gpu = Self {
            instance,
            it,
            physical: best.physical,
            device,
            dt,
            queue,
            family: best.family,
            memory,
            bindless,
            frames,
            cache,
            messenger,
            name: best.name,
            has_ray_query: best.rays,
            traces: best.rays,
            is_fast: best.is_fast,
            is_processor: best.is_processor,
            has_mesh_shader: best.mesh_shader,
            tick: best.tick,
        };
        gpu.start_frames()?;
        Ok(gpu)
    }

    /// How many warnings and errors the validation layer has given in this process.
    pub fn messages() -> usize {
        MESSAGES.load(Ordering::Relaxed)
    }

    /// Waits until the GPU has nothing left to do.
    pub fn wait(&self) -> Result<()> {
        check((self.dt.device_wait_idle)(self.device), "waiting for the GPU")
    }
}

fn create_device(it: &InstanceTable, best: &Candidate, window: bool) -> Result<*mut c_void> {
    let mut names: Vec<String> = Vec::new();
    let has = extensions(it, best.physical);
    if best.mesh_shader {
        names.push(MESH_SHADER.into());
    }
    if window {
        names.push("VK_KHR_swapchain".into());
    }
    if let Some(missing) = names.iter().find(|n| !has.contains(n)) {
        return Err(format!("{} lacks {missing}", best.name));
    }
    if best.rays {
        names.extend(RAYS.iter().map(|s| s.to_string()));
    }
    let names = Names::new(&names)?;
    let mut avail13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut avail12 = vk::PhysicalDeviceVulkan12Features {
        next: &mut avail13 as *mut _ as *mut c_void,
        ..Default::default()
    };
    let mut avail11 = vk::PhysicalDeviceVulkan11Features {
        next: &mut avail12 as *mut _ as *mut c_void,
        ..Default::default()
    };
    let mut avail = vk::PhysicalDeviceFeatures2 {
        next: &mut avail11 as *mut _ as *mut c_void,
        ..Default::default()
    };
    (it.get_physical_device_features2)(best.physical, &mut avail);

    let mut rays = vk::PhysicalDeviceRayQueryFeaturesKHR { ray_query: 1, ..Default::default() };
    let mut structures = vk::PhysicalDeviceAccelerationStructureFeaturesKHR {
        next: &mut rays as *mut _ as *mut c_void,
        acceleration_structure: 1,
        descriptor_binding_acceleration_structure_update_after_bind: 1,
        ..Default::default()
    };
    let after = if best.rays { &mut structures as *mut _ as *mut c_void } else { null_mut() };
    let mut mesh = vk::PhysicalDeviceMeshShaderFeaturesEXT { next: after, task_shader: 1, mesh_shader: 1, ..Default::default() };
    let v13_next = if best.mesh_shader { &mut mesh as *mut _ as *mut c_void } else { after };
    let mut v13 = vk::PhysicalDeviceVulkan13Features {
        next: v13_next,
        synchronization2: 1,
        dynamic_rendering: 1,
        maintenance4: avail13.maintenance4,
        subgroup_size_control: avail13.subgroup_size_control,
        compute_full_subgroups: avail13.compute_full_subgroups,
        shader_demote_to_helper_invocation: avail13.shader_demote_to_helper_invocation,
        ..Default::default()
    };
    let mut v12 = vk::PhysicalDeviceVulkan12Features {
        next: &mut v13 as *mut _ as *mut c_void,
        draw_indirect_count: avail12.draw_indirect_count,
        storage_buffer8_bit_access: avail12.storage_buffer8_bit_access,
        shader_int8: avail12.shader_int8,
        shader_float16: avail12.shader_float16,
        descriptor_indexing: 1,
        shader_sampled_image_array_non_uniform_indexing: 1,
        shader_uniform_buffer_array_non_uniform_indexing: 1,
        shader_storage_buffer_array_non_uniform_indexing: 1,
        shader_storage_image_array_non_uniform_indexing: 1,
        descriptor_binding_sampled_image_update_after_bind: 1,
        descriptor_binding_storage_image_update_after_bind: 1,
        descriptor_binding_update_unused_while_pending: 1,
        descriptor_binding_partially_bound: 1,
        runtime_descriptor_array: 1,
        sampler_filter_minmax: avail12.sampler_filter_minmax,
        scalar_block_layout: 1,
        host_query_reset: 1,
        timeline_semaphore: 1,
        buffer_device_address: 1,
        vulkan_memory_model: avail12.vulkan_memory_model,
        vulkan_memory_model_device_scope: avail12.vulkan_memory_model_device_scope,
        ..Default::default()
    };
    let mut v11 = vk::PhysicalDeviceVulkan11Features {
        next: &mut v12 as *mut _ as *mut c_void,
        storage_buffer16_bit_access: avail11.storage_buffer16_bit_access,
        shader_draw_parameters: avail11.shader_draw_parameters,
        ..Default::default()
    };
    let features = vk::PhysicalDeviceFeatures2 {
        next: &mut v11 as *mut _ as *mut c_void,
        features: vk::PhysicalDeviceFeatures {
            image_cube_array: 1,
            independent_blend: 1,
            multi_draw_indirect: avail.features.multi_draw_indirect,
            depth_clamp: 1,
            depth_bias_clamp: 1,
            fill_mode_non_solid: avail.features.fill_mode_non_solid,
            sampler_anisotropy: 1,
            texture_compression_bc: 1,
            fragment_stores_and_atomics: 1,
            shader_image_gather_extended: 1,
            shader_storage_image_read_without_format: 1,
            shader_storage_image_write_without_format: 1,
            shader_int64: 1,
            shader_int16: avail.features.shader_int16,
            ..Default::default()
        },
        ..Default::default()
    };
    let priority = 1.0f32;
    let queue = vk::DeviceQueueCreateInfo {
        queue_family_index: best.family,
        queue_count: 1,
        queue_priorities: &priority,
        ..Default::default()
    };
    let info = vk::DeviceCreateInfo {
        next: &features as *const _ as *const c_void,
        queue_create_info_count: 1,
        queue_create_infos: &queue,
        enabled_extension_count: names.pointers.len() as u32,
        enabled_extension_names: names.pointers.as_ptr(),
        ..Default::default()
    };
    let mut device = null_mut();
    check((it.create_device)(best.physical, &info, null(), &mut device), &format!("opening {}", best.name))?;
    Ok(device)
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let _ = self.wait();
        self.stop_frames();
        self.bindless.destroy(&self.dt, self.device);
        (self.dt.destroy_pipeline_cache)(self.device, self.cache, null());
        self.memory.destroy(&self.dt, self.device);
        (self.dt.destroy_device)(self.device, null());
        if self.messenger != 0 {
            (self.it.destroy_debug_utils_messenger_ext)(self.instance, self.messenger, null());
        }
        (self.it.destroy_instance)(self.instance, null());
    }
}
