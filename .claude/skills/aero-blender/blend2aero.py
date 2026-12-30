#!/usr/bin/env python3
"""blend2aero: makes a Blender file ready for Aero.

  python3 blend2aero.py MODEL.blend OUT.glb [--size 1024] [--ao 0.65] [--lift 1.0] [--render PICTURE.png] [--only COLLECTION] [--scene OUT.aero]

An engine can't read Blender's painted (procedural) materials, so a plain export arrives white. This bakes what the materials
show into one image: colour, glow and soft contact shadow. It then writes one GLB.
- Modifiers are applied, apart from the armature. The .blend itself is never changed.
- A rigged model keeps its bones, weights, every clip under its own name, and shape keys (faces). What IK and other constraints do is
  written into the clips. Unrigged objects stay separate nodes with their names, parents, origins and
  keyframes, so jointed toys keep moving. Everything shares one image.
- --scene also writes the sun, lamps, spots, sky light and camera of the Blender scene as lines for an Aero scene file. They stay live
  in the game: Aero works out its own light and shadows from them, so the picture comes close to Blender's render but never equals it.
  With - for OUT.glb only the scene is written, without baking again.
- --size: side of the image. --ao: strength of the soft contact shadow (0 to 1). --lift: brightens the colours.
"""
import argparse, os, sys, time
import bpy, numpy as np
ap = argparse.ArgumentParser(); ap.add_argument("blend"); ap.add_argument("out"); ap.add_argument("--size", type=int, default=1024)
ap.add_argument("--ao", type=float, default=.65); ap.add_argument("--lift", type=float, default=1.0); ap.add_argument("--render"); ap.add_argument("--only"); ap.add_argument("--scene")
a = ap.parse_args(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else None); t0 = time.time()
bpy.ops.wm.open_mainfile(filepath=os.path.abspath(a.blend)); S = bpy.context.scene; V = bpy.context.view_layer
if bpy.context.object and bpy.context.object.mode != "OBJECT": bpy.ops.object.mode_set(mode="OBJECT")
S.render.engine = "CYCLES"; S.cycles.device = "CPU"; S.cycles.use_denoising = False
if a.render and S.camera:
    S.cycles.samples = 48; S.render.filepath = os.path.abspath(a.render); bpy.ops.render.render(write_still=True)
def scene():
    """The light and the eye of this scene in Aero's words. Blender: Z up, looks along -Z. Aero: Y up, looks along -Z, turns by yaw and pitch."""
    import math
    f = lambda v: ",".join(f"{x:.3f}".rstrip("0").rstrip(".") for x in v); at = lambda o: f((o.matrix_world.translation.x, o.matrix_world.translation.z, -o.matrix_world.translation.y))
    def turn(o):
        d = o.matrix_world.to_3x3() @ __import__("mathutils").Vector((0, 0, -1)); d.normalize(); x, y, z = d.x, d.z, -d.y
        return f((math.degrees(math.atan2(-x, -z)), math.degrees(math.asin(max(-1, min(1, y))))))
    def hue(c):   # Blender's light colours are linear, Aero's are as on a screen
        m = max(max(c), 1e-6); return f([x * 12.92 if x <= .0031308 else 1.055 * x ** (1 / 2.4) - .055 for x in (y / m for y in c)]), m
    w = S.world; bg = next((n for n in w.node_tree.nodes if n.type == "BACKGROUND"), None) if w and w.node_tree else None
    c, k = (list(bg.inputs[0].default_value)[:3], bg.inputs[1].default_value) if bg else ((.05, .05, .05), 1)
    out = [f"# From {os.path.basename(a.blend)}. The light is live in Aero: change it here.", f"add sky sky hour=14 clouds=0.1 light={min(10, max(.05, k * sum(c) / 3 * SKY)):.2f}"]
    for o in S.objects:
        if o.type != "LIGHT" or o.hide_render: continue
        l = o.data; c, m = hue(l.color); n = "".join(q if q.isalnum() else "-" for q in o.name.lower()); e = l.energy * m
        if l.type == "SUN": out.append(f"add {n} place rotation={turn(o)} light kind=sun color={c} power={e * SUN:.0f}")
        else:   # watts of a lamp that shines all around, to candela
            cd = e / (4 * math.pi) * LAMP; size = getattr(l, "shadow_soft_size", .1) if l.type != "AREA" else l.size / 2
            out.append(f"add {n} place position={at(o)} rotation={turn(o)} light kind={'spot' if l.type != 'POINT' else 0} color={c} power={cd:.0f} reach={min(60, max(4, (e / 2) ** .5)):.0f} size={size:.2f}" + (f" angle={l.spot_size / 2:.2f}" if l.type == "SPOT" else " angle=1.3" if l.type == "AREA" else ""))
    cam = S.camera
    if cam:
        r = S.render.resolution_y / max(S.render.resolution_x, S.render.resolution_y); v = 2 * math.atan(math.tan(cam.data.angle / 2) * r)
        out.append(f"add eye place position={at(cam)} rotation={turn(cam)} camera angle={v:.3f} metered=0 exposure={EYE + S.view_settings.exposure:.1f}")
    return out
# Measured side by side with Blender's Standard view: a sun of 4 is Aero's daylight of 100, a lamp follows from Aero's own units, and
# with a fixed exposure of 2 the pictures are about equally bright. `metered=1 exposure=0` gives the game its automatic eye back.
SUN, SKY, LAMP, EYE = 25.0, 4.2, 100.0, 2.0
lines = scene() if a.scene else []
if a.scene and a.out == "-": open(a.scene, "w").write("\n".join(lines) + "\n"); print("\n".join(lines)); sys.exit()
pool = bpy.data.collections[a.only].all_objects if a.only else S.objects
obs = [o for o in pool if o.type in {"MESH", "CURVE", "SURFACE", "FONT", "META"} and not o.hide_render and o.visible_get() and not o.get("aero_skip")]
assert obs, "no visible models in this file"
# Objects are baked one after another, so the border painted round an island must be narrower than the gap to the next one.
GAP = max(4, a.size // 170); BORDER = max(1, GAP // 2 - 1)
def pick(l):
    bpy.ops.object.select_all(action="DESELECT")
    for o in l: o.select_set(True)
    V.objects.active = l[0]
S.frame_set(S.frame_start)
rest = [(r, r.data.pose_position) for r in S.objects if r.type == "ARMATURE"]
for r, _ in rest: r.data.pose_position = "REST"
V.update()
# Shape: modifiers applied, each object with a mesh of its own.
for o in obs:
    pick([o])
    arm = [(m.name, m.object) for m in o.modifiers if m.type == "ARMATURE"] if o.type == "MESH" else []
    if o.type == "MESH" and o.data.shape_keys:   # faces: shape keys can't live through applied modifiers, so those are left out
        left = [m.name for m in o.modifiers if m.type != "ARMATURE"]
        if left: print(f"WARNING {o.name} has shape keys, so these modifiers are not in the model: {', '.join(left)}. Apply them in Blender first.")
        for n in left: o.modifiers.remove(o.modifiers[n])
        o.active_shape_key_index = 0; o.data = o.data.copy(); continue
    for n, _ in arm: o.modifiers.remove(o.modifiers[n])
    bpy.ops.object.make_single_user(object=False, obdata=True, material=False, animation=False)
    bpy.ops.object.convert(target="MESH")
    for n, r in arm: m = o.modifiers.new(n, "ARMATURE"); m.object = r
obs = [o for o in obs if len(o.data.polygons)]
blank = bpy.data.materials.new("blank"); blank.use_nodes = True
for o in obs:
    if not any(s.material for s in o.material_slots): o.data.materials.clear(); o.data.materials.append(blank)
    for s in o.material_slots: s.material = s.material or blank
    while len(o.data.uv_layers) > 7: o.data.uv_layers.remove(o.data.uv_layers[-1])
    u = o.data.uv_layers.new(name="aero"); o.data.uv_layers.active = u   # its own UV map, so that materials still read the old one
pick(obs); bpy.ops.object.mode_set(mode="EDIT"); bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.smart_project(angle_limit=1.15, island_margin=GAP / a.size, scale_to_bounds=False)
bpy.ops.uv.average_islands_scale(); bpy.ops.uv.pack_islands(margin_method="FRACTION", margin=GAP / a.size); bpy.ops.object.mode_set(mode="OBJECT")
mats = {s.material for o in obs for s in o.material_slots}
def bake(kind, samples, data=False, **k):
    im = bpy.data.images.new(kind, a.size, a.size, float_buffer=True); im.colorspace_settings.name = "Non-Color" if data else "Linear Rec.709"
    for m in mats:
        m.use_nodes = True; nt = m.node_tree; n = nt.nodes.get("aero_target") or nt.nodes.new("ShaderNodeTexImage"); n.name = "aero_target"; n.image = im
        for x in nt.nodes: x.select = False
        n.select = True; nt.nodes.active = n
    S.cycles.samples = samples; S.render.bake.margin = BORDER; S.render.bake.use_clear = True; bpy.ops.object.bake(type=kind, **k)
    return np.array(im.pixels[:], np.float32).reshape(-1, 4)
# Metal has no diffuse colour, so its base colour is baked as if it weren't metal.
undo = []
for m in mats:
    m.use_nodes = True
    for n in m.node_tree.nodes:
        if n.type == "BSDF_PRINCIPLED":
            s = n.inputs["Metallic"]
            for l in list(s.links): m.node_tree.links.remove(l)
            s.default_value = 0
col = bake("DIFFUSE", 8, pass_filter={"COLOR"})[:, :3]; glow = bake("EMIT", 4)[:, :3]; ao = bake("AO", 24, True)[:, :1]
rgb = np.clip(col * a.lift * (1 - a.ao + a.ao * ao) + glow, 0, 1); srgb = np.where(rgb <= .0031308, rgb * 12.92, 1.055 * rgb ** (1 / 2.4) - .055)
im = bpy.data.images.new("baked", a.size, a.size); im.pixels = np.hstack([srgb, np.ones_like(ao)]).ravel().tolist()
os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
im.filepath_raw = os.path.splitext(os.path.abspath(a.out))[0] + "-texture.png"; im.file_format = "PNG"; im.save(); im.pack()
M = bpy.data.materials.new("baked"); M.use_nodes = True; nt = M.node_tree; t = nt.nodes.new("ShaderNodeTexImage"); t.image = im
b = nt.nodes["Principled BSDF"]; nt.links.new(t.outputs["Color"], b.inputs["Base Color"]); b.inputs["Roughness"].default_value = .6
for o in obs:
    for u in [u.name for u in o.data.uv_layers if u.name != "aero"]: o.data.uv_layers.remove(o.data.uv_layers[u])
    o.data.materials.clear(); o.data.materials.append(M)
    for p in o.data.polygons: p.material_index = 0
for r, p in rest: r.data.pose_position = p
pick(obs + [r for r, _ in rest])
def up(o):   # empties and bones that carry the models go along
    while o.parent: o = o.parent; o.hide_select = False; o.select_set(True)
for o in obs: up(o)
bpy.ops.export_scene.gltf(filepath=os.path.abspath(a.out), use_selection=True, export_apply=False, export_yup=True, export_animations=True)
for o in obs: o.data.calc_loop_triangles()
if a.scene:
    lines.append(f"add model place position=0,0,0 model shape=assets/{os.path.basename(a.out)}"); open(a.scene, "w").write("\n".join(lines) + "\n"); print("\n".join(lines))
print(f"ready: {a.out}  {sum(len(o.data.loop_triangles) for o in obs)} triangles, {len(obs)} objects, one {a.size} image, {os.path.getsize(a.out)//1024} KB, {time.time()-t0:.0f} s")
