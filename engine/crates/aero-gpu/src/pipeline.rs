//! Compiled shaders with the little fixed state that Vulkan still wants up front.
use crate::frame::Trash;
use crate::vk;
use crate::{check, Format, Gpu, Result};
use std::ffi::{c_void, CString};
use std::ptr::null;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
    Task,
    Mesh,
}

impl Stage {
    fn bit(self) -> u32 {
        match self {
            Stage::Vertex => vk::SHADER_STAGE_VERTEX_BIT,
            Stage::Fragment => vk::SHADER_STAGE_FRAGMENT_BIT,
            Stage::Compute => vk::SHADER_STAGE_COMPUTE_BIT,
            Stage::Task => vk::SHADER_STAGE_TASK_BIT_EXT,
            Stage::Mesh => vk::SHADER_STAGE_MESH_BIT_EXT,
        }
    }
}

/// SPIR-V whose entry point is `main`.
#[derive(Clone, Copy)]
pub struct Shader<'a> {
    pub stage: Stage,
    pub code: &'a [u32],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cull {
    #[default]
    None,
    /// Triangles that turn clockwise on screen are hidden.
    Back,
    Front,
}

pub struct ComputeDesc<'a> {
    pub shader: Shader<'a>,
    /// Values for `layout(constant_id = n)`, in order from 0.
    pub constants: &'a [u32],
}

pub struct RasterDesc<'a> {
    /// A vertex shader, or a mesh shader with or without a task shader. A fragment shader is optional.
    pub shaders: &'a [Shader<'a>],
    pub colors: &'a [Format],
    pub depth: bool,
    /// Each colour is mixed as `source + target * (1 - source alpha)`.
    pub blend: bool,
    /// Adds colours, for light and fire. Wins over `blend`.
    pub add: bool,
    pub lines: bool,
    pub cull: Cull,
    pub constants: &'a [u32],
}

impl Default for RasterDesc<'_> {
    fn default() -> Self {
        Self {
            shaders: &[],
            colors: &[],
            depth: false,
            blend: false,
            add: false,
            lines: false,
            cull: Cull::None,
            constants: &[],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pipeline {
    pub(crate) handle: u64,
    pub(crate) point: i32,
}

/// Shader modules that go when this does.
struct Modules<'a> {
    gpu: &'a Gpu,
    all: Vec<u64>,
}

impl Modules<'_> {
    fn add(&mut self, shader: &Shader) -> Result<u64> {
        if shader.code.len() < 5 || shader.code[0] != 0x0723_0203 {
            return Err(format!("the {:?} shader isn't SPIR-V", shader.stage));
        }
        let info = vk::ShaderModuleCreateInfo {
            code_size: shader.code.len() * 4,
            code: shader.code.as_ptr(),
            ..Default::default()
        };
        let mut module = 0;
        let made = (self.gpu.dt.create_shader_module)(self.gpu.device, &info, null(), &mut module);
        check(made, "loading a shader")?;
        self.all.push(module);
        Ok(module)
    }
}

impl Drop for Modules<'_> {
    fn drop(&mut self) {
        for module in &self.all {
            (self.gpu.dt.destroy_shader_module)(self.gpu.device, *module, null());
        }
    }
}

struct Constants {
    entries: Vec<vk::SpecializationMapEntry>,
}

impl Constants {
    fn new(values: &[u32]) -> Self {
        let entry = |i: usize| vk::SpecializationMapEntry { constant_id: i as u32, offset: i as u32 * 4, size: 4 };
        Self { entries: (0..values.len()).map(entry).collect() }
    }
    fn info(&self, values: &[u32]) -> vk::SpecializationInfo {
        vk::SpecializationInfo {
            map_entry_count: values.len() as u32,
            map_entries: self.entries.as_ptr(),
            data_size: values.len() * 4,
            data: values.as_ptr() as *const c_void,
        }
    }
}

/// Makes pipelines from many threads at once.
pub struct Compiler<'a>(&'a Gpu);

// Sound because its two calls read only what never changes after the start: the handles, the functions and the
// layout. Vulkan guards the pipeline cache itself, and the list of what is alive has a lock.
unsafe impl Sync for Compiler<'_> {}

impl Compiler<'_> {
    pub fn compute(&self, desc: &ComputeDesc) -> Result<Pipeline> {
        self.0.compute(desc)
    }

    pub fn raster(&self, desc: &RasterDesc) -> Result<Pipeline> {
        self.0.raster(desc)
    }
}

impl Gpu {
    pub fn compiler(&self) -> Compiler<'_> {
        Compiler(self)
    }

    pub fn compute(&self, desc: &ComputeDesc) -> Result<Pipeline> {
        let mut modules = Modules { gpu: self, all: Vec::new() };
        let main = CString::new("main").map_err(|e| e.to_string())?;
        let constants = Constants::new(desc.constants);
        let special = constants.info(desc.constants);
        let stage = vk::PipelineShaderStageCreateInfo {
            stage: vk::SHADER_STAGE_COMPUTE_BIT as _,
            module: modules.add(&desc.shader)?,
            name: main.as_c_str().as_ptr(),
            specialization_info: &special,
            ..Default::default()
        };
        let info = vk::ComputePipelineCreateInfo { stage, layout: self.bindless.pipeline_layout, ..Default::default() };
        let mut handle = 0;
        let made = (self.dt.create_compute_pipelines)(self.device, self.cache, 1, &info, null(), &mut handle);
        check(made, "compiling a compute shader")?;
        self.owns(Trash::Pipeline(handle));
        Ok(Pipeline { handle, point: vk::PIPELINE_BIND_POINT_COMPUTE })
    }

    pub fn raster(&self, desc: &RasterDesc) -> Result<Pipeline> {
        let mut modules = Modules { gpu: self, all: Vec::new() };
        let main = CString::new("main").map_err(|e| e.to_string())?;
        let constants = Constants::new(desc.constants);
        let special = constants.info(desc.constants);
        let mut stages = Vec::new();
        for shader in desc.shaders {
            stages.push(vk::PipelineShaderStageCreateInfo {
                stage: shader.stage.bit() as _,
                module: modules.add(shader)?,
                name: main.as_c_str().as_ptr(),
                specialization_info: &special,
                ..Default::default()
            });
        }
        let vertex = vk::PipelineVertexInputStateCreateInfo::default();
        let topology = if desc.lines { vk::PRIMITIVE_TOPOLOGY_LINE_LIST } else { vk::PRIMITIVE_TOPOLOGY_TRIANGLE_LIST };
        let assembly = vk::PipelineInputAssemblyStateCreateInfo { topology, ..Default::default() };
        let viewport = vk::PipelineViewportStateCreateInfo { viewport_count: 1, scissor_count: 1, ..Default::default() };
        let raster = vk::PipelineRasterizationStateCreateInfo {
            cull_mode: match desc.cull {
                Cull::None => 0,
                Cull::Back => vk::CULL_MODE_BACK_BIT,
                Cull::Front => vk::CULL_MODE_FRONT_BIT,
            },
            front_face: vk::FRONT_FACE_COUNTER_CLOCKWISE,
            depth_bias_enable: 1,
            line_width: 1.0,
            ..Default::default()
        };
        let samples = vk::PipelineMultisampleStateCreateInfo { rasterization_samples: 1, ..Default::default() };
        let depth = vk::PipelineDepthStencilStateCreateInfo::default();
        let after = if desc.add { vk::BLEND_FACTOR_ONE } else { vk::BLEND_FACTOR_ONE_MINUS_SRC_ALPHA };
        let blend = vk::PipelineColorBlendAttachmentState {
            blend_enable: (desc.blend || desc.add) as u32,
            src_color_blend_factor: vk::BLEND_FACTOR_ONE,
            dst_color_blend_factor: after,
            src_alpha_blend_factor: vk::BLEND_FACTOR_ONE,
            dst_alpha_blend_factor: after,
            color_write_mask: 15,
            ..Default::default()
        };
        let blends = vec![blend; desc.colors.len()];
        let mix = vk::PipelineColorBlendStateCreateInfo {
            attachment_count: blends.len() as u32,
            attachments: blends.as_ptr(),
            ..Default::default()
        };
        let changing = [
            vk::DYNAMIC_STATE_VIEWPORT,
            vk::DYNAMIC_STATE_SCISSOR,
            vk::DYNAMIC_STATE_DEPTH_TEST_ENABLE,
            vk::DYNAMIC_STATE_DEPTH_WRITE_ENABLE,
            vk::DYNAMIC_STATE_DEPTH_COMPARE_OP,
            vk::DYNAMIC_STATE_DEPTH_BIAS,
        ];
        let dynamic = vk::PipelineDynamicStateCreateInfo {
            dynamic_state_count: changing.len() as u32,
            dynamic_states: changing.as_ptr(),
            ..Default::default()
        };
        let formats: Vec<i32> = desc.colors.iter().map(|f| f.code()).collect();
        let targets = vk::PipelineRenderingCreateInfo {
            color_attachment_count: formats.len() as u32,
            color_attachment_formats: formats.as_ptr(),
            depth_attachment_format: if desc.depth { Format::Depth.code() } else { 0 },
            ..Default::default()
        };
        let mesh = desc.shaders.iter().any(|s| s.stage == Stage::Mesh);
        let info = vk::GraphicsPipelineCreateInfo {
            next: &targets as *const _ as *const c_void,
            stage_count: stages.len() as u32,
            stages: stages.as_ptr(),
            vertex_input_state: if mesh { null() } else { &vertex },
            input_assembly_state: if mesh { null() } else { &assembly },
            viewport_state: &viewport,
            rasterization_state: &raster,
            multisample_state: &samples,
            depth_stencil_state: &depth,
            color_blend_state: &mix,
            dynamic_state: &dynamic,
            layout: self.bindless.pipeline_layout,
            ..Default::default()
        };
        let mut handle = 0;
        let made = (self.dt.create_graphics_pipelines)(self.device, self.cache, 1, &info, null(), &mut handle);
        check(made, "compiling shaders for drawing")?;
        self.owns(Trash::Pipeline(handle));
        Ok(Pipeline { handle, point: vk::PIPELINE_BIND_POINT_GRAPHICS })
    }

    /// The driver's compiled shaders, to give to `load_cache` next time.
    pub fn save_cache(&self) -> Vec<u8> {
        let mut size = 0usize;
        (self.dt.get_pipeline_cache_data)(self.device, self.cache, &mut size, std::ptr::null_mut());
        let mut bytes = vec![0u8; size];
        (self.dt.get_pipeline_cache_data)(self.device, self.cache, &mut size, bytes.as_mut_ptr() as *mut c_void as _);
        bytes.truncate(size);
        bytes
    }

    /// Starts from an earlier run's compiled shaders. The driver ignores bytes that aren't its own.
    pub fn load_cache(&mut self, bytes: &[u8]) -> Result<()> {
        let info = vk::PipelineCacheCreateInfo {
            initial_data_size: bytes.len(),
            initial_data: bytes.as_ptr() as *const c_void,
            ..Default::default()
        };
        let mut cache = 0;
        check((self.dt.create_pipeline_cache)(self.device, &info, null(), &mut cache), "reading the shader cache")?;
        (self.dt.destroy_pipeline_cache)(self.device, self.cache, null());
        self.cache = cache;
        Ok(())
    }
}
