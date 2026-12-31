#!/usr/bin/env python3
"""A loudspeaker made only by script: bevelled shapes, painted materials with worn edges, a part that moves, sun, sky and camera.

  python3 example.py speaker.blend [PICTURE.png]

Copy it for a new model. It needs Blender as a Python module (`pip install bpy`, Blender 5), no window."""
import math, os, sys
import bpy
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
S = bpy.context.scene
parts = []

def painted(name, light, dark, size, edge=(.75, .7, .62), rough=.55):
    """Two tones in soft patches, and bare edges where hands and feet rub. Colours are linear, size is patches per metre."""
    m = bpy.data.materials.new(name); m.use_nodes = True; N, L = m.node_tree.nodes, m.node_tree.links; out = N["Principled BSDF"]
    def node(kind, **k):
        n = N.new("ShaderNode" + kind)
        for a, v in k.items(): setattr(n, a, v)
        return n
    def ramp(a, b, low, high, by):
        r = node("ValToRGB"); e = r.color_ramp.elements; e[0].position, e[1].position = a, b; e[0].color, e[1].color = (*low, 1), (*high, 1); L.new(by, r.inputs["Fac"]); return r.outputs["Color"]
    at = node("TexCoord").outputs["Object"]
    def noise(scale, detail=2):
        n = node("TexNoise"); n.inputs["Scale"].default_value, n.inputs["Detail"].default_value = scale, detail; L.new(at, n.inputs["Vector"]); return n.outputs["Fac"]
    paint = ramp(.46, .56, dark, light, noise(size, 6))
    # An edge is where the rounded normal differs from the real one. Noise breaks the line up.
    round_ = node("Bevel", samples=8); round_.inputs["Radius"].default_value = .035
    dot = node("VectorMath", operation="DOT_PRODUCT"); L.new(round_.outputs["Normal"], dot.inputs[0]); L.new(node("NewGeometry").outputs["Normal"], dot.inputs[1])
    bend = node("Math", operation="SUBTRACT"); bend.inputs[0].default_value = 1.02; L.new(dot.outputs["Value"], bend.inputs[1])
    rub = node("Math", operation="MULTIPLY"); L.new(bend.outputs[0], rub.inputs[0]); L.new(noise(9), rub.inputs[1])
    mix = node("Mix", data_type="RGBA"); L.new(ramp(.03, .06, (0, 0, 0), (1, 1, 1), rub.outputs[0]), mix.inputs["Factor"]); L.new(paint, mix.inputs[6]); mix.inputs[7].default_value = (*edge, 1)
    L.new(mix.outputs[2], out.inputs["Base Color"]); out.inputs["Roughness"].default_value = rough
    return m

def done(o, name, look, bevel, steps):
    o.name = name; o.data.materials.append(look); b = o.modifiers.new("bevel", "BEVEL"); b.width, b.segments, b.limit_method = bevel, steps, "ANGLE"; parts.append(o); return o

def box(name, at, size, look, bevel=.03, turn=0):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at, rotation=(0, 0, turn)); o = bpy.context.object; o.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True); return done(o, name, look, bevel, 2)

def lathe(name, at, outline, look, sides=14, closed=False):
    """Turns (radius, depth) pairs around the Y axis. closed puts a lid on the last ring."""
    ring = [2 * math.pi * k / sides for k in range(sides)]; v = [(r * math.cos(a), y, r * math.sin(a)) for r, y in outline for a in ring]
    f = [(i * sides + k, i * sides + (k + 1) % sides, (i + 1) * sides + (k + 1) % sides, (i + 1) * sides + k) for i in range(len(outline) - 1) for k in range(sides)]
    if closed: f.append(tuple(range(len(v) - sides, len(v))))
    m = bpy.data.meshes.new(name); m.from_pydata(v, [], f); o = bpy.data.objects.new(name, m); S.collection.objects.link(o); o.location = at
    bpy.ops.object.select_all(action="DESELECT"); o.select_set(True); bpy.context.view_layer.objects.active = o
    bpy.ops.object.mode_set(mode="EDIT"); bpy.ops.mesh.select_all(action="SELECT"); bpy.ops.mesh.normals_make_consistent(inside=False); bpy.ops.object.mode_set(mode="OBJECT")
    return done(o, name, look, .012, 1)

red, dark = painted("red", (.38, .05, .035), (.24, .03, .03), 2.2), painted("dark", (.045, .04, .05), (.09, .08, .09), 6, (.3, .28, .26), .8)
teal, gold = painted("teal", (.02, .33, .33), (.015, .2, .22), 4), painted("gold", (.75, .42, .06), (.5, .24, .03), 5, rough=.35)
box("cabinet", (0, 0, 1.1), (1.3, .9, 2.1), red, .05); box("front", (0, -.46, 1.1), (1.12, .06, 1.92), dark, .02)
for n, z, r in (("low", .62, .44), ("high", 1.5, .33)):
    lathe(n + "_ring", (0, -.49, z), [(r * 1.18, .02), (r * 1.18, -.07), (r * 1.02, -.09), (r * .95, -.05)], teal)
    lathe(n + "_cone", (0, -.49, z), [(r * .97, -.05), (r * .42, .05), (r * .36, 0), (r * .2, -.05)], dark, closed=True)
    lathe(n + "_cap", (0, -.49, z), [(r * .3, 0), (r * .27, -.06), (r * .12, -.1)], gold, 10, True)
for x in (-1, 1):
    box("plate", (x * .42, -.5, 1.93), (.2, .08, .12), gold, .015); box("handle", (x * .68, 0, 1.5), (.06, .4, .12), gold, .02)
    for y in (-1, 1): box("foot", (x * .5, y * .3, .03), (.18, .18, .1), dark, .02)

# A part that moves: its origin is where it turns, its child goes along, and the name of its action is the name of the clip.
radio = box("radio", (.1, .02, 2.3), (.62, .36, .3), teal, .04, .3); face = box("radio_face", (.05, -.17, 2.31), (.4, .05, .18), dark, .015, .3)
bpy.context.view_layer.update(); face.parent = radio; face.matrix_parent_inverse = radio.matrix_world.inverted()
for frame, turn in ((1, 0), (12, .6), (24, 0), (36, -.6), (48, 0)): radio.rotation_euler.z = .3 + turn; radio.keyframe_insert("rotation_euler", frame=frame)
radio.animation_data.action.name = "wiggle"; S.frame_start, S.frame_end = 1, 48; S.frame_set(1)

# Light and eye. The ground is only for the picture: aero_skip keeps it out of the game.
bpy.ops.mesh.primitive_plane_add(size=30); ground = bpy.context.object; ground["aero_skip"] = 1
g = bpy.data.materials.new("ground"); g.use_nodes = True; g.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (.33, .25, .17, 1); ground.data.materials.append(g)
sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN")); S.collection.objects.link(sun)
sun.data.energy, sun.data.angle, sun.data.color = 4, .03, (1, .9, .76); sun.rotation_euler = (math.radians(48), 0, math.radians(-38))
S.world = bpy.data.worlds.new("sky"); S.world.use_nodes = True; b = S.world.node_tree.nodes["Background"]; b.inputs[0].default_value, b.inputs[1].default_value = (.45, .6, .9, 1), .7
eye = bpy.data.objects.new("eye", bpy.data.cameras.new("eye")); S.collection.objects.link(eye); S.camera = eye
eye.location = (2.5, -4.2, 2.1); eye.rotation_euler = (Vector((0, 0, 1.15)) - eye.location).to_track_quat("-Z", "Y").to_euler(); eye.data.angle = math.radians(40)
S.render.engine, S.cycles.samples, S.cycles.use_denoising = "CYCLES", 48, False; S.render.resolution_x = S.render.resolution_y = 640; S.view_settings.view_transform = "Standard"

bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(sys.argv[1]))
if len(sys.argv) > 2: S.render.filepath = os.path.abspath(sys.argv[2]); bpy.ops.render.render(write_still=True)
