import json
import math
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

from scene import generate, EXAMPLE
from geometry import build, Mesh


def png(size, pixel):
    def chunk(name, data):
        return struct.pack(">I", len(data))+name+data+struct.pack(">I", zlib.crc32(name+data))
    raw = b"".join(b"\0"+b"".join(bytes(pixel(x, y)) for x in range(size)) for y in range(size))
    return (b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw))+chunk(b"IEND", b""))


class MaterialTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.source = self.root/"start.aero"
        self.source.write_bytes(b"")
        self.image = self.root/"tile.png"
        self.image.write_bytes(png(8, lambda x, y: (x*20, y*20, 128)))
        self.preset = dict(maps=dict(albedo="tile.png", normal="tile.png", orm="tile.png"), tile_m=[2, .5])
        self.obj = dict(kind="profile", rings=[[0, 1], [2, 1], [2, 0]], id="post", material="paint")

    def plan(self, **kwargs):
        spec = dict(version=1, materials=dict(paint=self.preset), objects=[self.obj])
        (self.root/"environment.json").write_text(json.dumps(spec))
        return generate(self.root, True, **kwargs)["objects"][0]

    def test_glb_contains_maps_and_coordinates(self):
        result = self.plan()
        self.assertEqual(result["maps"]["orm"]["size_px"], [8, 8])
        blob = (self.root/result["asset"]).read_bytes()
        size = struct.unpack_from("<I", blob, 12)[0]
        doc = json.loads(blob[20:20+size])
        data = blob[28+size:]
        self.assertEqual(len(data), doc["buffers"][0]["byteLength"])
        self.assertEqual(len(doc["images"]), 1)
        view = doc["bufferViews"][doc["images"][0]["bufferView"]]
        a = view["byteOffset"]
        self.assertEqual(data[a:a+view["byteLength"]], self.image.read_bytes())
        mat = doc["materials"][0]
        self.assertEqual(mat["normalTexture"], mat["occlusionTexture"])
        self.assertEqual(mat["pbrMetallicRoughness"]["metallicFactor"], 1)
        uv = doc["accessors"][doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"]]
        self.assertEqual(uv["count"], doc["accessors"][0]["count"])
        offset = doc["bufferViews"][uv["bufferView"]]["byteOffset"]
        u, v, s, t, p, q = struct.unpack_from("<6f", data, offset)
        self.assertAlmostEqual(s-u, math.tau/32/2)
        self.assertAlmostEqual(v-q, 4)
        self.assertEqual(result["asset"], self.plan()["asset"])
        self.image.write_bytes(png(8, lambda x, y: (0, 255, 0)))
        self.assertNotEqual(result["asset"], self.plan()["asset"])

    def test_cylinder_front_is_continuous(self):
        mesh = build(dict(kind="profile", rings=[[0, 1], [1, 1]], sides=32), 1)
        uv = mesh.coordinates([.5, .5])
        self.assertAlmostEqual(uv[-3][0]-uv[0][0], round(uv[-3][0]-uv[0][0]))

    def test_metric_scale(self):
        for size in (.5, 1, 4):
            mesh = Mesh()
            mesh.quad((0, 0, 0), (size, 0, 0), (size, size, 0), (0, size, 0), (1, 1, 1))
            a, b, c, d = mesh.coordinates([.25, .5])
            self.assertAlmostEqual(math.dist(a, b), size*4)
            self.assertAlmostEqual(math.dist(b, c), size*2)

    def test_recipe_coordinates(self):
        for obj in EXAMPLE["objects"]+[dict(kind="wall", path=[[0,0,0],[2,.5,0]])]:
            mesh = build(obj, 7)
            coords = mesh.coordinates([1, 1])
            self.assertEqual(len(coords), len(mesh.p))
            for k in range(0, len(mesh.indices), 3):
                a, b, c = (coords[i] for i in mesh.indices[k:k+3])
                area = (b[0]-a[0])*(c[1]-a[1])-(c[0]-a[0])*(b[1]-a[1])
                self.assertGreater(abs(area), 1e-15, (obj["kind"], k))

    def test_unsafe_paths_bad_images_and_scale(self):
        for value in ("../tile.png", "missing.png", str(self.image.resolve()), 2):
            self.preset["maps"]["albedo"] = value
            with self.assertRaisesRegex(ValueError, "materials.paint.maps.albedo"):
                self.plan()
        self.preset["maps"]["albedo"] = "tile.png"
        self.preset["tile_m"] = [0, 1]
        with self.assertRaisesRegex(ValueError, "tile_m"):
            self.plan()
        self.preset["tile_m"] = [1, 1]
        self.image.write_bytes(self.image.read_bytes()[:-5])
        with self.assertRaisesRegex(ValueError, "PNG"):
            self.plan()
        self.assertFalse((self.root/"generated").exists())

    def test_source_change_before_publication(self):
        with self.assertRaisesRegex(ValueError, "changed during generation"):
            self.plan(before_commit=lambda: self.image.write_bytes(png(4, lambda x, y: (0, 0, 0))))
        self.assertEqual(self.source.read_bytes(), b"")
