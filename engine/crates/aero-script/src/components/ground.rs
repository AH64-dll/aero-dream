//! Ground without end and its edits.
use crate::component;
use aero_world::Text;

component! {
    /// Ground without end: hills, mountains and so on. One in a world. `ground` commands add `earth` entities, and an
    /// entity called `ground grass`, or dirt, rock, sand, snow, mud, road or river, with a material gives that look.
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
        /// Foliage style: empty or `detailed` for leafy trees, `simple` for classic low-poly trees.
        style: Text = Text(0);
    }

    /// One change to the ground or its plants. Its middle is the entity's `place`, so it moves, copies, animates and
    /// undoes like anything else. Changes apply sorted by `order`, then by entity.
    pub struct Earth("earth") {
        /// raise, flatten, slope, smooth, paint, road, river, clear or plant.
        how: Text = Text(0);
        /// Metres from the middle, for round changes.
        radius: f32 = 10.0, 0.1..=500.0;
        /// Metres to raise, height to flatten to, or depth for a river.
        amount: f32 = 0.0, -1000.0..=2000.0;
        /// Ground look (grass..river) or plant kind (oak, pine, birch, bush, stone, boulder, flower, grass).
        look: Text = Text(0);
        /// Width in metres, for a road or a river.
        width: f32 = 4.0, 0.5..=64.0;
        /// Offsets from `place.position` for roads and rivers, separated by `|`: `x,y,z|x,y,z`.
        points: Text = Text(0);
        /// Lower numbers apply first. Ties break by entity number.
        order: u32 = 0;
    }
}
