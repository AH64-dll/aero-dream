//! Compiles GLSL with `aero-shader`, runs on every Vulkan GPU, and compares vs CPU interpreter.
mod vk;

use aero_shader::{compile_simple, interp, validate, Stage};
use std::ffi::c_char;
use std::ptr;

const SAXPY_GLSL: &str = r#"
#version 460
layout(local_size_x = 64) in;
layout(push_constant) uniform Push {
    uint count;
    float alpha;
} pc;
layout(set = 0, binding = 0, std430) readonly buffer InA { float a[]; };
layout(set = 0, binding = 1, std430) readonly buffer InB { float b[]; };
layout(set = 0, binding = 2, std430) writeonly buffer Out { float y[]; };
void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i < pc.count) {
        y[i] = pc.alpha * a[i] + b[i];
    }
}
"#;

const CTRL_GLSL: &str = r#"
#version 460
layout(local_size_x = 32) in;
layout(set = 0, binding = 0, std430) readonly buffer In { uint xs[]; };
layout(set = 0, binding = 1, std430) writeonly buffer Out { uint ys[]; };
void step_val(inout uint v, uint mode) {
    switch (mode) {
        case 0u: v = v * 3u + 1u; break;
        case 1u: v = v ^ 0x5au; break;
        default: v = v + 7u; break;
    }
}
void main() {
    uint i = gl_GlobalInvocationID.x;
    uint acc = xs[i];
    for (uint k = 0u; k < 4u; k++) step_val(acc, (i + k) & 3u);
    ys[i] = acc;
}
"#;

fn main() {
    if let Err(e) = run() {
        eprintln!("shader-check failed: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let saxpy = compile_simple(SAXPY_GLSL, "saxpy.comp", Stage::Compute).map_err(|d| d.to_string())?;
    validate(&saxpy.spirv).map_err(|e| e.join("\n"))?;
    let ctrl = compile_simple(CTRL_GLSL, "ctrl.comp", Stage::Compute).map_err(|d| d.to_string())?;
    validate(&ctrl.spirv).map_err(|e| e.join("\n"))?;

    let n = 256u32;
    let alpha = 2.5f32;
    let a: Vec<f32> = (0..n).map(|i| (i as f32) * 0.25 - 10.0).collect();
    let b: Vec<f32> = (0..n).map(|i| ((i * 7) % 19) as f32 * 0.5).collect();
    let mut pc = Vec::new();
    pc.extend_from_slice(&n.to_le_bytes());
    pc.extend_from_slice(&alpha.to_le_bytes());

    let mut cpu_env = interp::DispatchEnv::new();
    cpu_env.write_f32s(0, 0, &a);
    cpu_env.write_f32s(0, 1, &b);
    cpu_env.write_f32s(0, 2, &vec![0.0f32; n as usize]);
    cpu_env.push_constants = pc.clone();
    interp::run_compute(&saxpy.spirv, [4, 1, 1], &mut cpu_env)?;
    let cpu_saxpy = cpu_env.read_f32s(0, 2);

    let xs: Vec<u32> = (0..n).map(|i| i * 31 + 5).collect();
    let mut cpu_env2 = interp::DispatchEnv::new();
    cpu_env2.write_u32s(0, 0, &xs);
    cpu_env2.write_u32s(0, 1, &vec![0u32; n as usize]);
    interp::run_compute(&ctrl.spirv, [8, 1, 1], &mut cpu_env2)?;
    let cpu_ctrl = cpu_env2.read_u32s(0, 1);

    let inst = vk::create_instance()?;
    let mut count = 0u32;
    unsafe { vk::vkEnumeratePhysicalDevices(inst, &mut count, ptr::null_mut()) };
    if count == 0 {
        unsafe { vk::vkDestroyInstance(inst, ptr::null()) };
        return Err("no Vulkan physical devices found".into());
    }
    let mut pdevs = vec![ptr::null_mut(); count as usize];
    unsafe { vk::vkEnumeratePhysicalDevices(inst, &mut count, pdevs.as_mut_ptr()) };

    let mut checked = 0usize;
    for pdev in pdevs {
        let (name, dev_type) = unsafe { vk::device_info(pdev) };
        let kind = match dev_type {
            1 => "integrated",
            2 => "discrete",
            4 => "cpu",
            _ => "other",
        };
        let a_bytes = f32s_to_bytes(&a);
        let b_bytes = f32s_to_bytes(&b);
        let out_empty = vec![0u8; (n * 4) as usize];
        let gpu_out = run_compute_on_device(
            pdev,
            &saxpy.spirv,
            &[&a_bytes, &b_bytes, &out_empty],
            &pc,
            [4, 1, 1],
        )?;
        let gpu_saxpy = bytes_to_f32s(&gpu_out[2]);
        for i in 0..n as usize {
            if (gpu_saxpy[i] - cpu_saxpy[i]).abs() > 1e-4 {
                return Err(format!("{name}: saxpy[{i}] gpu={} cpu={}", gpu_saxpy[i], cpu_saxpy[i]));
            }
        }
        let x_bytes = u32s_to_bytes(&xs);
        let gpu_out2 = run_compute_on_device(
            pdev,
            &ctrl.spirv,
            &[&x_bytes, &out_empty],
            &[],
            [8, 1, 1],
        )?;
        let gpu_ctrl = bytes_to_u32s(&gpu_out2[1]);
        for i in 0..n as usize {
            if gpu_ctrl[i] != cpu_ctrl[i] {
                return Err(format!("{name}: ctrl[{i}] gpu={} cpu={}", gpu_ctrl[i], cpu_ctrl[i]));
            }
        }
        println!("PASS [{kind:<10}] {name} (saxpy + ctrl match CPU interpreter)");
        checked += 1;
    }
    unsafe { vk::vkDestroyInstance(inst, ptr::null()) };
    println!("shader-check: {checked} device(s) verified");
    Ok(())
}

fn run_compute_on_device(
    pdev: vk::VkPhysicalDevice,
    spirv: &[u32],
    buffers: &[&[u8]],
    push: &[u8],
    groups: [u32; 3],
) -> Result<Vec<Vec<u8>>, String> {
    let mut qcount = 0u32;
    unsafe { vk::vkGetPhysicalDeviceQueueFamilyProperties(pdev, &mut qcount, ptr::null_mut()) };
    let mut qprops = vec![
        vk::VkQueueFamilyProperties {
            queue_flags: 0,
            queue_count: 0,
            timestamp_valid_bits: 0,
            min_image_transfer_granularity: [0; 3],
        };
        qcount as usize
    ];
    unsafe { vk::vkGetPhysicalDeviceQueueFamilyProperties(pdev, &mut qcount, qprops.as_mut_ptr()) };
    let qfam = qprops
        .iter()
        .position(|q| q.queue_flags & vk::VK_QUEUE_COMPUTE_BIT != 0)
        .ok_or("no compute queue")? as u32;

    let prio = 1.0f32;
    let qci = vk::VkDeviceQueueCreateInfo {
        s_type: 2,
        p_next: ptr::null(),
        flags: 0,
        queue_family_index: qfam,
        queue_count: 1,
        p_queue_priorities: &prio,
    };
    let dci = vk::VkDeviceCreateInfo {
        s_type: 3,
        p_next: ptr::null(),
        flags: 0,
        queue_create_info_count: 1,
        p_queue_create_infos: &qci,
        enabled_layer_count: 0,
        pp_enabled_layer_names: ptr::null(),
        enabled_ext_count: 0,
        pp_enabled_ext_names: ptr::null(),
        p_enabled_features: ptr::null(),
    };
    let mut dev: vk::VkDevice = ptr::null_mut();
    let res = unsafe { vk::vkCreateDevice(pdev, &dci, ptr::null(), &mut dev) };
    if res != 0 {
        return Err(format!("vkCreateDevice failed: {res}"));
    }
    let mut queue: vk::VkQueue = ptr::null_mut();
    unsafe { vk::vkGetDeviceQueue(dev, qfam, 0, &mut queue) };

    let mut mem_props = vk::VkPhysicalDeviceMemoryProperties {
        memory_type_count: 0,
        memory_types: [vk::VkMemoryType { property_flags: 0, heap_index: 0 }; 32],
        memory_heap_count: 0,
        memory_heaps: [vk::VkMemoryHeap { size: 0, flags: 0 }; 16],
    };
    unsafe { vk::vkGetPhysicalDeviceMemoryProperties(pdev, &mut mem_props) };

    let mut vk_bufs = Vec::new();
    let mut vk_mems = Vec::new();
    for data in buffers {
        let bci = vk::VkBufferCreateInfo {
            s_type: 12,
            p_next: ptr::null(),
            flags: 0,
            size: data.len() as u64,
            usage: vk::VK_BUFFER_USAGE_STORAGE_BUFFER_BIT,
            sharing_mode: 0,
            queue_family_index_count: 0,
            p_queue_family_indices: ptr::null(),
        };
        let mut buf = 0u64;
        if unsafe { vk::vkCreateBuffer(dev, &bci, ptr::null(), &mut buf) } != 0 {
            return Err("vkCreateBuffer failed".into());
        }
        let mut req = vk::VkMemoryRequirements { size: 0, alignment: 0, memory_type_bits: 0 };
        unsafe { vk::vkGetBufferMemoryRequirements(dev, buf, &mut req) };
        let want = vk::VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | vk::VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        let mem_idx = (0..mem_props.memory_type_count)
            .find(|&i| (req.memory_type_bits & (1 << i)) != 0 && (mem_props.memory_types[i as usize].property_flags & want) == want)
            .ok_or("no host-coherent memory type")?;
        let mai = vk::VkMemoryAllocateInfo {
            s_type: 5,
            p_next: ptr::null(),
            allocation_size: req.size,
            memory_type_index: mem_idx,
        };
        let mut mem = 0u64;
        if unsafe { vk::vkAllocateMemory(dev, &mai, ptr::null(), &mut mem) } != 0 {
            return Err("vkAllocateMemory failed".into());
        }
        unsafe {
            vk::vkBindBufferMemory(dev, buf, mem, 0);
            let mut p: *mut u8 = ptr::null_mut();
            vk::vkMapMemory(dev, mem, 0, data.len() as u64, 0, &mut p);
            ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            vk::vkUnmapMemory(dev, mem);
        }
        vk_bufs.push(buf);
        vk_mems.push(mem);
    }

    let bindings: Vec<vk::VkDescriptorSetLayoutBinding> = (0..buffers.len() as u32)
        .map(|i| vk::VkDescriptorSetLayoutBinding {
            binding: i,
            descriptor_type: vk::VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
            descriptor_count: 1,
            stage_flags: vk::VK_SHADER_STAGE_COMPUTE_BIT,
            p_immutable_samplers: ptr::null(),
        })
        .collect();
    let dsl_ci = vk::VkDescriptorSetLayoutCreateInfo {
        s_type: 32,
        p_next: ptr::null(),
        flags: 0,
        binding_count: bindings.len() as u32,
        p_bindings: bindings.as_ptr(),
    };
    let mut dsl = 0u64;
    unsafe { vk::vkCreateDescriptorSetLayout(dev, &dsl_ci, ptr::null(), &mut dsl) };

    let pc_range = vk::VkPushConstantRange {
        stage_flags: vk::VK_SHADER_STAGE_COMPUTE_BIT,
        offset: 0,
        size: push.len() as u32,
    };
    let pl_ci = vk::VkPipelineLayoutCreateInfo {
        s_type: 30,
        p_next: ptr::null(),
        flags: 0,
        set_layout_count: 1,
        p_set_layouts: &dsl,
        push_constant_range_count: if push.is_empty() { 0 } else { 1 },
        p_push_constant_ranges: if push.is_empty() { ptr::null() } else { &pc_range },
    };
    let mut pl = 0u64;
    unsafe { vk::vkCreatePipelineLayout(dev, &pl_ci, ptr::null(), &mut pl) };

    let sm_ci = vk::VkShaderModuleCreateInfo {
        s_type: 16,
        p_next: ptr::null(),
        flags: 0,
        code_size: spirv.len() * 4,
        p_code: spirv.as_ptr(),
    };
    let mut sm = 0u64;
    if unsafe { vk::vkCreateShaderModule(dev, &sm_ci, ptr::null(), &mut sm) } != 0 {
        return Err("vkCreateShaderModule failed".into());
    }
    let cp_ci = vk::VkComputePipelineCreateInfo {
        s_type: 29,
        p_next: ptr::null(),
        flags: 0,
        stage: vk::VkPipelineShaderStageCreateInfo {
            s_type: 18,
            p_next: ptr::null(),
            flags: 0,
            stage: vk::VK_SHADER_STAGE_COMPUTE_BIT,
            module: sm,
            p_name: b"main\0".as_ptr() as *const c_char,
            p_spec_info: ptr::null(),
        },
        layout: pl,
        base_pipeline_handle: 0,
        base_pipeline_index: -1,
    };
    let mut pipe = 0u64;
    if unsafe { vk::vkCreateComputePipelines(dev, 0, 1, &cp_ci, ptr::null(), &mut pipe) } != 0 {
        return Err("vkCreateComputePipelines failed".into());
    }

    let pool_sz = vk::VkDescriptorPoolSize {
        ty: vk::VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
        descriptor_count: buffers.len() as u32,
    };
    let dp_ci = vk::VkDescriptorPoolCreateInfo {
        s_type: 33,
        p_next: ptr::null(),
        flags: 0,
        max_sets: 1,
        pool_size_count: 1,
        p_pool_sizes: &pool_sz,
    };
    let mut dpool = 0u64;
    unsafe { vk::vkCreateDescriptorPool(dev, &dp_ci, ptr::null(), &mut dpool) };
    let ds_ai = vk::VkDescriptorSetAllocateInfo {
        s_type: 34,
        p_next: ptr::null(),
        descriptor_pool: dpool,
        descriptor_set_count: 1,
        p_set_layouts: &dsl,
    };
    let mut ds = 0u64;
    unsafe { vk::vkAllocateDescriptorSets(dev, &ds_ai, &mut ds) };

    let binfos: Vec<vk::VkDescriptorBufferInfo> = vk_bufs
        .iter()
        .zip(buffers)
        .map(|(&buf, data)| vk::VkDescriptorBufferInfo { buffer: buf, offset: 0, range: data.len() as u64 })
        .collect();
    let writes: Vec<vk::VkWriteDescriptorSet> = binfos
        .iter()
        .enumerate()
        .map(|(i, bi)| vk::VkWriteDescriptorSet {
            s_type: 35,
            p_next: ptr::null(),
            dst_set: ds,
            dst_binding: i as u32,
            dst_array_element: 0,
            descriptor_count: 1,
            descriptor_type: vk::VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
            p_image_info: ptr::null(),
            p_buffer_info: bi,
            p_texel_buffer_view: ptr::null(),
        })
        .collect();
    unsafe { vk::vkUpdateDescriptorSets(dev, writes.len() as u32, writes.as_ptr(), 0, ptr::null()) };

    let cpool_ci = vk::VkCommandPoolCreateInfo { s_type: 39, p_next: ptr::null(), flags: 0, queue_family_index: qfam };
    let mut cpool = 0u64;
    unsafe { vk::vkCreateCommandPool(dev, &cpool_ci, ptr::null(), &mut cpool) };
    let cmd_ai = vk::VkCommandBufferAllocateInfo {
        s_type: 40,
        p_next: ptr::null(),
        command_pool: cpool,
        level: vk::VK_COMMAND_BUFFER_LEVEL_PRIMARY,
        command_buffer_count: 1,
    };
    let mut cmd: vk::VkCommandBuffer = ptr::null_mut();
    unsafe { vk::vkAllocateCommandBuffers(dev, &cmd_ai, &mut cmd) };
    let begin = vk::VkCommandBufferBeginInfo {
        s_type: 42,
        p_next: ptr::null(),
        flags: vk::VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
        p_inheritance: ptr::null(),
    };
    unsafe {
        vk::vkBeginCommandBuffer(cmd, &begin);
        vk::vkCmdBindPipeline(cmd, vk::VK_PIPELINE_BIND_POINT_COMPUTE, pipe);
        vk::vkCmdBindDescriptorSets(cmd, vk::VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, 1, &ds, 0, ptr::null());
        if !push.is_empty() {
            vk::vkCmdPushConstants(cmd, pl, vk::VK_SHADER_STAGE_COMPUTE_BIT, 0, push.len() as u32, push.as_ptr() as *const _);
        }
        vk::vkCmdDispatch(cmd, groups[0], groups[1], groups[2]);
        vk::vkEndCommandBuffer(cmd);
    }

    let fci = vk::VkFenceCreateInfo { s_type: 8, p_next: ptr::null(), flags: 0 };
    let mut fence = 0u64;
    unsafe { vk::vkCreateFence(dev, &fci, ptr::null(), &mut fence) };
    let sub = vk::VkSubmitInfo {
        s_type: 4,
        p_next: ptr::null(),
        wait_sem_count: 0,
        p_wait_sems: ptr::null(),
        p_wait_dst_stage_mask: ptr::null(),
        cmd_buf_count: 1,
        p_cmd_bufs: &cmd,
        sig_sem_count: 0,
        p_sig_sems: ptr::null(),
    };
    unsafe {
        vk::vkQueueSubmit(queue, 1, &sub, fence);
        vk::vkWaitForFences(dev, 1, &fence, 1, 5_000_000_000);
    }

    let mut results = Vec::with_capacity(buffers.len());
    for (i, &mem) in vk_mems.iter().enumerate() {
        let len = buffers[i].len();
        let mut dst = vec![0u8; len];
        unsafe {
            let mut p: *mut u8 = ptr::null_mut();
            vk::vkMapMemory(dev, mem, 0, len as u64, 0, &mut p);
            ptr::copy_nonoverlapping(p, dst.as_mut_ptr(), len);
            vk::vkUnmapMemory(dev, mem);
        }
        results.push(dst);
    }

    unsafe {
        vk::vkDestroyFence(dev, fence, ptr::null());
        vk::vkDestroyCommandPool(dev, cpool, ptr::null());
        vk::vkDestroyDescriptorPool(dev, dpool, ptr::null());
        vk::vkDestroyPipeline(dev, pipe, ptr::null());
        vk::vkDestroyShaderModule(dev, sm, ptr::null());
        vk::vkDestroyPipelineLayout(dev, pl, ptr::null());
        vk::vkDestroyDescriptorSetLayout(dev, dsl, ptr::null());
        for (&b, &m) in vk_bufs.iter().zip(&vk_mems) {
            vk::vkDestroyBuffer(dev, b, ptr::null());
            vk::vkFreeMemory(dev, m, ptr::null());
        }
        vk::vkDestroyDevice(dev, ptr::null());
    }
    Ok(results)
}

fn f32s_to_bytes(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for &x in v { b.extend_from_slice(&x.to_le_bytes()); }
    b
}
fn bytes_to_f32s(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
fn u32s_to_bytes(v: &[u32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for &x in v { b.extend_from_slice(&x.to_le_bytes()); }
    b
}
fn bytes_to_u32s(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
