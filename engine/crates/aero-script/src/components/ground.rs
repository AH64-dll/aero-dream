//! Ground without end.
use crate::component;

component! {
    /// Ground without end: hills, mountains and so on. One in a world. `ground` commands change it, and an entity called
    /// `ground grass`, or dirt, rock, sand, snow, mud, road or river, with a material gives that part another look.
    pub struct Terrain("terrain") {
        /// Heights along one side of a square: 15, 29, 57, 113, 225 or 449. Others are rounded up.
        size: u32 = 113, 15.0..=449.0;
        /// Metres between the lowest and the highest places, about.
        height: f32 = 32.0, 1.0..=500.0;
        seed: u32 = 1;
        /// 0 hills, 1 mountains, 2 islands, 3 canyon, 4 dunes, 5 flat.
        kind: u32 = 0, 0.0..=5.0;
        /// Metres between two heights.
        cell_size: f32 = 1.0, 0.25..=16.0;
        /// Metres that can be seen.
        view_dist: f32 = 1500.0, 32.0..=8192.0;
    }
}
