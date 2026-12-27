//! What rays run through: a structure for the triangles of each mesh, and one over all instances.
use crate::frame::Trash;
use crate::vk;
use crate::{check, Buffer, Commands, Gpu, Memory, Result};
use std::ptr::null;

#[derive(Clone, Copy, Debug)]
pub enum Geometry {
    /// Three floats at the start of each vertex, and three 32-bit numbers for each triangle.
    Triangles { vertices: u64, stride: u32, vertex_count: u32, corners: u64, count: u32 },
    /// The address of `Instance`s.
    Instances { data: u64, count: u32 },
}

/// One thing in the structure that covers the scene.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// The first three rows of its matrix.
    pub rows: [[f32; 4]; 3],
    /// 24 bits that the shader reads back, and 8 bits that a ray's mask has to meet.
    pub number_mask: u32,
    /// The low 24 bits have no use for ray queries. Above them are flags.
    pub flags: u32,
    pub structure: u64,
}

impl Instance {
    /// Like `FLAGS`, but the shader is asked at every triangle whether there is a hole.
    pub const HOLED: u32 = (vk::GEOMETRY_INSTANCE_FORCE_NO_OPAQUE_BIT_KHR | vk::GEOMETRY_INSTANCE_TRIANGLE_FACING_CULL_DISABLE_BIT_KHR) << 24;
    /// Backs are hit like fronts, and nothing is looked through.
    pub const FLAGS: u32 = (vk::GEOMETRY_INSTANCE_FORCE_OPAQUE_BIT_KHR | vk::GEOMETRY_INSTANCE_TRIANGLE_FACING_CULL_DISABLE_BIT_KHR) << 24;
}

#[derive(Clone, Copy, Debug)]
pub struct Structure {
    /// What `accelerationStructureEXT` and `Instance` take.
    pub address: u64,
    handle: u64,
    /// Those that were built together lie in the buffer of the first.
    buffer: Option<Buffer>,
}

/// What structures are for.
#[derive(Clone, Copy, PartialEq)]
pub enum Build<'a> {
    /// They stay as they are.
    Still,
    /// Made anew for each picture.
    Quick,
    /// Their triangles stay the same ones and only move. Where it says true, the structure that is there follows them,
    /// which is many times cheaper than a new one. It gets slower to use the farther they go.
    Moving(&'a [bool]),
}

/// Enough for every known device.
const ALIGN: u64 = 256;

impl Geometry {
    fn parts(&self) -> (vk::AccelerationStructureGeometryKHR, i32, u32) {
        let mut out = vk::AccelerationStructureGeometryKHR { flags: vk::GEOMETRY_OPAQUE_BIT_KHR, ..Default::default() };
        let place = out.geometry.as_mut_ptr();
        // The union in the C header is as large as its largest part, which is the one for triangles.
        match *self {
            Geometry::Triangles { vertices, stride, vertex_count, corners, count } => {
                out.geometry_type = vk::GEOMETRY_TYPE_TRIANGLES_KHR;
                let data = vk::AccelerationStructureGeometryTrianglesDataKHR {
                    vertex_format: vk::FORMAT_R32G32B32_SFLOAT,
                    vertex_data: vertices,
                    vertex_stride: stride as u64,
                    max_vertex: vertex_count.saturating_sub(1),
                    index_type: vk::INDEX_TYPE_UINT32,
                    index_data: corners,
                    ..Default::default()
                };
                const { assert!(std::mem::size_of::<vk::AccelerationStructureGeometryTrianglesDataKHR>() == 64) };
                unsafe { place.cast::<vk::AccelerationStructureGeometryTrianglesDataKHR>().write(data) };
                (out, vk::ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR, count)
            }
            Geometry::Instances { data, count } => {
                out.geometry_type = vk::GEOMETRY_TYPE_INSTANCES_KHR;
                let data = vk::AccelerationStructureGeometryInstancesDataKHR { data, ..Default::default() };
                unsafe { place.cast::<vk::AccelerationStructureGeometryInstancesDataKHR>().write(data) };
                (out, vk::ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR, count)
            }
        }
    }
}

impl Gpu {
    pub fn destroy_structure(&mut self, old: Structure) {
        self.discard_structure(old.handle);
        old.buffer.iter().for_each(|b| self.destroy_buffer(b));
    }

    fn structure(&mut self, kind: i32, size: u64) -> Result<Structure> {
        let buffer = self.buffer(size, Memory::Gpu)?;
        let out = self.structure_in(&buffer, 0, kind, size)?;
        Ok(Structure { buffer: Some(buffer), ..out })
    }

    fn structure_in(&mut self, buffer: &Buffer, offset: u64, kind: i32, size: u64) -> Result<Structure> {
        let info = vk::AccelerationStructureCreateInfoKHR { buffer: buffer.handle, offset, size, kind, ..Default::default() };
        let mut handle = 0;
        check((self.dt.create_acceleration_structure_khr)(self.device, &info, null(), &mut handle), "making a ray structure")?;
        self.owns(Trash::Structure(handle));
        let info = vk::AccelerationStructureDeviceAddressInfoKHR { acceleration_structure: handle, ..Default::default() };
        let address = (self.dt.get_acceleration_structure_device_address_khr)(self.device, &info);
        Ok(Structure { address, handle, buffer: None })
    }
}

impl Commands<'_> {
    /// Building structures, as a stage for `barrier`.
    pub const RAYS: u64 = vk::PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR;

    /// Builds many that stay as they are, side by side. They have to be destroyed together.
    pub fn build_set(&mut self, list: &[Geometry]) -> Result<Vec<Structure>> {
        let flags = vk::BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR;
        let parts: Vec<_> = list.iter().map(|g| g.parts()).collect();
        let mut infos = Vec::with_capacity(list.len());
        let mut places = Vec::with_capacity(list.len());
        let (mut room, mut scratch) = (0u64, 0u64);
        for (geometry, kind, count) in &parts {
            let mut info = vk::AccelerationStructureBuildGeometryInfoKHR {
                kind: *kind,
                flags,
                mode: vk::BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR,
                geometry_count: 1,
                geometries: geometry,
                ..Default::default()
            };
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            let way = vk::ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR;
            (self.gpu.dt.get_acceleration_structure_build_sizes_khr)(self.gpu.device, way, &info, count, &mut sizes);
            places.push((room, sizes.acceleration_structure_size));
            info.scratch_data = scratch;
            room += sizes.acceleration_structure_size.next_multiple_of(ALIGN);
            scratch += sizes.build_scratch_size.next_multiple_of(ALIGN);
            infos.push(info);
        }
        if infos.is_empty() {
            return Ok(Vec::new());
        }
        let buffer = self.gpu.buffer(room, Memory::Gpu)?;
        let mut out = Vec::with_capacity(list.len());
        for ((offset, size), info) in places.iter().zip(&mut infos) {
            let new = self.gpu.structure_in(&buffer, *offset, info.kind, *size)?;
            info.dst_acceleration_structure = new.handle;
            out.push(new);
        }
        out[0].buffer = Some(buffer);
        self.start_builds(&mut infos, &parts, scratch)?;
        Ok(out)
    }

    /// Builds each from its geometry. One that is there already is used again if it is large enough. Put barriers around it: for what it reads, and for who uses it.
    pub fn build(&mut self, list: &mut [(Geometry, Option<Structure>)], how: Build) -> Result<()> {
        if list.is_empty() {
            return Ok(());
        }
        let (flags, follow): (_, &[bool]) = match how {
            Build::Still => (vk::BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR, &[]),
            Build::Quick => (vk::BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_BUILD_BIT_KHR, &[]),
            Build::Moving(follow) => (vk::BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_BUILD_BIT_KHR | vk::BUILD_ACCELERATION_STRUCTURE_ALLOW_UPDATE_BIT_KHR, follow),
        };
        let parts: Vec<_> = list.iter().map(|l| l.0.parts()).collect();
        let mut infos = Vec::with_capacity(list.len());
        let mut scratch = 0u64;
        for (i, ((_, there), (geometry, kind, count))) in list.iter_mut().zip(&parts).enumerate() {
            let mut info = vk::AccelerationStructureBuildGeometryInfoKHR {
                kind: *kind,
                flags,
                mode: vk::BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR,
                geometry_count: 1,
                geometries: geometry,
                ..Default::default()
            };
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            let way = vk::ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR;
            (self.gpu.dt.get_acceleration_structure_build_sizes_khr)(self.gpu.device, way, &info, count, &mut sizes);
            let needs = sizes.acceleration_structure_size;
            let mut room = sizes.build_scratch_size;
            if there.is_none_or(|s| s.buffer.is_none_or(|b| b.size < needs)) {
                if let Some(old) = there.take() {
                    self.gpu.destroy_structure(old);
                }
                // A little more for scenes, which grow.
                *there = Some(self.gpu.structure(*kind, if how == Build::Quick { needs + needs / 2 } else { needs })?);
            } else if let (Some(old), Some(true)) = (&there, follow.get(i)) {
                info.mode = vk::BUILD_ACCELERATION_STRUCTURE_MODE_UPDATE_KHR;
                info.src_acceleration_structure = old.handle;
                room = sizes.update_scratch_size;
            }
            info.dst_acceleration_structure = there.map_or(0, |s| s.handle);
            info.scratch_data = scratch;
            scratch += room.next_multiple_of(ALIGN);
            infos.push(info);
        }
        self.start_builds(&mut infos, &parts, scratch)
    }

    /// Large lists go in groups that use the same room one after the other.
    fn start_builds(&mut self, infos: &mut [vk::AccelerationStructureBuildGeometryInfoKHR], parts: &[(vk::AccelerationStructureGeometryKHR, i32, u32)], scratch: u64) -> Result<()> {
        const MOST: u64 = 64 << 20;
        let ends: Vec<u64> = infos.iter().skip(1).map(|i| i.scratch_data).chain([scratch]).collect();
        // Where each group starts, and what the largest needs.
        let (mut firsts, mut most) = (vec![0], 0);
        let mut from = 0;
        for (i, end) in ends.iter().enumerate() {
            if end - from > MOST && i > firsts[firsts.len() - 1] {
                from = infos[i].scratch_data;
                firsts.push(i);
            }
            most = most.max(end - from);
        }
        let start = self.gpu.scratch(most + ALIGN)?.next_multiple_of(ALIGN);
        let ranges: Vec<_> = parts.iter().map(|p| vk::AccelerationStructureBuildRangeInfoKHR { primitive_count: p.2, ..Default::default() }).collect();
        let pointers: Vec<*const _> = ranges.iter().map(|r| r as *const _).collect();
        for (n, first) in firsts.iter().enumerate() {
            let group = *first..firsts.get(n + 1).copied().unwrap_or(infos.len());
            let from = infos[*first].scratch_data;
            infos[group.clone()].iter_mut().for_each(|i| i.scratch_data = i.scratch_data - from + start);
            // Two builds must not write the same room at once.
            self.barrier(Self::RAYS, Self::RAYS);
            let (infos, pointers) = (&infos[group.clone()], &pointers[group]);
            (self.gpu.dt.cmd_build_acceleration_structures_khr)(self.list, infos.len() as u32, infos.as_ptr(), pointers.as_ptr());
        }
        Ok(())
    }
}
