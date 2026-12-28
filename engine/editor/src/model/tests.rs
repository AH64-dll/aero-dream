//! Unit tests for the headless editor model plus a live `aero-run --hidden` edit test.

use crate::model::commands::*;
use crate::model::complete::{apply_completion, completions};
use crate::model::math::{CamView, Vec3, fit_rect};
use crate::model::parse::*;
use crate::model::tree::{build_tree, select_row};
use crate::model::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn parses_help_schema_ls_perf_log_changes_shot() {
    let help = "\
ls [NAME] - list entities
set NAME.COMPONENT.FIELD=VALUE - change values
shot [CAMERA] [WIDTH] - a picture
components: place model light custom_buff";
    let (verbs, comps) = parse_help_index(help);
    assert!(verbs.contains(&"ls".to_string()));
    assert!(verbs.contains(&"shot".to_string()));
    assert_eq!(comps, vec!["place", "model", "light", "custom_buff"]);

    let schema_text = "\
light x2: A lamp.
  kind: u32 = 0 (0 to 2) 0 shines all around
  color: vec3 = 1,1,1 (0 to 1)
  power: f32 = 100 (0 to 200000) Candela";
    let schema = parse_schema(schema_text).unwrap();
    assert_eq!(schema.name, "light");
    assert_eq!(schema.count, 2);
    assert_eq!(schema.fields.len(), 3);
    assert_eq!(schema.field("power").unwrap().range, Some((0.0, 200000.0)));
    assert_eq!(schema.field("color").unwrap().default, "1,1,1");

    let ls = "\
crate-1: place position=1,2,3 rotation=0,45,0 | model shape=box tint=1,0.5,0,1
door: place parent=crate-1 | label text=\"front door\"
ghost: empty";
    let ents = parse_ls_entities(ls);
    assert_eq!(ents.len(), 3);
    assert_eq!(ents[0].components["place"]["position"], "1,2,3");
    assert_eq!(ents[1].parent(), Some("crate-1"));
    assert_eq!(ents[1].components["label"]["text"], "front door");
    assert!(ents[2].components.is_empty());

    let (body, more) = split_more("a: empty\nb: empty\n+42 more lines: more");
    assert!(more);
    assert_eq!(body, "a: empty\nb: empty");

    let perf = parse_perf(
        "tick 142 us of 16666, worst part in 10 s 4996: physics 95 (worst 4996), physics 2D 47\n\
         picture 120 us: from the world 40, for the gpu 80\n\
         gpu 1.85 ms at 640x360, 4 things, 18 clusters: cull 0.30, shade 1.20",
    )
    .unwrap();
    assert_eq!(perf.tick_us, 142.0);
    assert_eq!(perf.gpu_ms, 1.85);
    assert_eq!(perf.resolution, (640, 360));
    assert_eq!(perf.things, 4);
    assert_eq!(perf.clusters, 18);
    assert_eq!(perf.budget_us, 16666.0);
    assert_eq!(perf.systems, [("physics".into(), 95.0), ("physics 2D".into(), 47.0)]);
    assert_eq!(perf.gpu_zones, [("cull".into(), 0.3), ("shade".into(), 1.2)]);

    let logs = parse_log("started\nWARNING low fps\nERROR bad asset");
    assert_eq!(logs[0].level, LogLevel::Info);
    assert_eq!(logs[1].level, LogLevel::Warn);
    assert_eq!(logs[2].level, LogLevel::Error);

    let diffs = parse_changes(
        "4 ticks:\n\
         +box-2: place position=0,1,0\n\
         -old\n\
         crate: place.position 0,1,0 -> 2,1,0, +light",
    );
    assert_eq!(diffs.len(), 3);
    assert_eq!(diffs[0].revert_cmd.as_deref(), Some("del box-2"));
    assert_eq!(diffs[1].revert_cmd, None);
    assert_eq!(
        diffs[2].revert_cmd.as_deref(),
        Some("set crate.place.position=0,1,0; del crate.light")
    );

    let shot = parse_shot("/tmp/shot-1.png 512x288").unwrap();
    assert_eq!((shot.width, shot.height), (512, 288));
}

#[test]
fn tree_handles_parents_wildcards_cycles_and_multiselect() {
    let ents = parse_ls_entities(
        "\
root: place
child-10: place parent=root | model
child-2: place parent=root | light
grand: place parent=child-2 | camera
loop-a: place parent=loop-b
loop-b: place parent=loop-a",
    );
    let collapsed = BTreeSet::new();
    let rows = build_tree(&ents, "", &collapsed, false);
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    // Natural sort puts child-2 before child-10, and parent cycles still show up.
    assert_eq!(names, vec!["root", "child-2", "grand", "child-10", "loop-a", "loop-b"]);
    assert_eq!(rows[2].depth, 2);

    // Searching by wildcard keeps matched child's parent chain visible.
    let filtered = build_tree(&ents, "gr*", &collapsed, false);
    let fnames: Vec<&str> = filtered.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(fnames, vec!["root", "child-2", "grand"]);
    assert!(!filtered[0].matched && filtered[2].matched);

    // Multi-selection: single, toggle, shift range.
    let mut sel = Vec::new();
    let mut anchor = None;
    select_row(&mut sel, &mut anchor, &rows, "root", false, false);
    select_row(&mut sel, &mut anchor, &rows, "child-10", true, false);
    assert_eq!(sel, vec!["root", "child-10"]);
    select_row(&mut sel, &mut anchor, &rows, "child-2", false, true);
    assert_eq!(sel, vec!["child-2", "grand", "child-10"]);
}

// It plays the game's side with a Unix socket.
#[cfg(unix)]
#[test]
fn link_reconnects_after_server_restart() {
    use crate::link::{LinkEvent, LinkHandle, LinkReq};
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

    let dir = std::env::temp_dir().join(format!("aero-ed-reconn-{}", std::process::id()));
    let aero = dir.join(".aero");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&aero).unwrap();
    let sock = aero.join("live");

    let serve_once = |sock: PathBuf, stop: Arc<AtomicBool>| {
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(&sock);
            let listener = UnixListener::bind(&sock).unwrap();
            listener.set_nonblocking(true).unwrap();
            while !stop.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut h = [0u8; 4];
                    if stream.read_exact(&mut h).is_err() { continue; }
                    let n = u32::from_le_bytes(h) as usize;
                    let mut buf = vec![0u8; n];
                    if stream.read_exact(&mut buf).is_err() { continue; }
                    let req = String::from_utf8_lossy(&buf);
                    let reply = if req.contains("help") {
                        "ls - list\ncomponents: place"
                    } else {
                        "tick 1, 0 entities"
                    };
                    let _ = stream.write_all(&(reply.len() as u32).to_le_bytes());
                    let _ = stream.write_all(reply.as_bytes());
                } else {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            let _ = std::fs::remove_file(&sock);
        })
    };

    let stop1 = Arc::new(AtomicBool::new(false));
    let t1 = serve_once(sock.clone(), stop1.clone());
    let link = LinkHandle::spawn(|| {});
    link.send(LinkReq::Connect { folder: dir.to_string_lossy().to_string(), start_game: false });

    let wait_event = |want_conn: bool| -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            for ev in link.drain() {
                if want_conn && matches!(ev, LinkEvent::Connected { .. }) { return true; }
                if !want_conn && matches!(ev, LinkEvent::Disconnected { .. }) { return true; }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        false
    };
    assert!(wait_event(true), "initial connect failed");
    stop1.store(true, Ordering::Relaxed);
    t1.join().unwrap();
    assert!(wait_event(false), "disconnect not detected");

    let stop2 = Arc::new(AtomicBool::new(false));
    let t2 = serve_once(sock.clone(), stop2.clone());
    assert!(wait_event(true), "auto-reconnect failed");
    stop2.store(true, Ordering::Relaxed);
    t2.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generates_commands_and_completions() {
    let mut schemas = BTreeMap::new();
    schemas.insert("place".into(), parse_schema("place x1: Pos\n  position: vec3 = 0,0,0").unwrap());
    let ents = parse_ls_entities("crate: place position=1,2,3\ndoor: place");

    assert_eq!(cmd_set_field("crate", "place", "position", "1,2,3"), "set crate.place.position=1,2,3");
    assert_eq!(cmd_set_field("door", "label", "text", "a b"), "set door.label.text=\"a b\"");
    assert_eq!(cmd_tuning_set(&ents, "sky", "hour", "18"), "add sky sky hour=18");
    let sky_ents = parse_ls_entities("env: sky hour=12");
    assert_eq!(cmd_tuning_set(&sky_ents, "sky", "hour", "18"), "set env.sky.hour=18");
    assert_eq!(
        cmd_place_asset("signal-lamp.glb", AssetKind::Model, Vec3::new(1.0, 0.0, 2.0), None),
        "add signal-lamp+ place position=1,0,2 model shape=signal-lamp.glb"
    );

    let verbs = vec!["set".into(), "save".into(), "shot".into(), "ls".into()];
    assert_eq!(completions("s", &verbs, &ents, &schemas), vec!["save", "set", "shot"]);
    assert_eq!(completions("set cr", &verbs, &ents, &schemas), vec!["crate"]);
    assert_eq!(completions("set crate.p", &verbs, &ents, &schemas), vec!["crate.place"]);
    assert_eq!(completions("set crate.place.p", &verbs, &ents, &schemas), vec!["crate.place.position="]);
    assert_eq!(apply_completion("set crate.place.p", "crate.place.position="), "set crate.place.position=");
}

#[test]
fn camera_projection_and_ray_plane_roundtrip() {
    let cam = CamView::default();
    let target = Vec3::new(1.5, 0.0, -2.0);
    let proj = cam.project(target, 640.0, 360.0).unwrap();
    let hit = cam.ray_to_plane(proj[0], proj[1], 640.0, 360.0, 0.0).unwrap();
    assert!((hit.x - target.x).abs() < 0.02);
    assert!((hit.z - target.z).abs() < 0.02);
    let r = fit_rect(800.0, 600.0, 640.0, 360.0);
    assert!((r[2] - 800.0).abs() < 0.01 && (r[3] - 450.0).abs() < 0.01 && (r[1] - 75.0).abs() < 0.01);
}

#[test]
fn undo_redo_and_change_pruning() {
    let mut m = EditorModel::new(String::new());
    m.now_secs = 10.0;
    m.note_editor_edit("set crate.place.position=1,2,3");
    assert_eq!(m.pop_undo().as_deref(), Some("undo"));
    assert_eq!(m.pop_redo().as_deref(), Some("set crate.place.position=1,2,3"));
    assert_eq!(m.undo_stack.len(), 1);
    m.note_editor_batch(3, "terrain Raise (3 dabs)");
    assert_eq!(m.pop_undo().as_deref(), Some("undo; undo; undo"));
    m.now_secs = 320.0;
    m.prune_changes();
    assert!(m.changes.is_empty());
}

#[test]
fn round3_schema_terrain_palette_material_claims_prefabs() {
    // 1. `help look` skips leading `command:` line.
    let look_schema = parse_schema(
        "command: look [CAMERA] - what is in view\n\
         look x1: The last look.\n\
           bloom: f32 = 0.15 (0 to 2)\n\
           bands: f32 = 0 (0 to 16)",
    )
    .unwrap();
    assert_eq!(look_schema.name, "look");
    assert!(look_schema.field("bands").is_some());

    // 2. Terrain commands and `ground at` parser.
    let mut tb = crate::model::terrain::TerrainBrush::default();
    tb.radius = 6.0;
    tb.strength = 2.0;
    assert_eq!(tb.cmd_dab(1.0, 2.0, 100.0).as_deref(), Some("ground raise 1.00,2.00 6.00 2.00"));
    tb.tool = crate::model::terrain::TerrainTool::Lower;
    assert_eq!(tb.cmd_dab(1.0, 2.0, 100.0).as_deref(), Some("ground raise 1.00,2.00 6.00 -2.00"));
    tb.tool = crate::model::terrain::TerrainTool::Paint;
    tb.material_idx = 2; // rock
    assert_eq!(tb.cmd_dab(1.0, 2.0, 100.0).as_deref(), Some("ground paint rock 1.00,2.00 6.00"));
    tb.tool = crate::model::terrain::TerrainTool::Road;
    tb.path_points = vec![Vec3::new(0.0, 10.0, 0.0), Vec3::new(5.0, 10.0, 8.0)];
    assert_eq!(tb.cmd_path().as_deref(), Some("ground road 0.00,0.00 5.00,8.00 4.50"));
    let (h, sl, lk) = crate::model::terrain::parse_ground_at("height 107.35, slope 0.02, snow").unwrap();
    assert!((h - 107.35).abs() < 0.01 && (sl - 0.02).abs() < 0.001 && lk == "snow");

    // 3. Palette spawns valid commands with bottom-Y resting offset.
    let person = crate::model::palette::palette_items().iter().find(|i| i.id == "person").unwrap();
    let pcmd = person.spawn_command(Vec3::new(2.0, 10.0, 3.0), "Welcome!");
    assert!(pcmd.contains("humanoid") && pcmd.contains("label text=Welcome!"));
    let boom = crate::model::palette::palette_items().iter().find(|i| i.id == "fx-explosion").unwrap();
    assert!(boom.spawn_command(Vec3::ZERO, "").contains("blast power="));

    // 4. PBR material preview sphere produces non-empty shaded RGBA pixels.
    let preset = &crate::model::mat_preview::LOOK_PRESETS[0];
    let rgba = crate::model::mat_preview::render_sphere_rgba(&preset.params, 32);
    assert_eq!(rgba.len(), 32 * 32 * 4);
    assert_eq!(rgba[3], 255);
    assert!(preset.params.apply_cmd("ball").contains("set ball.material color="));

    // 5. Claim conflict parser & log entity mention extraction.
    assert_eq!(
        parse_claim_conflict("ERROR builder-ai has claimed 'house-*'"),
        Some(("builder-ai".into(), "house-*".into()))
    );
    let ents = parse_ls_entities("signal-lamp: place | model\ncourtyard: place | group file=yard.aero");
    assert_eq!(find_entity_mentions("WARNING courtyard missing collider", &ents), vec!["courtyard"]);

    // 6. Tree category filter & group badge.
    let mut hid = BTreeSet::new();
    hid.insert("signal-lamp".into());
    let grp_rows = crate::model::tree::build_tree_filtered(
        &ents, "", crate::model::tree::TreeFilter::Groups, &hid, &BTreeSet::new(), &BTreeSet::new(), true,
    );
    assert_eq!(grp_rows.len(), 1);
    assert_eq!(grp_rows[0].group_file.as_deref(), Some("yard.aero"));
    assert_eq!(cmd_pack_group("yard", &["a".into(), "b".into()]), "pack yard.aero a b");
    let pasted = cmd_paste_entities(&ents[..1], Vec3::new(1.5, 0.0, 0.0));
    assert!(pasted[0].starts_with("add signal-lamp+"));

    // 7. Dropping an external file copies it into game/assets/.
    let tmp = std::env::temp_dir().join(format!("aero-ed-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let game = tmp.join("game");
    std::fs::create_dir_all(&game).unwrap();
    let src = tmp.join("rock.glb");
    std::fs::write(&src, b"glbdata").unwrap();
    let rel = import_dropped_file(&src, &game.to_string_lossy()).unwrap();
    assert_eq!(rel, "assets/rock.glb");
    assert!(game.join("assets/rock.glb").is_file());
    let _ = std::fs::remove_dir_all(&tmp);
}

fn find_aero_run() -> Option<PathBuf> {
    let candidates = [
        "/tmp/aero-editor-bin/aero-run",
        "../target/core/release/aero-run",
        "../target/core/debug/aero-run",
        "../target/release/aero-run",
        "../target/debug/aero-run",
    ];
    candidates.iter().map(|p| PathBuf::from(format!("{p}{}", std::env::consts::EXE_SUFFIX))).find(|p| p.is_file())
}

struct KillOnDrop(Child);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_socket(path: &Path, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if path.exists() && aero_live::ask(&path.to_string_lossy(), "probe", "builder", "ls").is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    false
}

#[test]
fn live_integration_ten_edits_against_aero_run() {
    let Some(bin) = find_aero_run() else {
        eprintln!("skipping live integration test: aero-run binary not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("aero-ed-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("start.aero"),
        "pace step\n\
         add cam place position=0,2,6 camera\n\
         add floor place position=0,-0.5,0 scale=10,1,10 model shape=box\n",
    )
    .unwrap();

    let shaders = Path::new("../shaders");
    let child = Command::new(&bin)
        .arg(&dir)
        .arg("--hidden")
        .arg("--no-guard")
        .arg("--gpu")
        .arg("software")
        .arg("--shaders")
        .arg(shaders)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aero-run");
    let _guard = KillOnDrop(child);

    let sock = dir.join(".aero/live");
    if !wait_for_socket(&sock, Duration::from_secs(12)) {
        let _ = std::fs::remove_dir_all(&dir);
        panic!("aero-run --hidden did not open live socket in time");
    }
    let sock_s = sock.to_string_lossy().to_string();
    let mut model = EditorModel::new(dir.to_string_lossy().to_string());
    let ask = |cmd: &str| aero_live::ask(&sock_s, "editor", "builder", cmd).unwrap();

    // Prime schema + initial entities.
    let (_, comp_names) = parse_help_index(&ask("help"));
    for c in comp_names {
        if let Some(sc) = parse_schema(&ask(&format!("help {c}"))) {
            model.schemas.insert(c, sc);
        }
    }
    let edits = [
        cmd_add_entity("crate", Vec3::new(0.0, 1.0, 0.0), Some("box")),
        cmd_set_field("crate", "place", "position", "2,1.5,-1"),
        cmd_set_field("crate", "place", "rotation", "45,0,0"),
        cmd_set_field("crate", "place", "scale", "1.5,1.5,1.5"),
        cmd_add_component("crate", "light"),
        cmd_set_field("crate", "light", "power", "250"),
        cmd_copy_entity("crate", Vec3::new(3.0, 0.0, 0.0)),
        cmd_rename_entity("crate-2", "beacon"),
        cmd_tuning_set(&model.entities, "sky", "hour", "17.5"),
        cmd_set_field("beacon", "place", "parent", "crate"),
    ];
    for cmd in &edits {
        let reply = ask(cmd);
        assert!(!reply.contains("ERROR"), "command failed: {cmd} -> {reply}");
        model.note_editor_edit(cmd);
    }

    // Fetch full entity list (handling pagination if any) and verify edits stuck.
    let mut raw = ask("ls *");
    let mut all_text = String::new();
    loop {
        let (chunk, more) = split_more(&raw);
        all_text.push_str(chunk);
        all_text.push('\n');
        if !more { break; }
        raw = ask("more");
    }
    model.entities = parse_ls_entities(&all_text);
    assert!(model.entities.iter().any(|e| e.name == "crate"));
    let beacon = model.entities.iter().find(|e| e.name == "beacon").expect("beacon exists");
    assert_eq!(beacon.parent(), Some("crate"));
    assert!(model.entities.iter().any(|e| e.components.contains_key("sky")));

    // Verify undo through the link undoes only the last editor edit (parent).
    let undo_reply = ask(&model.pop_undo().unwrap());
    assert!(!undo_reply.contains("ERROR"), "{undo_reply}");
    let parent_after = ask("get beacon.place.parent");
    assert_eq!(parent_after.trim(), "none");

    // Verify shot + perf work.
    let shot_info = parse_shot(&ask("shot cam 256")).expect("shot replied with path");
    assert!(Path::new(&shot_info.path).is_file());
    assert!(parse_perf(&ask("perf")).is_some());

    let _ = ask("quit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eyes_projection_flat_and_gizmo_axis_math() {
    use crate::model::math::{closest_axis_param, point_in_quad, project_eyes, ray_eyes, ray_plane_hit};

    let mut cam = CamView::default();
    let target = Vec3::new(0.5, 1.0, -1.0);
    // Perspective roundtrip via Eyes.
    let eyes_p = cam.to_eyes();
    let p = project_eyes(&eyes_p, target, 960.0, 540.0).unwrap();
    let (ro, rd) = ray_eyes(&eyes_p, p[0], p[1], 960.0, 540.0);
    let hit = ray_plane_hit(ro, rd, target, Vec3::Y).unwrap();
    assert!((hit.x - target.x).abs() < 0.02);
    assert!((hit.z - target.z).abs() < 0.02);

    // Orthographic (`flat > 0`) roundtrip via Eyes.
    cam.toggle_flat();
    assert!(cam.flat > 0.0);
    let eyes_f = cam.to_eyes();
    let pf = project_eyes(&eyes_f, target, 960.0, 540.0).unwrap();
    let (fro, frd) = ray_eyes(&eyes_f, pf[0], pf[1], 960.0, 540.0);
    let fhit = ray_plane_hit(fro, frd, target, Vec3::Y).unwrap();
    assert!((fhit.x - target.x).abs() < 0.02);
    assert!((fhit.z - target.z).abs() < 0.02);

    // Exact 3D axis parameter matches world offset along X axis.
    let pt_x = target.add(Vec3::X.mul(2.5));
    let px = project_eyes(&eyes_p, pt_x, 960.0, 540.0).unwrap();
    let (aro, ard) = ray_eyes(&eyes_p, px[0], px[1], 960.0, 540.0);
    let t = closest_axis_param(aro, ard, target, Vec3::X).unwrap();
    assert!((t - 2.5).abs() < 0.05, "expected ~2.5 got {t}");

    // Quad hit test for plane handles.
    let q = [[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]];
    assert!(point_in_quad([20.0, 20.0], q));
    assert!(!point_in_quad([5.0, 20.0], q));
}

#[test]
fn incremental_patch_and_smooth_camera() {
    let mut m = EditorModel::new(String::new());
    m.entities = parse_ls_entities("a: place position=0,0,0\nb: place position=1,0,0");
    m.selection = vec!["a".into(), "b".into()];
    m.apply_entity_patch(
        parse_ls_entities("a: place position=2,0,0\nc: place position=3,0,0"),
        vec!["b".into()],
    );
    assert_eq!(m.entities.len(), 2);
    assert_eq!(m.entities[0].components["place"]["position"], "2,0,0");
    assert!(m.entities.iter().any(|e| e.name == "c"));
    assert_eq!(m.selection, vec!["a".to_string()]);

    let start_pos = m.cam.position;
    m.held_keys.insert("w".into());
    assert!(m.step_camera(0.016));
    assert!(m.free_cam);
    assert!((m.cam.position.sub(start_pos)).len() > 0.0);
}

#[test]
fn live_viewer_stream_pick_and_single_step_drag_undo() {
    use aero_live::view::{Eyes, Frame, Viewer, Wish};

    let Some(bin) = find_aero_run() else {
        eprintln!("skipping live viewer test: aero-run binary not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("aero-ed-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("start.aero"),
        "add sun sky hour=15 look\n\
         add cam place position=0,1.2,5 camera\n\
         add floor place position=0,-0.5,0 scale=20,1,20 model shape=box\n\
         add hero place position=0,0.8,0 scale=1.5,1.5,1.5 model shape=sphere\n",
    )
    .unwrap();

    let shaders = Path::new("../shaders");
    let child = Command::new(&bin)
        .arg(&dir)
        .arg("--hidden")
        .arg("--no-guard")
        .arg("--shaders")
        .arg(shaders)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn aero-run");
    let _guard = KillOnDrop(child);

    let sock = dir.join(".aero/live");
    assert!(wait_for_socket(&sock, Duration::from_secs(12)), "live socket timeout");
    let sock_s = sock.to_string_lossy().to_string();
    let ask = |cmd: &str| aero_live::ask(&sock_s, "editor", "builder", cmd).unwrap();

    // Verify `undo; set ...` collapses an entire drag into ONE undo step.
    assert_eq!(ask("get hero.place.position").trim(), "0,0.8,0");
    let _ = ask("set hero.place.position=1,0.8,0");
    let _ = ask("undo; set hero.place.position=2,0.8,0");
    let _ = ask("undo; set hero.place.position=3,0.8,0");
    assert_eq!(ask("get hero.place.position").trim(), "3,0.8,0");
    let _ = ask("undo");
    assert_eq!(ask("get hero.place.position").trim(), "0,0.8,0");

    // Verify `Viewer` live frames, latency, FPS, and pixel-accurate `pick`.
    let view_path = ask("view");
    let mut viewer = Viewer::open(Path::new(view_path.trim())).expect("open viewer");
    let wish = Wish { size: [640, 360], eyes: None };
    let mut frame = Frame { number: 0, tick: 0, size: [0; 2], eyes: Eyes::default(), pixels: Vec::new() };
    viewer.wish(&wish).unwrap();
    let start = Instant::now();
    let mut got = 0u32;
    let mut swap_total = Duration::ZERO;
    let px = rune::Pixels::new();
    while start.elapsed() < Duration::from_secs(2) {
        if viewer.latest(&mut frame) {
            let t0 = Instant::now();
            let owned = std::mem::take(&mut frame.pixels);
            frame.pixels = px.replace(frame.size[0], frame.size[1], owned);
            swap_total += t0.elapsed();
            got += 1;
            viewer.wish(&wish).unwrap();
        } else {
            std::thread::sleep(Duration::from_micros(300));
        }
    }
    assert!(got >= 20, "expected >=20 frames in 2s, got {got}");
    assert!(viewer.is_alive(), "viewer should report alive");
    let fps = got as f32 / start.elapsed().as_secs_f32();
    let swap_us = swap_total.as_secs_f32() * 1e6 / got as f32;
    eprintln!("LIVE VIEWER: {got} frames ({fps:.1} fps), Pixels::replace mean {swap_us:.1} us");

    // Exact pixel pick in the middle should hit `hero`.
    viewer.pick(0.5, 0.5).unwrap();
    let p0 = Instant::now();
    let mut picked = None;
    while p0.elapsed() < Duration::from_secs(2) {
        viewer.wish(&wish).unwrap();
        if let Some(name) = viewer.picked() {
            picked = Some(name);
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    eprintln!("LIVE PICK: {:?} in {:.1} ms", picked, p0.elapsed().as_secs_f32() * 1000.0);
    assert_eq!(picked.as_deref(), Some("hero"));

    // Verify `set NAME component.field=VALUE` works and `changes` sees it.
    let _ = ask("changes");
    let _ = ask("set hero place.scale=2,2,2");
    let ch = ask("changes");
    assert!(ch.contains("hero"), "expected hero in changes: {ch}");

    let _ = ask("quit");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every item is put into a running game, which must not complain about any. `KEEP=FOLDER` keeps that game, to look at.
#[test]
fn everything_in_the_palette_is_understood() {
    use crate::model::palette::palette_items;
    let Some(bin) = find_aero_run() else { return };
    let kept = std::env::var_os("KEEP").map(PathBuf::from);
    let dir = kept.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("aero-ed-palette-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("start.aero"),
        "pace step\nadd sun sky hour=10\nadd cam place position=33,30,62 rotation=0,-36 camera rank=9\nadd floor place position=30,-0.5,20 scale=120,1,120 model shape=box body kind=0\n",
    )
    .unwrap();
    let gpu = if kept.is_some() { "fast" } else { "software" };
    let mut child = Command::new(&bin);
    child.arg(&dir).args(["--hidden", "--no-guard", "--gpu", gpu, "--shaders", "../shaders"]);
    let _guard = KillOnDrop(child.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let sock = dir.join(".aero/live");
    assert!(wait_for_socket(&sock, Duration::from_secs(12)));
    let ask = |cmd: &str| aero_live::ask(&sock.to_string_lossy(), "editor", "builder", cmd).unwrap();
    let mut wrong = Vec::new();
    for (i, item) in palette_items().iter().enumerate() {
        let at = Vec3::new((i % 12) as f32 * 6.0, 0.0, (i / 12) as f32 * 6.0);
        let reply = ask(&item.spawn_command(at, ""));
        wrong.extend(reply.lines().filter(|l| l.contains("ERROR")).map(|l| format!("{}: {l}", item.id)));
    }
    ask("keep; step 1s");
    wrong.extend(ask("shot 960").lines().filter(|l| l.contains("not shown") || l.contains("ERROR")).map(str::to_string));
    if kept.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
