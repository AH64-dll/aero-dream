//! Measures named parts of a frame on the GPU.
use crate::vk::{self, DeviceTable};
use crate::{check, Result};
use std::ffi::c_void;
use std::ptr::null;

const MOST: usize = 128;

/// Milliseconds by name, for the last frame that the GPU finished. Names may repeat.
#[derive(Default, Clone)]
pub struct Timings {
    pub zones: Vec<(&'static str, f32)>,
    /// From the first command to the last.
    pub total: f32,
}

pub(crate) struct Queries {
    pub pool: u64,
    names: Vec<&'static str>,
    any: bool,
}

impl Queries {
    pub fn new(dt: &DeviceTable, device: *mut c_void) -> Result<Self> {
        let count = MOST as u32 * 2 + 2;
        let info = vk::QueryPoolCreateInfo { query_type: vk::QUERY_TYPE_TIMESTAMP, query_count: count, ..Default::default() };
        let mut pool = 0;
        check((dt.create_query_pool)(device, &info, null(), &mut pool), "making GPU timers")?;
        (dt.reset_query_pool)(device, pool, 0, count);
        Ok(Self { pool, names: Vec::new(), any: false })
    }

    fn stamp(&self, dt: &DeviceTable, commands: *mut c_void, at: usize) {
        (dt.cmd_write_timestamp2)(commands, vk::PIPELINE_STAGE_2_ALL_COMMANDS_BIT, self.pool, at as u32);
    }

    pub fn first(&mut self, dt: &DeviceTable, commands: *mut c_void) {
        self.any = true;
        self.stamp(dt, commands, 0);
    }

    pub fn last(&self, dt: &DeviceTable, commands: *mut c_void) {
        self.stamp(dt, commands, 1);
    }

    /// Gives the zone's number, for `close`. Zones past the limit aren't measured.
    pub fn open(&mut self, dt: &DeviceTable, commands: *mut c_void, name: &'static str) -> usize {
        if self.names.len() < MOST {
            self.names.push(name);
            self.stamp(dt, commands, self.names.len() * 2);
            self.names.len()
        } else {
            0
        }
    }

    pub fn close(&self, dt: &DeviceTable, commands: *mut c_void, zone: usize) {
        if zone != 0 {
            self.stamp(dt, commands, zone * 2 + 1);
        }
    }

    pub fn collect(&mut self, dt: &DeviceTable, device: *mut c_void, tick: f32, out: &mut Timings) {
        if !self.any {
            return;
        }
        let count = self.names.len() * 2 + 2;
        let mut stamps = vec![0u64; count];
        let to = stamps.as_mut_ptr() as *mut c_void;
        let code = (dt.get_query_pool_results)(device, self.pool, 0, count as u32, count * 8, to as _, 8, vk::QUERY_RESULT_64_BIT);
        if code == vk::SUCCESS {
            let ms = |i: usize| stamps[i + 1].saturating_sub(stamps[i]) as f32 * tick / 1e6;
            out.zones.clear();
            out.zones.extend(self.names.iter().enumerate().map(|(i, name)| (*name, ms(i * 2 + 2))));
            out.total = ms(0);
        }
        (dt.reset_query_pool)(device, self.pool, 0, count as u32);
        self.names.clear();
        self.any = false;
    }
}
