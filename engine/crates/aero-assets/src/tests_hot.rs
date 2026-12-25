//! Hot reload, byte budget LRU eviction, mid-read race, 1000-file, font, and sidecar tests.
use crate::tests_core::{sample_glb, temp_dir};
use crate::*;
use std::time::{Duration, Instant};

fn wait_for_ready(assets: &mut Assets, h: Handle) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        assets.poll();
        if matches!(assets.state(h), Some(AssetState::Ready | AssetState::Failed(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn hot_reload_detects_change_within_300ms() {
    let dir = temp_dir("hot_chg");
    let cache = temp_dir("hot_chg_c");
    std::fs::write(dir.join("cfg.json"), r#"{"n":1}"#).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("cfg");
    wait_for_ready(&mut a, h);

    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(dir.join("cfg.json"), r#"{"n":22}"#).unwrap();
    let start = Instant::now();
    loop {
        a.poll();
        if a.stats().reloads >= 1 {
            break;
        }
        assert!(start.elapsed() < Duration::from_millis(300), "hot reload exceeded 300 ms");
        std::thread::sleep(Duration::from_millis(10));
    }
    match a.asset(h).unwrap() {
        LoadedAsset::Json { value, .. } => assert_eq!(value.get("n").and_then(|v| v.as_f64()), Some(22.0)),
        other => panic!("expected json, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn hot_reload_atomic_replace_within_300ms() {
    let dir = temp_dir("hot_rep");
    let cache = temp_dir("hot_rep_c");
    std::fs::write(dir.join("cfg.json"), r#"{"v":1}"#).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("cfg");
    wait_for_ready(&mut a, h);

    let tmp = dir.join("cfg.tmp");
    std::fs::write(&tmp, r#"{"v":9}"#).unwrap();
    std::fs::rename(&tmp, dir.join("cfg.json")).unwrap();
    let start = Instant::now();
    loop {
        a.poll();
        if a.stats().reloads >= 1 {
            break;
        }
        assert!(start.elapsed() < Duration::from_millis(300), "atomic replace exceeded 300 ms");
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn hot_reload_broken_new_version_keeps_old_asset() {
    let dir = temp_dir("hot_bad");
    let cache = temp_dir("hot_bad_c");
    std::fs::write(dir.join("cfg.json"), r#"{"good":42}"#).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("cfg");
    wait_for_ready(&mut a, h);

    std::fs::write(dir.join("cfg.json"), b"{broken!!!").unwrap();
    let start = Instant::now();
    loop {
        a.poll();
        if a.stats().failed_reloads >= 1 {
            break;
        }
        assert!(start.elapsed() < Duration::from_millis(400), "broken reload not detected");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    match a.asset(h).unwrap() {
        LoadedAsset::Json { value, .. } => {
            assert_eq!(value.get("good").and_then(|v| v.as_f64()), Some(42.0));
        }
        other => panic!("old asset was lost: {other:?}"),
    }
    assert!(a.error(h).is_some());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn hot_reload_half_written_file_keeps_old_then_swaps() {
    let dir = temp_dir("hot_half");
    let cache = temp_dir("hot_half_c");
    std::fs::write(dir.join("data.json"), r#"{"ok":1}"#).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("data");
    wait_for_ready(&mut a, h);
    let v0 = a.version(h);

    std::fs::write(dir.join("data.json"), b"{\"ok\":").unwrap();
    std::thread::sleep(Duration::from_millis(120));
    a.poll();
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    assert_eq!(a.version(h), v0);
    assert!(a.error(h).is_some());

    std::fs::write(dir.join("data.json"), r#"{"ok":99}"#).unwrap();
    let start = Instant::now();
    loop {
        a.poll();
        if a.version(h) > v0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_millis(400), "did not recover after complete write");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    match a.asset(h).unwrap() {
        LoadedAsset::Json { value, .. } => assert_eq!(value.get("ok").and_then(|v| v.as_f64()), Some(99.0)),
        other => panic!("expected json, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn hot_reload_detects_removal_within_300ms() {
    let dir = temp_dir("hot_rm");
    let cache = temp_dir("hot_rm_c");
    std::fs::write(dir.join("cfg.json"), r#"{"x":1}"#).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("cfg");
    wait_for_ready(&mut a, h);

    std::fs::remove_file(dir.join("cfg.json")).unwrap();
    let start = Instant::now();
    loop {
        a.poll();
        if a.state(h) == Some(&AssetState::Removed) {
            break;
        }
        assert!(start.elapsed() < Duration::from_millis(300), "removal exceeded 300 ms");
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn budget_evicts_lru_and_preserves_pinned() {
    let dir = temp_dir("lru");
    let cache = temp_dir("lru_c");
    for i in 0..4 {
        std::fs::write(
            dir.join(format!("j{i}.json")),
            format!(r#"{{"s":"{}"}}"#, "a".repeat(200)),
        )
        .unwrap();
    }
    let mut a = Assets::new(&dir, &cache);
    let h0 = a.get("j0");
    let h1 = a.get("j1");
    let h2 = a.get("j2");
    let h3 = a.get("j3");
    a.wait_idle(Duration::from_secs(5));
    a.pin(h0);
    let _ = a.get("j3");
    let _ = a.get("j2");
    a.set_budget_bytes(500);
    assert!(!a.asset(h0).unwrap().is_stand_in());
    assert!(a.asset(h1).unwrap().is_stand_in());
    assert!(a.stats().evictions >= 1);
    a.unpin(h0);
    let _ = a.get("j1");
    a.wait_idle(Duration::from_secs(5));
    assert!(!a.asset(h1).unwrap().is_stand_in());
    assert_eq!(a.state(h2), Some(&AssetState::Ready));
    assert_eq!(a.state(h3), Some(&AssetState::Ready));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn concurrent_mid_read_file_change_never_panics() {
    let dir = temp_dir("midread");
    let cache = temp_dir("midread_c");
    let target = dir.join("live.json");
    std::fs::write(&target, r#"{"k":0}"#).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let st = stop.clone();
    let tp = target.clone();
    let writer = std::thread::spawn(move || {
        let mut n = 1u64;
        while !st.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = std::fs::write(&tp, format!(r#"{{"k":{n}}}"#));
            n += 1;
        }
    });
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("live");
    for _ in 0..40 {
        a.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    assert!(a.state(h).is_some());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn name_clash_returns_ambiguous_error() {
    let dir = temp_dir("clash_mgr");
    let cache = temp_dir("clash_mgr_c");
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    std::fs::write(dir.join("a/dup.json"), "{}").unwrap();
    std::fs::write(dir.join("b/dup.json"), "{}").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("dup");
    assert!(matches!(a.state(h), Some(AssetState::Failed(e)) if e.message.contains("ambiguous")));
    assert_eq!(a.clashes().len(), 1);
    let hb = a.get("b/dup");
    wait_for_ready(&mut a, hb);
    assert_eq!(a.state(hb), Some(&AssetState::Ready));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn loads_subset_from_1000_file_folder() {
    let dir = temp_dir("mgr_1000");
    let cache = temp_dir("mgr_1000_c");
    for g in 0..10 {
        std::fs::create_dir_all(dir.join(format!("d{g}"))).unwrap();
    }
    for i in 0..1000 {
        std::fs::write(dir.join(format!("d{}/f{i:04}.json", i % 10)), format!(r#"{{"i":{i}}}"#)).unwrap();
    }
    let mut a = Assets::new(&dir, &cache);
    assert_eq!(a.indexed_count(), 1000);
    let hs: Vec<_> = (0..20).map(|k| a.get(&format!("f{:04}", k * 47))).collect();
    a.wait_idle(Duration::from_secs(5));
    for h in hs {
        assert_eq!(a.state(h), Some(&AssetState::Ready));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn loads_real_font_and_caches_sdf_atlas() {
    let paths = [
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
    ];
    let Some(bytes) = paths.iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };
    let dir = temp_dir("font_cache");
    let cache = temp_dir("font_cache_c");
    std::fs::write(dir.join("ui.ttf"), bytes).unwrap();
    {
        let mut cold = Assets::new(&dir, &cache);
        let h = cold.get("ui");
        wait_for_ready(&mut cold, h);
        assert!(matches!(cold.asset(h), Some(LoadedAsset::Font(_))));
        assert_eq!(cold.stats().cache_misses, 1);
    }
    {
        let mut warm = Assets::new(&dir, &cache);
        let h = warm.get("ui");
        wait_for_ready(&mut warm, h);
        assert_eq!(warm.stats().cache_hits, 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn duplicate_get_returns_same_handle() {
    let dir = temp_dir("dup_h");
    let cache = temp_dir("dup_h_c");
    std::fs::write(dir.join("sub.json"), "{}").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h1 = a.get("sub");
    let h2 = a.get("sub.json");
    assert_eq!(h1, h2);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn newly_dropped_file_discovered_after_startup() {
    let dir = temp_dir("drop_new");
    let cache = temp_dir("drop_new_c");
    let mut a = Assets::new(&dir, &cache);
    std::fs::write(dir.join("late.json"), r#"{"ok":1}"#).unwrap();
    let h = a.get("late");
    wait_for_ready(&mut a, h);
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn all_reports_collects_every_handle() {
    let dir = temp_dir("all_rep");
    let cache = temp_dir("all_rep_c");
    std::fs::write(dir.join("a.json"), "{}").unwrap();
    std::fs::write(dir.join("b.lvl"), "level main\n").unwrap();
    let mut a = Assets::new(&dir, &cache);
    a.get("a");
    a.get("b");
    a.wait_idle(Duration::from_secs(5));
    assert_eq!(a.all_reports().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn level_rejects_nan_coordinates() {
    let dir = temp_dir("nan_lvl");
    let cache = temp_dir("nan_lvl_c");
    std::fs::write(dir.join("bad.lvl"), "level x\nentity a NaN 0 0\n").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("bad");
    wait_for_ready(&mut a, h);
    assert!(matches!(a.state(h), Some(AssetState::Failed(_))));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn proc_material_warm_cache_hydrates_all_four_maps() {
    let dir = temp_dir("proc_warm");
    let cache = temp_dir("proc_warm_c");
    std::fs::write(dir.join("wall.proc"), "proc 32\nbricks scale=4\nrust 0.2\n").unwrap();
    {
        let mut a = Assets::new(&dir, &cache);
        a.get("wall");
        a.wait_idle(Duration::from_secs(10));
        assert_eq!(a.stats().cache_misses, 1);
    }
    let mut b = Assets::new(&dir, &cache);
    let h = b.get("wall");
    wait_for_ready(&mut b, h);
    assert_eq!(b.stats().cache_hits, 1);
    match b.asset(h).unwrap() {
        LoadedAsset::ProcMaterial(pm) => {
            assert_eq!(pm.cooked_albedo.format, Some(aero_codec::BcFormat::Bc7));
            assert_eq!(pm.cooked_normal.format, Some(aero_codec::BcFormat::Bc5));
            assert_eq!(pm.cooked_roughness.format, Some(aero_codec::BcFormat::Bc4));
            assert_eq!(pm.cooked_height.format, Some(aero_codec::BcFormat::Bc4));
        }
        other => panic!("expected proc material, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_stable_handles_valid_file() {
    let dir = temp_dir("stable");
    let p = dir.join("x.bin");
    std::fs::write(&p, b"abc").unwrap();
    let (d, _) = crate::convert::read_stable(&p).unwrap();
    assert_eq!(d, b"abc");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn handle_stand_in_is_replaced_after_load() {
    let dir = temp_dir("standin_rep");
    let cache = temp_dir("standin_rep_c");
    std::fs::write(dir.join("m.glb"), sample_glb()).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("m");
    wait_for_ready(&mut a, h);
    assert!(!a.asset(h).unwrap().is_stand_in());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn obj_with_external_mtl_loads_and_caches() {
    let dir = temp_dir("obj_mtl");
    let cache = temp_dir("obj_mtl_c");
    std::fs::write(dir.join("m.mtl"), "newmtl red\nKd 1 0 0\n").unwrap();
    let obj = "mtllib m.mtl\nusemtl red\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    std::fs::write(dir.join("m.obj"), obj).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("m");
    wait_for_ready(&mut a, h);
    assert_eq!(a.state(h), Some(&AssetState::Ready), "{:?}", a.error(h));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn pin_prevents_eviction_until_unpinned() {
    let dir = temp_dir("pin_ev");
    let cache = temp_dir("pin_ev_c");
    std::fs::write(dir.join("p.json"), format!(r#"{{"s":"{}"}}"#, "x".repeat(400))).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("p");
    wait_for_ready(&mut a, h);
    a.pin(h);
    a.set_budget_bytes(1);
    assert!(!a.asset(h).unwrap().is_stand_in());
    a.unpin(h);
    a.set_budget_bytes(1);
    assert!(a.asset(h).unwrap().is_stand_in());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn stand_in_builders_return_valid_defaults() {
    let cube = stand_in_cube();
    assert_eq!(cube.positions.len(), 8);
    assert_eq!(cube.indices.len(), 36);
    assert_eq!(stand_in_checker().len(), 16);
}
