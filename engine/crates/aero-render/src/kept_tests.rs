use super::*;
use aero_gpu::Memory;
use crate::things::tests::{change, world, Dice};
use crate::{Eye, Targets};
use std::collections::BTreeMap;

/// Everything about one part that is drawn, without the numbers of places in lists.
type Seen = (Rows, f32, u32, MaterialData, u64, Vec<(u32, u32)>, Option<([[f32; 4]; 3], u32, u64)>);

fn seen(kept: &Kept) -> BTreeMap<(Entity, u32), Vec<Seen>> {
    let mut chunks: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    for chunk in kept.chunks.all.iter().filter(|c| c.count > 0) {
        chunks.entry(chunk.instance).or_default().push((chunk.first, chunk.count));
    }
    // A thing without a size isn't in the list if it bends.
    let rays: BTreeMap<u32, _> = kept.rays.all.iter().filter(|r| r.structure != 0).map(|r| (r.number_mask & 0xff_ffff, (r.rows, r.flags, r.structure))).collect();
    let mut out: BTreeMap<_, Vec<Seen>> = BTreeMap::new();
    for (i, instance) in kept.instances.all.iter().enumerate() {
        let Some(chunks) = chunks.remove(&(i as u32)) else {
            assert!(!rays.contains_key(&(i as u32)), "rays hit what isn't drawn");
            continue;
        };
        let mesh = &kept.meshes.all[instance.mesh as usize];
        assert_eq!(kept.owners[i].index, instance.entity);
        out.entry((kept.owners[i], 0)).or_default().push((instance.rows, instance.size, instance.flags, kept.materials.all[instance.material as usize], mesh.clusters, chunks, rays.get(&(i as u32)).copied()));
    }
    assert!(chunks.is_empty(), "clusters of nothing");
    out
}

fn two_pieces() -> aero_cluster::Shape {
    let mut shape = aero_cluster::shapes::make("box").unwrap();
    let count = shape.positions.len() as u32;
    shape.positions.extend_from_within(..);
    shape.normals.extend_from_within(..);
    shape.uvs.extend_from_within(..);
    shape.triangles.extend_from_within(..);
    let half = shape.triangles.len() / 2;
    shape.triangles[half..].iter_mut().flatten().for_each(|v| *v += count);
    shape.joints = (0..count * 2).map(|v| [(v / count) as u16, 0, 0, 0]).collect();
    shape.weights = vec![aero_math::Vec4::new(1.0, 0.0, 0.0, 0.0); count as usize * 2];
    shape
}

fn is_on_gpu<T: Copy>(gpu: &mut Gpu, shelf: &Shelf<T>, name: &str) {
    let Some(from) = shelf.buffer.as_ref().filter(|_| !shelf.all.is_empty()) else { return };
    let words = shelf.all.len() * std::mem::size_of::<T>() / 4;
    let to = gpu.buffer((words as u64 * 4).max(16), Memory::Readback).unwrap();
    gpu.now(|c| {
        c.barrier(Commands::ALL, Commands::COPY);
        c.copy_buffer(from, &to, words as u64 * 4);
        Ok(())
    }).unwrap();
    let there: Vec<u32> = to.read(0, words);
    let here = unsafe { std::slice::from_raw_parts(shelf.all.as_ptr() as *const u32, words) };
    assert!(there == here, "the GPU has other {name}");
    gpu.destroy_buffer(&to);
}

/// A view that follows draws the same as one that has just begun, and the GPU knows it.
#[test]
fn following_draws_the_same() {
    let mut gpu = match Gpu::new(&aero_gpu::Options { validate: std::env::var("AERO_VALIDATE").is_ok(), ..Default::default() }) { Ok(gpu) => gpu, Err(why) => {
        println!("no GPU to test with: {why}");
        return;
    }};
    // Cargo and Rattle start tests in different folders.
    let shaders = ["shaders", "../../shaders"].into_iter().map(std::path::Path::new).find(|p| p.join("render").is_dir()).expect("no shaders");
    let mut r = Renderer::new(&mut gpu, shaders).unwrap();
    let mut targets = Targets::new(&mut gpu, [32, 32], 1.0).unwrap();
    let (mut world, mut dice, mut scene) = (world(), Dice(3), Scene::new());
    // Unknown ones are never drawn.
    let shapes = ["box", "plane", "nothing", "chair", "lamp"];
    r.library.put("pieces", &two_pieces()).unwrap();
    let mut broken: BTreeMap<Entity, [Vec3; 2]> = BTreeMap::new();
    let (mut turns, mut pieces) = (0, 0);
    // A processor that plays a graphics card takes a second for each picture with everything in it.
    let rounds = if gpu.is_processor { 12 } else { 400 };
    for round in 0..rounds {
        for _ in 0..dice.below(3) {
            for _ in 0..dice.below(7) {
                change(&mut world, &mut dice, 60, &shapes);
            }
            let follows = dice.below(4) != 0;
            world.tick += follows as u64;
            scene.update(&world, 0.02);
            let lucky = Entity { index: dice.below(60), generation: 1 };
            match dice.below(12) {
                0 | 1 => drop(broken.insert(lucky, [Vec3::ZERO; 2])),
                2 => drop(broken.pop_first()),
                _ => {}
            }
            for place in broken.values_mut().flatten() {
                place.x += dice.below(4).saturating_sub(2) as f32;
            }
            broken.retain(|e, _| world.is_alive(*e));
            let list = broken.iter().map(|(e, at)| (*e, "pieces".to_string(), at.iter().map(|p| (aero_math::Quat::IDENTITY, *p)).collect()));
            r.library.set_broken(list, follows);
        }
        if round % 20 == 19 {
            r.stock_changes += 1;
        }
        let part = dice.below(3) as f32 * 0.5;
        let mut draw = |gpu: &mut Gpu, targets: &mut Targets| {
            let mut c = gpu.begin().unwrap();
            r.draw(&mut c, targets, &scene, &Eye::default_view(), part, 0.02).unwrap();
            c.submit().unwrap();
        };
        draw(&mut gpu, &mut targets);
        let mut fresh = Targets::new(&mut gpu, [32, 32], 1.0).unwrap();
        draw(&mut gpu, &mut fresh);
        let kept = &targets.kept;
        assert_eq!(seen(kept), seen(&fresh.kept), "round {round}");
        assert_eq!(kept.clusters, fresh.kept.clusters);
        pieces += kept.scattered.len();
        assert_eq!(kept.chunks.all.iter().map(|c| c.count).sum::<u32>(), kept.clusters);
        turns += (kept.gone > 0) as u32;
        if round % 4 == 0 {
            is_on_gpu(&mut gpu, &kept.instances, "instances");
            is_on_gpu(&mut gpu, &kept.chunks, "chunks");
            is_on_gpu(&mut gpu, &kept.meshes, "meshes");
            is_on_gpu(&mut gpu, &kept.materials, "materials");
            is_on_gpu(&mut gpu, &kept.rays, "rays");
        }
        fresh.destroy(&mut gpu);
    }
    assert_eq!(Gpu::messages(), 0);
    assert!(rounds < 100 || turns > 100 && pieces > 100, "too little went away to say anything");
    targets.destroy(&mut gpu);
    r.destroy(&mut gpu);
}
