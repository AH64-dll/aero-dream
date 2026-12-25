//! Minimal Vulkan 1.3 compute runner FFI bindings for `shader-check`.
use std::ffi::{c_char, c_void, CStr};
use std::ptr;

pub type VkResult = i32;
pub type VkInstance = *mut c_void;
pub type VkPhysicalDevice = *mut c_void;
pub type VkDevice = *mut c_void;
pub type VkQueue = *mut c_void;
pub type VkBuffer = u64;
pub type VkDeviceMemory = u64;
pub type VkShaderModule = u64;
pub type VkDescriptorSetLayout = u64;
pub type VkPipelineLayout = u64;
pub type VkPipeline = u64;
pub type VkDescriptorPool = u64;
pub type VkDescriptorSet = u64;
pub type VkCommandPool = u64;
pub type VkCommandBuffer = *mut c_void;
pub type VkFence = u64;

pub const VK_API_VERSION_1_3: u32 = (1 << 22) | (3 << 12);
pub const VK_QUEUE_COMPUTE_BIT: u32 = 2;
pub const VK_BUFFER_USAGE_STORAGE_BUFFER_BIT: u32 = 0x20;
pub const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x02;
pub const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x04;
pub const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER: u32 = 7;
pub const VK_SHADER_STAGE_COMPUTE_BIT: u32 = 0x20;
pub const VK_PIPELINE_BIND_POINT_COMPUTE: u32 = 1;
pub const VK_COMMAND_BUFFER_LEVEL_PRIMARY: u32 = 0;
pub const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 1;

#[repr(C)]
pub struct VkApplicationInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub p_app_name: *const c_char,
    pub app_ver: u32,
    pub p_eng_name: *const c_char,
    pub eng_ver: u32,
    pub api_version: u32,
}

#[repr(C)]
pub struct VkInstanceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub p_app_info: *const VkApplicationInfo,
    pub enabled_layer_count: u32,
    pub pp_enabled_layer_names: *const *const c_char,
    pub enabled_ext_count: u32,
    pub pp_enabled_ext_names: *const *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkQueueFamilyProperties {
    pub queue_flags: u32,
    pub queue_count: u32,
    pub timestamp_valid_bits: u32,
    pub min_image_transfer_granularity: [u32; 3],
}

#[repr(C)]
pub struct VkDeviceQueueCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_family_index: u32,
    pub queue_count: u32,
    pub p_queue_priorities: *const f32,
}

#[repr(C)]
pub struct VkDeviceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_create_info_count: u32,
    pub p_queue_create_infos: *const VkDeviceQueueCreateInfo,
    pub enabled_layer_count: u32,
    pub pp_enabled_layer_names: *const *const c_char,
    pub enabled_ext_count: u32,
    pub pp_enabled_ext_names: *const *const c_char,
    pub p_enabled_features: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryType {
    pub property_flags: u32,
    pub heap_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryHeap {
    pub size: u64,
    pub flags: u32,
}

#[repr(C)]
pub struct VkPhysicalDeviceMemoryProperties {
    pub memory_type_count: u32,
    pub memory_types: [VkMemoryType; 32],
    pub memory_heap_count: u32,
    pub memory_heaps: [VkMemoryHeap; 16],
}

#[repr(C)]
pub struct VkBufferCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub size: u64,
    pub usage: u32,
    pub sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub p_queue_family_indices: *const u32,
}

#[repr(C)]
pub struct VkMemoryRequirements {
    pub size: u64,
    pub alignment: u64,
    pub memory_type_bits: u32,
}

#[repr(C)]
pub struct VkMemoryAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub allocation_size: u64,
    pub memory_type_index: u32,
}

#[repr(C)]
pub struct VkShaderModuleCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub code_size: usize,
    pub p_code: *const u32,
}

#[repr(C)]
pub struct VkDescriptorSetLayoutBinding {
    pub binding: u32,
    pub descriptor_type: u32,
    pub descriptor_count: u32,
    pub stage_flags: u32,
    pub p_immutable_samplers: *const u64,
}

#[repr(C)]
pub struct VkDescriptorSetLayoutCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub binding_count: u32,
    pub p_bindings: *const VkDescriptorSetLayoutBinding,
}

#[repr(C)]
pub struct VkPushConstantRange {
    pub stage_flags: u32,
    pub offset: u32,
    pub size: u32,
}

#[repr(C)]
pub struct VkPipelineLayoutCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub set_layout_count: u32,
    pub p_set_layouts: *const VkDescriptorSetLayout,
    pub push_constant_range_count: u32,
    pub p_push_constant_ranges: *const VkPushConstantRange,
}

#[repr(C)]
pub struct VkPipelineShaderStageCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage: u32,
    pub module: VkShaderModule,
    pub p_name: *const c_char,
    pub p_spec_info: *const c_void,
}

#[repr(C)]
pub struct VkComputePipelineCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage: VkPipelineShaderStageCreateInfo,
    pub layout: VkPipelineLayout,
    pub base_pipeline_handle: VkPipeline,
    pub base_pipeline_index: i32,
}

#[repr(C)]
pub struct VkDescriptorPoolSize {
    pub ty: u32,
    pub descriptor_count: u32,
}

#[repr(C)]
pub struct VkDescriptorPoolCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub max_sets: u32,
    pub pool_size_count: u32,
    pub p_pool_sizes: *const VkDescriptorPoolSize,
}

#[repr(C)]
pub struct VkDescriptorSetAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub descriptor_pool: VkDescriptorPool,
    pub descriptor_set_count: u32,
    pub p_set_layouts: *const VkDescriptorSetLayout,
}

#[repr(C)]
pub struct VkDescriptorBufferInfo {
    pub buffer: VkBuffer,
    pub offset: u64,
    pub range: u64,
}

#[repr(C)]
pub struct VkWriteDescriptorSet {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub dst_set: VkDescriptorSet,
    pub dst_binding: u32,
    pub dst_array_element: u32,
    pub descriptor_count: u32,
    pub descriptor_type: u32,
    pub p_image_info: *const c_void,
    pub p_buffer_info: *const VkDescriptorBufferInfo,
    pub p_texel_buffer_view: *const u64,
}

#[repr(C)]
pub struct VkCommandPoolCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_family_index: u32,
}

#[repr(C)]
pub struct VkCommandBufferAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub command_pool: VkCommandPool,
    pub level: u32,
    pub command_buffer_count: u32,
}

#[repr(C)]
pub struct VkCommandBufferBeginInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub p_inheritance: *const c_void,
}

#[repr(C)]
pub struct VkSubmitInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub wait_sem_count: u32,
    pub p_wait_sems: *const u64,
    pub p_wait_dst_stage_mask: *const u32,
    pub cmd_buf_count: u32,
    pub p_cmd_bufs: *const VkCommandBuffer,
    pub sig_sem_count: u32,
    pub p_sig_sems: *const u64,
}

#[repr(C)]
pub struct VkFenceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
}

macro_rules! vk_extern {
    ($($items:tt)*) => {
        #[cfg(feature = "rattle")]
        unsafe extern "C" { $($items)* }
        #[cfg(all(not(feature = "rattle")))]
        // On Windows the graphics driver brings the library, and only the loader's file name is known.
        #[cfg_attr(not(windows), link(name = "vulkan"))]
        #[cfg_attr(windows, link(name = "vulkan-1", kind = "raw-dylib"))]
        extern "C" { $($items)* }
    };
}

vk_extern! {
    pub fn vkCreateInstance(
        info: *const VkInstanceCreateInfo,
        alloc: *const c_void,
        out: *mut VkInstance,
    ) -> VkResult;
    pub fn vkDestroyInstance(inst: VkInstance, alloc: *const c_void);
    pub fn vkEnumeratePhysicalDevices(
        inst: VkInstance,
        count: *mut u32,
        devs: *mut VkPhysicalDevice,
    ) -> VkResult;
    pub fn vkGetPhysicalDeviceProperties(dev: VkPhysicalDevice, props: *mut u8);
    pub fn vkGetPhysicalDeviceQueueFamilyProperties(
        dev: VkPhysicalDevice,
        count: *mut u32,
        props: *mut VkQueueFamilyProperties,
    );
    pub fn vkGetPhysicalDeviceMemoryProperties(
        dev: VkPhysicalDevice,
        props: *mut VkPhysicalDeviceMemoryProperties,
    );
    pub fn vkCreateDevice(
        pdev: VkPhysicalDevice,
        info: *const VkDeviceCreateInfo,
        alloc: *const c_void,
        out: *mut VkDevice,
    ) -> VkResult;
    pub fn vkDestroyDevice(dev: VkDevice, alloc: *const c_void);
    pub fn vkGetDeviceQueue(dev: VkDevice, family: u32, idx: u32, out: *mut VkQueue);
    pub fn vkCreateBuffer(
        dev: VkDevice,
        info: *const VkBufferCreateInfo,
        alloc: *const c_void,
        out: *mut VkBuffer,
    ) -> VkResult;
    pub fn vkDestroyBuffer(dev: VkDevice, buf: VkBuffer, alloc: *const c_void);
    pub fn vkGetBufferMemoryRequirements(dev: VkDevice, buf: VkBuffer, req: *mut VkMemoryRequirements);
    pub fn vkAllocateMemory(
        dev: VkDevice,
        info: *const VkMemoryAllocateInfo,
        alloc: *const c_void,
        out: *mut VkDeviceMemory,
    ) -> VkResult;
    pub fn vkFreeMemory(dev: VkDevice, mem: VkDeviceMemory, alloc: *const c_void);
    pub fn vkBindBufferMemory(dev: VkDevice, buf: VkBuffer, mem: VkDeviceMemory, off: u64) -> VkResult;
    pub fn vkMapMemory(
        dev: VkDevice,
        mem: VkDeviceMemory,
        off: u64,
        size: u64,
        flags: u32,
        pp_data: *mut *mut u8,
    ) -> VkResult;
    pub fn vkUnmapMemory(dev: VkDevice, mem: VkDeviceMemory);
    pub fn vkCreateShaderModule(
        dev: VkDevice,
        info: *const VkShaderModuleCreateInfo,
        alloc: *const c_void,
        out: *mut VkShaderModule,
    ) -> VkResult;
    pub fn vkDestroyShaderModule(dev: VkDevice, m: VkShaderModule, alloc: *const c_void);
    pub fn vkCreateDescriptorSetLayout(
        dev: VkDevice,
        info: *const VkDescriptorSetLayoutCreateInfo,
        alloc: *const c_void,
        out: *mut VkDescriptorSetLayout,
    ) -> VkResult;
    pub fn vkDestroyDescriptorSetLayout(dev: VkDevice, l: VkDescriptorSetLayout, alloc: *const c_void);
    pub fn vkCreatePipelineLayout(
        dev: VkDevice,
        info: *const VkPipelineLayoutCreateInfo,
        alloc: *const c_void,
        out: *mut VkPipelineLayout,
    ) -> VkResult;
    pub fn vkDestroyPipelineLayout(dev: VkDevice, l: VkPipelineLayout, alloc: *const c_void);
    pub fn vkCreateComputePipelines(
        dev: VkDevice,
        cache: u64,
        count: u32,
        infos: *const VkComputePipelineCreateInfo,
        alloc: *const c_void,
        out: *mut VkPipeline,
    ) -> VkResult;
    pub fn vkDestroyPipeline(dev: VkDevice, p: VkPipeline, alloc: *const c_void);
    pub fn vkCreateDescriptorPool(
        dev: VkDevice,
        info: *const VkDescriptorPoolCreateInfo,
        alloc: *const c_void,
        out: *mut VkDescriptorPool,
    ) -> VkResult;
    pub fn vkDestroyDescriptorPool(dev: VkDevice, p: VkDescriptorPool, alloc: *const c_void);
    pub fn vkAllocateDescriptorSets(
        dev: VkDevice,
        info: *const VkDescriptorSetAllocateInfo,
        out: *mut VkDescriptorSet,
    ) -> VkResult;
    pub fn vkUpdateDescriptorSets(
        dev: VkDevice,
        write_count: u32,
        writes: *const VkWriteDescriptorSet,
        copy_count: u32,
        copies: *const c_void,
    );
    pub fn vkCreateCommandPool(
        dev: VkDevice,
        info: *const VkCommandPoolCreateInfo,
        alloc: *const c_void,
        out: *mut VkCommandPool,
    ) -> VkResult;
    pub fn vkDestroyCommandPool(dev: VkDevice, p: VkCommandPool, alloc: *const c_void);
    pub fn vkAllocateCommandBuffers(
        dev: VkDevice,
        info: *const VkCommandBufferAllocateInfo,
        out: *mut VkCommandBuffer,
    ) -> VkResult;
    pub fn vkBeginCommandBuffer(cmd: VkCommandBuffer, info: *const VkCommandBufferBeginInfo) -> VkResult;
    pub fn vkEndCommandBuffer(cmd: VkCommandBuffer) -> VkResult;
    pub fn vkCmdBindPipeline(cmd: VkCommandBuffer, bp: u32, p: VkPipeline);
    pub fn vkCmdBindDescriptorSets(
        cmd: VkCommandBuffer,
        bp: u32,
        layout: VkPipelineLayout,
        first: u32,
        set_count: u32,
        sets: *const VkDescriptorSet,
        dyn_count: u32,
        dyns: *const u32,
    );
    pub fn vkCmdPushConstants(
        cmd: VkCommandBuffer,
        layout: VkPipelineLayout,
        stages: u32,
        offset: u32,
        size: u32,
        vals: *const c_void,
    );
    pub fn vkCmdDispatch(cmd: VkCommandBuffer, x: u32, y: u32, z: u32);
    pub fn vkCreateFence(
        dev: VkDevice,
        info: *const VkFenceCreateInfo,
        alloc: *const c_void,
        out: *mut VkFence,
    ) -> VkResult;
    pub fn vkDestroyFence(dev: VkDevice, f: VkFence, alloc: *const c_void);
    pub fn vkQueueSubmit(q: VkQueue, count: u32, info: *const VkSubmitInfo, fence: VkFence) -> VkResult;
    pub fn vkWaitForFences(dev: VkDevice, count: u32, fences: *const VkFence, wait_all: u32, to: u64) -> VkResult;
}

/// Read `(device_name, device_type)` from `vkGetPhysicalDeviceProperties` (opaque 824-byte buffer).
pub unsafe fn device_info(pdev: VkPhysicalDevice) -> (String, u32) {
    let mut buf = [0u8; 1024];
    vkGetPhysicalDeviceProperties(pdev, buf.as_mut_ptr());
    let dev_type = u32::from_ne_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let name_ptr = buf.as_ptr().add(20) as *const c_char;
    let name = CStr::from_ptr(name_ptr).to_string_lossy().into_owned();
    (name, dev_type)
}

pub fn create_instance() -> Result<VkInstance, String> {
    let app = VkApplicationInfo {
        s_type: 0,
        p_next: ptr::null(),
        p_app_name: b"shader-check\0".as_ptr() as *const c_char,
        app_ver: 1,
        p_eng_name: b"aero\0".as_ptr() as *const c_char,
        eng_ver: 1,
        api_version: VK_API_VERSION_1_3,
    };
    let info = VkInstanceCreateInfo {
        s_type: 1,
        p_next: ptr::null(),
        flags: 0,
        p_app_info: &app,
        enabled_layer_count: 0,
        pp_enabled_layer_names: ptr::null(),
        enabled_ext_count: 0,
        pp_enabled_ext_names: ptr::null(),
    };
    let mut inst: VkInstance = ptr::null_mut();
    let res = unsafe { vkCreateInstance(&info, ptr::null(), &mut inst) };
    if res != 0 {
        return Err(format!("vkCreateInstance failed: {res}"));
    }
    Ok(inst)
}
