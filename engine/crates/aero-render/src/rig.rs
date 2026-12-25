//! A shared glTF hierarchy. Each instance writes its pose into the current frame's arena.
use crate::data::{fold, Cluster, MeshData, Vertex};
use crate::mesh::Cut;
use crate::{Result, Shape};
use aero_gpu::Commands;
use aero_math::{Aabb, Affine, Mat3, Mat4, Vec2, Vec3, Vec4};
use aero_model::{Model, ModelError, PrimitiveMode};
use std::{cell::RefCell, collections::BTreeMap, path::Path, rc::Rc};

/// The tick system and renderer use exactly the same decoded clips.
#[derive(Clone, Default)]
pub struct Models(Rc<RefCell<BTreeMap<String, Rc<RefCell<Rig>>>>>);

impl Models {
    pub(crate) fn get(&self, root: &Path, name: &str) -> Result<Rc<RefCell<Rig>>> {
        if let Some(found) = self.0.borrow().get(name) {
            return Ok(found.clone());
        }
        let data = crate::assets::bytes(root, name)?;
        let model = aero_model::load_gltf(&data, &mut |_| Err(ModelError::new("embed external buffers")))
            .map_err(|e| format!("{name}: {e}"))?;
        let rig = Rc::new(RefCell::new(Rig::new(model).map_err(|e| format!("{name}: {e}"))?));
        self.0.borrow_mut().insert(name.into(), rig.clone());
        Ok(rig)
    }

    /// A built-in shape, or a file's model in its rest pose. Only places and triangles are sure to be there.
    pub fn shape(&self, root: &Path, name: &str) -> Result<Shape> {
        if let Some(shape) = crate::shapes::make(name) {
            return Ok(shape);
        }
        self.get(root, name)?.borrow_mut().rest()
    }

    /// Duration in seconds of a named animation, even when no frame has been drawn.
    pub fn duration(&self, root: &Path, name: &str, clip: &str) -> Result<f32> {
        let rig = self.get(root, name)?;
        let rig = rig.borrow();
        Ok(rig.model.animations[rig.clip(clip)?].duration())
    }
}

#[derive(Default)]
struct Pose {
    local: Vec<Affine>,
    weights: Vec<Vec<f32>>,
}

// Allocated once on the first crossfade, shared by sequential draws of this model.
struct Fade {
    old: Pose,
    from: aero_anim::Pose,
    to: aero_anim::Pose,
    mixed: aero_anim::Pose,
}

impl Fade {
    fn new(n: usize) -> Self {
        Self {
            old: Pose::default(),
            from: aero_anim::Pose::new(n, 0),
            to: aero_anim::Pose::new(n, 0),
            mixed: aero_anim::Pose::new(n, 0),
        }
    }

    fn apply(&mut self, model: &Model, pose: &mut Pose, weight: f32) -> Result<()> {
        for i in 0..model.nodes.len() {
            self.from.set_joint(i, self.old.local[i]);
            self.to.set_joint(i, pose.local[i]);
        }
        aero_anim::crossfade(&self.from, &self.to, weight, &mut self.mixed);
        for (i, node) in model.nodes.iter().enumerate() {
            pose.local[i] = self.mixed.joint(i);
            let Some(mesh) = node.mesh.and_then(|j| model.meshes.get(j)) else {
                continue;
            };
            let from = &self.old.weights[i];
            let to = &mut pose.weights[i];
            if from.is_empty() && to.is_empty() {
                continue;
            }
            let n = from.len().max(to.len());
            for len in [from.len(), to.len(), mesh.morph_weights.len()] {
                if len != 0 && len != n {
                    return Err("inconsistent morph counts in transition".into());
                }
            }
            let default = |k: usize| mesh.morph_weights.get(k).map_or(0.0, |w| *w);
            let authored = !to.is_empty();
            to.resize(n, 0.0);
            for (k, value) in to.iter_mut().enumerate() {
                let a = from.get(k).copied().unwrap_or_else(|| default(k));
                let b = if authored { *value } else { default(k) };
                *value = a + (b - a) * weight;
            }
        }
        Ok(())
    }
}

pub(crate) struct Rig {
    model: Model,
    order: Vec<(usize, Option<usize>)>,
    world: Vec<Mat4>,
    pose: Pose,
    fade: Option<Fade>,
    palette: Vec<Mat4>,
    vertices: Vec<Vertex>,
    clusters: Vec<Cluster>,
    corners: Vec<u32>,
}

impl Rig {
    fn new(mut model: Model) -> Result<Self> {
        let scene = model
            .scenes
            .get(model.default_scene.unwrap_or(0))
            .ok_or("missing scene")?;
        let mut stack: Vec<_> = scene.roots.iter().map(|&i| (i, None)).collect();
        let mut seen = vec![false; model.nodes.len()];
        let mut order = Vec::new();
        let mut vertices = 0;
        let mut indices = 0;
        while let Some((i, parent)) = stack.pop() {
            let node = model.nodes.get(i).ok_or("bad node index")?;
            if seen[i] {
                return Err("cycle or repeated node".into());
            }
            seen[i] = true;
            order.push((i, parent));
            stack.extend(node.children.iter().map(|&j| (j, Some(i))));
            let Some(id) = node.mesh else { continue };
            let mesh = model.meshes.get_mut(id).ok_or("bad mesh index")?;
            for p in &mut mesh.primitives {
                let m = &mut p.mesh;
                let n = m.positions.len();
                vertices += n;
                indices += m.indices.len();
                if vertices > 1_000_000 || indices > 6_000_000 {
                    return Err("geometry budget exceeded".into());
                }
                if p.mode != PrimitiveMode::Triangles
                    || m.indices.len() % 3 != 0
                    || m.indices.iter().any(|&v| v as usize >= n)
                    || [m.normals.len(), m.uv0.len()].iter().any(|&k| k != 0 && k != n)
                    || p.morph_targets.iter().any(|t| {
                        [t.positions.len(), t.normals.len()]
                            .iter()
                            .any(|&k| k != 0 && k != n)
                    })
                {
                    return Err("invalid triangle data".into());
                }
                if m.normals.is_empty() {
                    aero_model::compute_normals(m);
                }
                if node.skin.is_some() && (m.joints.len() != n || m.weights.len() != n) {
                    return Err("missing skin weights or joints".into());
                }
            }
        }
        if indices == 0 {
            return Err("empty scene".into());
        }
        for &(i, _) in &order {
            if let Some(id) = model.nodes[i].skin {
                let skin = model.skins.get(id).ok_or("missing skin")?;
                let inv = skin.inverse_bind_matrices.len();
                if skin.joints.is_empty()
                    || (inv != 0 && inv != skin.joints.len())
                    || skin.joints.iter().any(|&j| seen.get(j) != Some(&true))
                {
                    return Err("invalid joints or inverse bind count".into());
                }
            }
        }
        let world = vec![Mat4::IDENTITY; model.nodes.len()];
        Ok(Self {
            model,
            order,
            world,
            pose: Pose::default(),
            fade: None,
            palette: Vec::new(),
            vertices: Vec::new(),
            clusters: Vec::new(),
            corners: Vec::new(),
        })
    }

    pub(crate) fn clip(&self, name: &str) -> Result<usize> {
        self.model
            .animations
            .iter()
            .position(|a| a.name == name)
            .ok_or_else(|| format!("missing clip '{name}'"))
    }

    fn evaluate(&mut self, clip: Option<(&str, f32)>) -> Result<()> {
        self.evaluate_transition(clip, None)
    }

    fn evaluate_transition(
        &mut self,
        clip: Option<(&str, f32)>,
        old: Option<(&str, f32, f32)>,
    ) -> Result<()> {
        if let Some((name, time)) = clip {
            let anim = &self.model.animations[self.clip(name)?];
            anim.sample(
                &self.model.nodes,
                time,
                &mut self.pose.local,
                &mut self.pose.weights,
            )
            .map_err(|e| e.message)?;
            if let Some((previous, cursor, weight)) = old {
                let anim = &self.model.animations[self.clip(previous)?];
                let fade = self.fade.get_or_insert_with(|| Fade::new(self.model.nodes.len()));
                anim.sample(
                    &self.model.nodes,
                    cursor,
                    &mut fade.old.local,
                    &mut fade.old.weights,
                )
                .map_err(|e| e.message)?;
                fade.apply(&self.model, &mut self.pose, weight.clamp(0.0, 1.0))?;
            }
        } else {
            self.pose.local.clear();
            self.pose
                .local
                .extend(self.model.nodes.iter().map(|n| n.transform));
            self.pose.weights.clear();
        }
        for &(i, parent) in &self.order {
            let local = self.model.nodes[i]
                .raw_matrix
                .unwrap_or_else(|| self.pose.local[i].matrix());
            self.world[i] = parent.map_or(local, |p| self.world[p] * local);
        }
        self.vertices.clear();
        for &(i, _) in &self.order {
            let node = &self.model.nodes[i];
            let Some(id) = node.mesh else { continue };
            let mesh = &self.model.meshes[id];
            self.palette.clear();
            if let Some(s) = node.skin {
                let skin = &self.model.skins[s];
                for (k, &joint) in skin.joints.iter().enumerate() {
                    let inv = skin
                        .inverse_bind_matrices
                        .get(k)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                    self.palette.push(self.world[joint] * inv);
                }
            }
            let weights = self
                .pose
                .weights
                .get(i)
                .filter(|v| !v.is_empty())
                .unwrap_or(&mesh.morph_weights);
            for p in &mesh.primitives {
                if !weights.is_empty() && weights.len() != p.morph_targets.len() {
                    return Err("morph target count mismatch".into());
                }
                let m = &p.mesh;
                for j in 0..m.positions.len() {
                    let mut pos = m.positions[j];
                    let mut dir = m.normals[j];
                    for (target, &w) in p.morph_targets.iter().zip(weights) {
                        if let Some(dp) = target.positions.get(j) {
                            pos += *dp * w;
                        }
                        if let Some(dn) = target.normals.get(j) {
                            dir += *dn * w;
                        }
                    }
                    let matrix = if node.skin.is_some() {
                        skin_matrix(&self.palette, m.joints[j], m.weights[j])?
                    } else {
                        self.world[i]
                    };
                    let basis = linear(matrix);
                    if basis.determinant() == 0.0 {
                        return Err("singular transform".into());
                    }
                    let position = matrix.point(pos).xyz();
                    let normal = basis.inverse().transpose() * dir;
                    let uv = m.uv0.get(j).copied().unwrap_or(Vec2::ZERO);
                    if !position.is_finite() || !normal.is_finite() || !uv.is_finite() {
                        return Err("non-finite vertex data".into());
                    }
                    self.vertices.push(Vertex {
                        position,
                        normal: fold(normal.normalize_or(Vec3::Y)),
                        uv,
                    });
                }
            }
        }
        Ok(())
    }

    /// Places and triangles while no clip plays.
    fn rest(&mut self) -> Result<Shape> {
        self.evaluate(None)?;
        let mut shape = Shape::default();
        shape.positions.extend(self.vertices.iter().map(|v| v.position));

        let mut start = 0;
        for &(i, _) in &self.order {
            let node = &self.model.nodes[i];
            let Some(id) = node.mesh else { continue };
            let flip = node.skin.is_none() && linear(self.world[i]).determinant() < 0.0;
            for p in &self.model.meshes[id].primitives {
                for t in p.mesh.indices.chunks_exact(3) {
                    let mut tri = [start + t[0], start + t[1], start + t[2]];
                    if flip {
                        tri.swap(1, 2);
                    }
                    shape.triangles.push(tri);
                }
                start += p.mesh.positions.len() as u32;
            }
        }
        Ok(shape)
    }

    pub(crate) fn cut(&mut self) -> Result<Cut> {
        let shape = self.rest()?;
        let cut = shape.cut_packed(self.vertices.clone());
        // Coarse levels were simplified in the rest pose. Only the original topology is safe in motion.
        if !self.model.animations.is_empty() {
            let mut count = 0;
            self.clusters.clear();
            for cluster in &cut.clusters {
                self.clusters.push(*cluster);
                count += cluster.triangles as usize;
                if count == shape.triangles.len() {
                    break;
                }
            }
            self.corners.clone_from(&cut.corners);
        }
        Ok(cut)
    }

    pub(crate) fn write(
        &mut self,
        c: &mut Commands,
        base: MeshData,
        clip: &str,
        time: f32,
        outgoing: Option<(&str, f32, f32)>,
    ) -> Result<(MeshData, u32)> {
        self.evaluate_transition(Some((clip, time)), outgoing)?;
        for cluster in &mut self.clusters {
            let start = cluster.first_vertex as usize;
            let corners = &self.corners[start..start + cluster.vertices as usize];
            let mut bounds = Aabb::EMPTY;
            for &j in corners {
                let p = self.vertices[j as usize].position;
                bounds.min = bounds.min.min(p);
                bounds.max = bounds.max.max(p);
            }
            cluster.sphere = bounds.center().extend(bounds.half().length() * 1.0001);
            cluster.cone = Vec4::ONE;
            cluster.above_error = f32::MAX;
            cluster.own_error = 0.0;
        }
        let data = MeshData {
            vertices: c.data(&self.vertices)?,
            clusters: c.data(&self.clusters)?,
            ..base
        };
        Ok((data, self.clusters.len() as u32))
    }
}

fn linear(m: Mat4) -> Mat3 {
    Mat3 {
        x: m.x.xyz(),
        y: m.y.xyz(),
        z: m.z.xyz(),
    }
}

fn skin_matrix(palette: &[Mat4], joints: [u16; 4], weights: Vec4) -> Result<Mat4> {
    let sum = weights.x + weights.y + weights.z + weights.w;
    if !sum.is_finite() || sum <= 0.0 || weights.to_array().iter().any(|&w| w < 0.0) {
        return Err("invalid skin weights".into());
    }
    let mut out = Mat4 {
        x: Vec4::ZERO,
        y: Vec4::ZERO,
        z: Vec4::ZERO,
        w: Vec4::ZERO,
    };
    for (&j, w) in joints.iter().zip((weights / sum).to_array()) {
        if w == 0.0 {
            continue;
        }
        let m = palette.get(j as usize).ok_or("joint outside palette")?;
        out.x += m.x * w;
        out.y += m.y * w;
        out.z += m.z * w;
        out.w += m.w * w;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
