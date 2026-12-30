//! Builds and caches `aero-anim` skeletons, compressed clips, masks, and procedural bodies per model.
use aero_anim::{
    humanoid_skeleton, match_locomotion_clips, AutoClips, BoneMask, Clip, CompressedClip, JointDesc, JointTrack, Pose,
    QuatTrack, ScalarTrack, Skeleton, Vec3Track, HUMANOID_BONES, H_HEAD, H_TORSO, NO_PARENT,
    Quadruped, QUADRUPED_BONES,
};
use aero_anim::worn::{Feel, Limb, Sheet, Worn};
use aero_assets::{CookedModelData, NONE_U32};
use aero_jobs::Pool;
use aero_math::{Affine, Quat, Vec3};
use aero_render::{Library, Loaded, Shape};
use aero_shape::people::{build_body_from_words, is_body_shape, parse_body_spec, BodySpec, Hanging, QuadKind, PMAT_HAIR, PMAT_HEAD};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Converts a procedural `SkinnedBody` into an `aero_render::Shape` (with continuous cluster LODs).
pub(crate) fn body_to_shape(words: &str, lod: u8) -> Result<Shape, String> {
    let mut body = build_body_from_words(words, lod)?;
    // Heads and hair get their colour from painted pictures, which this shape goes without.
    if let Ok(BodySpec::Human(spec)) = parse_body_spec(words) {
        for (part, color) in [(PMAT_HEAD, spec.skin_color), (PMAT_HAIR, spec.hair_color)] {
            for (t, _) in body.mesh.indices.chunks_exact(3).zip(&body.part_ids).filter(|(_, p)| **p == part as u32) {
                t.iter().for_each(|v| body.colors[*v as usize] = color.extend(1.0));
            }
        }
    }
    let triangles: Vec<[u32; 3]> = body
        .mesh
        .indices
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    Ok(Shape {
        positions: body.mesh.positions,
        normals: body.mesh.normals,
        uvs: body.mesh.uvs,
        triangles,
        colors: body.colors,
        materials: Vec::new(),
        joints: body.joints,
        weights: body.weights,
        has_morphs: false,
        is_foliage: false,
    })
}

/// Ensures a procedural body (`humanoid ...`, `quadruped ...`, `dog`, `horse`) is registered in `library` synchronously.
pub(crate) fn ensure_body_registered(
    library: &Library,
    name: &str,
    lod: u8,
    cache_dir: &Path,
    pool: &Pool,
) -> Result<(), String> {
    if !is_body_shape(name) || library.has(name) {
        return Ok(());
    }
    let (cooked, textures) = crate::animation::cook_body(name, lod, cache_dir, pool)?;
    library.put_cooked(name, cooked, textures)
}

/// `humanoid bare seed=1` has the bones of `humanoid seed=1`, and nothing is made that could be seen of it.
pub(crate) fn is_bare(words: &str) -> bool {
    words.starts_with("humanoid") && words.split_whitespace().any(|w| w == "bare")
}

/// Either an SoA-cached compressed clip or a raw clip fallback when compression rejects an edge case.
pub(crate) enum PreparedClip {
    Fast(CompressedClip),
    Raw(Clip),
}

impl PreparedClip {
    pub fn duration(&self) -> f32 {
        match self {
            PreparedClip::Fast(c) => c.duration,
            PreparedClip::Raw(c) => c.duration,
        }
    }

    pub fn sample_into(&self, skel: &Skeleton, time: f32, looping: bool, out: &mut Pose) {
        match self {
            PreparedClip::Fast(c) => c.sample_into(time, looping, out),
            PreparedClip::Raw(c) => c.sample_into(&skel.rest_soa, time, looping, false, out),
        }
    }
}

/// Where the bones of a person of these words are.
pub(crate) fn anchors_of(words: &str) -> [Vec3; HUMANOID_BONES] {
    match parse_body_spec(words) {
        Ok(BodySpec::Human(h)) => aero_shape::people::anchors_for(&aero_shape::people::measures_for(&h)).as_array(),
        _ => humanoid_skeleton().1,
    }
}

/// How a person of these words is built, for whoever falls.
pub(crate) fn build_of(words: &str) -> Option<aero_mech::Frame> {
    let h = match parse_body_spec(words) {
        Ok(BodySpec::Human(h)) => h,
        Ok(BodySpec::Quad(q)) => {
            let all = aero_shape::people::beast(q.kind).trunks(q.height);
            return Some(aero_mech::Frame::Beast(aero_mech::BeastBuild {
                joints: std::array::from_fn(|i| all[i].0),
                ends: std::array::from_fn(|i| all[i].1),
                radii: std::array::from_fn(|i| all[i].2),
                limber: limber(q.kind),
            }));
        }
        _ => return None,
    };
    let m = aero_shape::people::measures_for(&h);
    let a = aero_shape::people::anchors_for(&m);
    let up = |v: Vec3| v - Vec3::Y * aero_shape::people::SOLE_Y;
    let both = |l: Vec3, r: Vec3| [up(l), up(r)];
    Some(aero_mech::Frame::Person(aero_mech::Build {
        height: m.height,
        pelvis: up(a.pelvis),
        torso: up(a.torso),
        neck: up(a.neck),
        head: up(a.head),
        shoulders: both(a.shoulder_l, a.shoulder_r),
        elbows: both(a.elbow_l, a.elbow_r),
        wrists: both(a.wrist_l, a.wrist_r),
        hips: both(a.hip_l, a.hip_r),
        knees: both(a.knee_l, a.knee_r),
    }))
}

/// How well an animal bends its back.
fn limber(kind: QuadKind) -> f32 {
    match kind {
        QuadKind::Horse | QuadKind::Cow => 0.1,
        QuadKind::Deer => 0.4,
        QuadKind::Dog | QuadKind::Wolf => 0.8,
        QuadKind::Cat => 1.0,
    }
}

/// An animal with the bones that it has at this size.
fn quadruped(kind: QuadKind, height: f32) -> Quadruped {
    let (rest, toes) = aero_shape::people::beast(kind).bones(height);
    Quadruped { rest, toes, limber: limber(kind) }
}

/// What it takes to go from the bones of a person or an animal to the bodies that fall, and back.
pub(crate) struct Limbs {
    pub anchors: [Vec3; HUMANOID_BONES],
    pub skeleton: Skeleton,
    pub quad: Option<Quadruped>,
    pub bodies: Vec<aero_mech::RagdollBone>,
    /// The bones of a person are measured from its middle, 0.9 m up. Animals stand on 0.
    up: f32,
}

impl Limbs {
    pub fn of(words: &str) -> Limbs {
        let anchors = anchors_of(words);
        let bodies = build_of(words).unwrap_or_default().bodies(1.0);
        match parse_body_spec(words) {
            Ok(BodySpec::Quad(q)) => {
                let quad = quadruped(q.kind, q.height);
                Limbs { anchors, skeleton: quad.skeleton(), quad: Some(quad), bodies, up: 0.0 }
            }
            _ => Limbs { anchors, skeleton: aero_anim::humanoid_skeleton_from_anchors(anchors), quad: None, bodies, up: 0.9 },
        }
    }

    /// The large bones as bodies of physics.
    pub fn bodies_of(&self, large: &[(Quat, Vec3)]) -> Vec<(Vec3, Quat)> {
        large.iter().zip(&self.bodies).map(|(&(turn, at), b)| (turn * (b.position - Vec3::Y * self.up) + at, (turn * b.rotation).normalize())).collect()
    }

    /// All bones as the bodies of physics have them.
    pub fn bones_of(&self, bodies: &[(Vec3, Quat)]) -> Vec<(Quat, Vec3)> {
        let large: Vec<_> = bodies.iter().zip(&self.bodies).map(|(&(p, q), b)| {
            let turn = q * b.rotation.conjugate();
            (turn, p - turn * (b.position - Vec3::Y * self.up))
        }).collect();
        match &self.quad {
            Some(quad) => quad.fallen(&large),
            None => aero_anim::body_from_ragdoll(&large, &self.anchors),
        }
    }
}

/// Those that were asked for, by their words.
#[derive(Default)]
pub(crate) struct AllLimbs(std::collections::BTreeMap<String, Limbs>);

impl AllLimbs {
    pub fn get(&mut self, words: &str) -> &Limbs {
        if !self.0.contains_key(words) {
            self.0.insert(words.to_string(), Limbs::of(words));
        }
        &self.0[words]
    }
}

/// Cached animation metadata and SoA clips for one version of a model shape.
pub(crate) struct RigData {
    pub version: u32,
    pub is_humanoid: bool,
    pub height: f32,
    pub humanoid_anchors: [Vec3; HUMANOID_BONES],
    /// The bones of an animal on four legs, if it is one.
    pub quad: Option<Quadruped>,
    pub skeleton: Skeleton,
    /// Skirts, coats and hair that hang on it.
    pub worn: Option<Worn>,
    pub joint_to_node: Vec<usize>,
    pub clip_names: Vec<String>,
    pub clips: Vec<PreparedClip>,
    pub auto: AutoClips,
    pub leg_bones: Option<[usize; 6]>,
    pub head_bone: Option<usize>,
    pub torso_bone: Option<usize>,
    pub root_bone: usize,
    pub bone_names: BTreeMap<String, usize>,
    /// Of each joint in order, for `World::joints`.
    pub joint_names: Arc<Vec<String>>,
}

impl RigData {
    /// Builds `RigData` for the 24-bone humanoid, 15-bone quadruped, or any cooked glTF model.
    pub fn build(shape_name: &str, loaded: &Loaded) -> Option<Arc<RigData>> {
        let cooked = &loaded.cooked;
        let parsed = if is_body_shape(shape_name) {
            parse_body_spec(shape_name).ok()
        } else {
            None
        };
        if let Some(BodySpec::Quad(qspec)) = parsed {
            let quad = quadruped(qspec.kind, qspec.height);
            let skeleton = quad.skeleton();
            let mut bone_names = BTreeMap::new();
            for (i, n) in skeleton.names.iter().enumerate() {
                bone_names.insert(norm(n), i);
            }
            return Some(Arc::new(RigData {
                version: loaded.version,
                is_humanoid: false,
                height: qspec.height,
                humanoid_anchors: [Vec3::ZERO; HUMANOID_BONES],
                quad: Some(quad),
                joint_to_node: (1..=QUADRUPED_BONES).collect(),
                clip_names: Vec::new(),
                clips: Vec::new(),
                auto: AutoClips::default(),
                leg_bones: None,
                head_bone: Some(aero_anim::Q_HEAD),
                torso_bone: Some(aero_anim::Q_NECK),
                root_bone: aero_anim::Q_PELVIS,
                bone_names,
                joint_names: Arc::new(skeleton.names.clone()),
                skeleton,
                worn: None,
            }));
        }

        let is_humanoid = matches!(parsed, Some(BodySpec::Human(_)))
            || shape_name == "humanoid"
            || (cooked.clips().is_empty()
                && (cooked.nodes().len() == HUMANOID_BONES + 1
                    || (cooked.skins().is_empty() && cooked.nodes().len() == 12)));
        if is_humanoid {
            let (skeleton, humanoid_anchors, height, worn) = match parsed {
                Some(BodySpec::Human(ref h)) => {
                    let m = aero_shape::people::measures_for(h);
                    let anchors = aero_shape::people::anchors_for(&m);
                    let anc = anchors.as_array();
                    let worn = if is_bare(shape_name) { None } else { worn_of(aero_shape::people::hanging_of(h, &m, &anchors)) };
                    (aero_anim::humanoid_skeleton_from_anchors(anc), anc, h.height, worn)
                }
                _ => {
                    let (sk, anc) = humanoid_skeleton();
                    (sk, anc, 1.75, None)
                }
            };
            let mut bone_names = BTreeMap::new();
            for (i, n) in skeleton.names.iter().enumerate() {
                bone_names.insert(norm(n), i);
            }
            let leg_bones = Some([
                aero_anim::H_THIGH_L,
                aero_anim::H_SHIN_L,
                aero_anim::H_FOOT_L,
                aero_anim::H_THIGH_R,
                aero_anim::H_SHIN_R,
                aero_anim::H_FOOT_R,
            ]);
            return Some(Arc::new(RigData {
                version: loaded.version,
                is_humanoid: true,
                height,
                humanoid_anchors,
                quad: None,
                joint_to_node: (1..=HUMANOID_BONES).collect(),
                clip_names: Vec::new(),
                clips: Vec::new(),
                auto: AutoClips::default(),
                leg_bones,
                head_bone: Some(H_HEAD),
                torso_bone: Some(H_TORSO),
                root_bone: aero_anim::H_PELVIS,
                bone_names,
                joint_names: Arc::new(skeleton.names.clone()),
                skeleton,
                worn,
            }));
        }
        build_cooked(loaded)
    }

    pub fn clip_index(&self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        let exact = self.clip_names.iter().position(|n| n == name);
        if exact.is_some() {
            return exact;
        }
        let want = norm(name);
        self.clip_names
            .iter()
            .position(|n| norm(n) == want)
            .or_else(|| name.parse::<usize>().ok().filter(|&i| i < self.clips.len()))
    }

    pub fn joint_index(&self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        self.bone_names.get(&norm(name)).map(|x| *x)
    }

    pub fn mask_for(&self, joint_name: &str) -> BoneMask {
        let Some(root) = self.joint_index(joint_name) else {
            return BoneMask::filled(self.skeleton.joint_count(), 1.0);
        };
        BoneMask::from_subtree(&self.skeleton, root as u32, 1.0)
            .unwrap_or_else(|_| BoneMask::filled(self.skeleton.joint_count(), 1.0))
    }

    /// Writes local TRS + morph arrays (or bone deltas for procedural rigs) for `Library::set_poses`.
    pub fn write_node_transforms(
        &self,
        pose: &Pose,
        cooked: &CookedModelData,
        model_scratch: &mut [Affine],
        out_trs: &mut Vec<Affine>,
        out_weights: &mut Vec<f32>,
    ) {
        if self.is_humanoid {
            aero_anim::bone_deltas_from_pose(
                &self.skeleton,
                pose,
                &self.humanoid_anchors,
                model_scratch,
                out_trs,
            );
            out_weights.clear();
            return;
        }
        if let Some(quad) = &self.quad {
            quad.moved(&self.skeleton, pose, model_scratch, out_trs);
            out_weights.clear();
            return;
        }
        out_trs.clear();
        for n in cooked.nodes() {
            out_trs.push(Affine {
                position: Vec3::from_array(n.translation),
                rotation: Quat::new(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]),
                scale: Vec3::from_array(n.scale),
            });
        }
        for (j, &node_idx) in self.joint_to_node.iter().enumerate() {
            if let Some(dst) = out_trs.get_mut(node_idx) {
                *dst = pose.joint(j);
            }
        }
        out_weights.clear();
        out_weights.extend_from_slice(&pose.morphs);
    }
}

/// What the shape of a person tells about loose cloth, as the simulation wants it.
fn worn_of(h: Hanging) -> Option<Worn> {
    if h.nets.is_empty() {
        return None;
    }
    let sheets = h.nets.iter().map(|n| Sheet {
        first: n.first, across: n.across, down: n.down, is_round: n.is_round, held: n.held, buttons: n.buttons, touches: n.touches, faces: n.faces,
        feel: Feel { stiff: n.stiff, air: n.air, along: n.along },
    }).collect();
    let limbs = h.limbs.iter().map(|l| Limb { bone: l.bone as usize, ends: l.ends, thick: l.thick }).collect();
    Some(Worn::new(sheets, h.rest, h.holds, limbs))
}

fn build_cooked(loaded: &Loaded) -> Option<Arc<RigData>> {
    let cooked = &loaded.cooked;
    let nodes = cooked.nodes();
    if nodes.is_empty() || nodes.len() > aero_anim::MAX_JOINTS {
        return None;
    }
    let mut order: Vec<usize> = Vec::with_capacity(nodes.len());
    let mut seen = vec![false; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if n.parent == NONE_U32 {
            order.push(i);
        }
    }
    let mut cursor = 0;
    while cursor < order.len() {
        let i = order[cursor];
        cursor += 1;
        if std::mem::replace(&mut seen[i], true) {
            return None;
        }
        let n = &nodes[i];
        let start = n.child_first as usize;
        let end = (start + n.child_count as usize).min(cooked.node_children().len());
        for &ch in &cooked.node_children()[start..end] {
            if (ch as usize) < nodes.len() {
                order.push(ch as usize);
            }
        }
    }
    if order.len() != nodes.len() {
        return None;
    }
    let mut node_to_joint = vec![0usize; nodes.len()];
    let mut descs = Vec::with_capacity(order.len());
    let mut bone_names = BTreeMap::new();
    for (j, &ni) in order.iter().enumerate() {
        node_to_joint[ni] = j;
        let n = &nodes[ni];
        let parent = if n.parent == NONE_U32 { NO_PARENT } else { node_to_joint[n.parent as usize] as u32 };
        let name = cooked.string(n.name);
        if !name.is_empty() {
            bone_names.entry(norm(name)).or_insert(j);
        }
        let s = Vec3::from_array(n.scale);
        let safe_scale = Vec3::new(
            if s.x.abs() < 1e-6 { 1.0 } else { s.x },
            if s.y.abs() < 1e-6 { 1.0 } else { s.y },
            if s.z.abs() < 1e-6 { 1.0 } else { s.z },
        );
        let q = Quat::new(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]);
        descs.push(JointDesc {
            name: name.to_string(),
            parent,
            bind_local: Affine {
                position: Vec3::from_array(n.translation),
                rotation: if q.dot(q) > 1e-8 { q.normalize() } else { Quat::IDENTITY },
                scale: safe_scale,
            },
        });
    }
    let mut morph_count = 0usize;
    let mut morph_offsets = vec![(0usize, 0usize); nodes.len()];
    for p in cooked.parts() {
        let m = &mut morph_offsets[p.node_index as usize];
        m.0 = m.0.max(p.morph_count as usize);
    }
    for m in &mut morph_offsets {
        m.1 = morph_count;
        morph_count += m.0;
    }
    let morph_count = morph_count.min(aero_anim::MAX_MORPHS);
    let morph_names: Vec<String> = (0..morph_count).map(|k| format!("m{k}")).collect();
    let skeleton = Skeleton::new(&descs, morph_names).ok()?;

    let mut clip_names = Vec::with_capacity(cooked.clips().len());
    let mut clips = Vec::with_capacity(cooked.clips().len());
    let mut buf: Vec<f32> = Vec::new();
    for (ci, cc) in cooked.clips().iter().enumerate() {
        let cname = cooked.string(cc.name).to_string();
        clip_names.push(cname.clone());
        let dur = cc.duration.max(0.0);
        let samples = if dur > 0.0 { ((dur * 30.0).ceil() as usize + 1).clamp(2, 240) } else { 1 };
        let times: Vec<f32> = (0..samples)
            .map(|k| if samples > 1 { dur * k as f32 / (samples - 1) as f32 } else { 0.0 })
            .collect();
        let mut joint_map: BTreeMap<usize, (bool, bool, bool, Vec<Vec3>, Vec<Quat>, Vec<Vec3>)> = BTreeMap::new();
        let mut morph_map: BTreeMap<usize, Vec<f32>> = BTreeMap::new();
        let first = cc.channel_first as usize;
        let last = (first + cc.channel_count as usize).min(cooked.clip_channels().len());
        for ch_idx in 0..(last - first) {
            let ch = cooked.clip_channels()[first + ch_idx];
            if (ch.target_node as usize) >= nodes.len() {
                continue;
            }
            let j = node_to_joint[ch.target_node as usize];
            if ch.path <= 2 {
                let entry = joint_map.entry(j).or_insert_with(|| {
                    (false, false, false, Vec::new(), Vec::new(), Vec::new())
                });
                let rest = skeleton.bind_local[j];
                match ch.path {
                    0 => {
                        entry.0 = true;
                        entry.3.clear();
                        for &t in &times {
                            let v = cooked
                                .sample_channel_into(ci, ch_idx, t, &mut buf)
                                .filter(|&n| n >= 3)
                                .map_or(rest.position, |_| Vec3::new(buf[0], buf[1], buf[2]));
                            entry.3.push(v);
                        }
                    }
                    1 => {
                        entry.1 = true;
                        entry.4.clear();
                        for &t in &times {
                            let q = cooked
                                .sample_channel_into(ci, ch_idx, t, &mut buf)
                                .filter(|&n| n >= 4)
                                .map_or(rest.rotation, |_| {
                                    Quat::new(buf[0], buf[1], buf[2], buf[3]).normalize()
                                });
                            entry.4.push(q);
                        }
                    }
                    _ => {
                        entry.2 = true;
                        entry.5.clear();
                        for &t in &times {
                            let s = cooked
                                .sample_channel_into(ci, ch_idx, t, &mut buf)
                                .filter(|&n| n >= 3)
                                .map_or(rest.scale, |_| Vec3::new(buf[0], buf[1], buf[2]));
                            entry.5.push(s);
                        }
                    }
                }
            } else if ch.path == 3 && morph_count > 0 {
                let (most, start) = morph_offsets[ch.target_node as usize];
                for (si, &t) in times.iter().enumerate() {
                    let Some(cnt) = cooked.sample_channel_into(ci, ch_idx, t, &mut buf) else { continue };
                    for k in 0..cnt.min(most) {
                        let mi = start + k;
                        if mi >= morph_count {
                            break;
                        }
                        let vals = morph_map.entry(mi).or_insert_with(|| vec![0.0; samples]);
                        vals[si] = buf[k];
                    }
                }
            }
        }
        let tracks: Vec<JointTrack> = joint_map
            .into_iter()
            .map(|(j, (ht, hr, hs, pos, rot, sca))| JointTrack {
                joint: j as u32,
                translation: if ht { Vec3Track { times: times.clone(), values: pos } } else { Vec3Track { times: vec![], values: vec![] } },
                rotation: if hr { QuatTrack { times: times.clone(), values: rot } } else { QuatTrack { times: vec![], values: vec![] } },
                scale: if hs { Vec3Track { times: times.clone(), values: sca } } else { Vec3Track { times: vec![], values: vec![] } },
            })
            .collect();
        let morph_tracks: Vec<(usize, ScalarTrack)> = morph_map
            .into_iter()
            .map(|(mi, values)| (mi, ScalarTrack { times: times.clone(), values }))
            .collect();
        let raw = Clip::new(&cname, dur, skeleton.joint_count(), morph_count, tracks, morph_tracks, vec![], None)
            .unwrap_or_else(|_| Clip::from_rest(&cname, &skeleton));
        let prepared = match CompressedClip::compress(&raw, &skeleton, 2.0) {
            Ok(mut c) => {
                c.build_fast_soa(60.0);
                PreparedClip::Fast(c)
            }
            Err(_) => PreparedClip::Raw(raw),
        };
        clips.push(prepared);
    }

    let name_refs: Vec<&str> = clip_names.iter().map(String::as_str).collect();
    let auto = match_locomotion_clips(&name_refs);
    let find_any = |keys: &[&str]| {
        keys.iter().find_map(|k| bone_names.iter().find(|(n, _)| n.contains(*k)).map(|(_, &j)| j))
    };
    let head_bone = find_any(&["head"]);
    let torso_bone = find_any(&["spine2", "chest", "torso", "spine"]);
    let root_bone = find_any(&["pelvis", "hips", "root"]).unwrap_or(0);
    let leg_bones = (|| {
        Some([
            find_any(&["thighl", "leftupleg", "uplegl", "hipsl"])?,
            find_any(&["shinl", "leftleg", "calfl", "kneel"])?,
            find_any(&["footl", "leftfoot", "anklel"])?,
            find_any(&["thighr", "rightupleg", "uplegr", "hipsr"])?,
            find_any(&["shinr", "rightleg", "calfr", "kneer"])?,
            find_any(&["footr", "rightfoot", "ankler"])?,
        ])
    })();
    Some(Arc::new(RigData {
        version: loaded.version,
        is_humanoid: false,
        height: 1.75,
        humanoid_anchors: [Vec3::ZERO; HUMANOID_BONES],
        quad: None,
        joint_names: Arc::new(skeleton.names.clone()),
        skeleton,
        joint_to_node: order,
        clip_names,
        clips,
        auto,
        leg_bones,
        head_bone,
        torso_bone,
        root_bone,
        worn: None,
        bone_names,
    }))
}

/// Synthesizes built-in procedural moves for `humanoid` (idles, talk, wave, point, sit, crouch, climb, pickup, push, swim, slashes, block, shoot, hits, deaths, dance, cheer).
pub(crate) fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}
