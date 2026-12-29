import json
import tempfile
import unittest
from pathlib import Path

from placement import top_at
from scene import generate


class Placement(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.game = Path(folder.name)
        self.start = self.game / "start.aero"
        self.start.write_bytes(b"add manual place\r\n")
        self.prop = dict(id="prop", kind="profile", position=[0, 2, 0],
                         rings=[[0, .1], [.2, .1], [.2, 0]])
        self.base = dict(id="base", kind="profile", rings=[[0, 1], [1, 1], [1, 0]])
        self.rule = dict(id="prop", kind="support", target="base")
        self.doc = dict(version=1, objects=[self.prop, self.base], checks=[self.rule])

    def run_plan(self):
        (self.game/"environment.json").write_text(json.dumps(self.doc))
        return generate(self.game, True)

    def test_failed_plan_never_publishes(self):
        r = self.run_plan()
        self.assertFalse(r["ok"] or r["applied"])
        self.assertEqual(r["checks"][0]["code"], "floating")
        self.assertEqual(r["checks"][0]["suggested_origin_y_m"], 1)
        self.assertFalse((self.game/"generated").exists())
        self.assertEqual(self.start.read_bytes(), b"add manual place\r\n")
        self.prop["position"][1] = 1
        self.assertTrue(self.run_plan()["applied"])
        prior = self.start.read_bytes()
        self.prop["position"][1] = .8
        self.prop["color"] = "112233"
        self.assertEqual(self.run_plan()["checks"][0]["code"], "buried")
        self.assertEqual(self.start.read_bytes(), prior)
        self.assertEqual(len(list((self.game/"generated").glob("*.glb"))), 2)

    def test_rotated_anchors_and_no_hit(self):
        self.rule.update(points=[[1, 0, 0], [-1, 0, 0]], clearance_m=1)
        self.prop.update(position=[0, 2, 1], yaw=90)
        a, b = self.run_plan()["checks"]
        self.assertTrue(a["ok"])
        self.assertAlmostEqual(a["world_m"][2], 0)
        self.assertEqual(b["code"], "no_surface")
        self.assertNotIn("suggested_origin_y_m", b)

    def test_slope_and_winding(self):
        vertices = [(0, 0, 0), (1, 1, 0), (0, 0, 1)]
        for order in ([0, 1, 2], [2, 1, 0]):
            h, n = top_at((vertices, order), .25, .1)
            self.assertAlmostEqual(h, .25)
            self.assertAlmostEqual(n[1], .5**.5)
            self.assertLess(n[0], 0)
        self.base.update(rings=[[0, 1], [1, 0]])
        self.prop.update(position=[.5, .5, 0])
        self.rule.update(max_slope_deg=30)
        self.assertEqual(self.run_plan()["checks"][0]["code"], "steep")

    def test_clearance_and_plane(self):
        self.rule.update(target=1.95, clearance_m=.05)
        self.doc["checks"].append(dict(id="prop", kind="clearance", target="base", clearance_m=1))
        self.assertTrue(self.run_plan()["ok"])
        self.prop["position"][1] = .4
        hit = self.run_plan()["checks"][1]
        self.assertEqual(hit["code"], "bounds_too_close")
        self.assertAlmostEqual(hit["distance_m"], -.6)
        self.assertAlmostEqual(hit["shortfall_m"], 1.6)

    def test_material_overrides_and_scoped_change(self):
        self.doc["materials"] = dict(oak=dict(color="ca9159", surface="timber", roughness=.45))
        self.prop.update(material="oak", roughness=.25, position=[0, 1, 0])
        a, b = self.run_plan()["objects"]
        self.assertEqual((a["roughness"], a["surface"]), (.25, "timber"))
        self.doc["materials"]["oak"]["color"] = "ffeedd"
        c, d = self.run_plan()["objects"]
        self.assertNotEqual(a["asset"], c["asset"])
        self.assertEqual(b["asset"], d["asset"])
        self.assertEqual(d["status"], "unchanged")
        self.assertEqual(self.run_plan()["writes"], 0)

    def test_bad_references_and_tolerances(self):
        for patch in [dict(target="missing"), dict(target="prop"), dict(target=True),
                      dict(points=[]), dict(max_slope_deg=91), dict(tolerance_m=-1), dict(typo=2)]:
            self.doc["checks"] = [{**self.rule, **patch}]
            with self.assertRaises(ValueError):
                self.run_plan()
        self.doc["checks"] = []
        self.prop["material"] = "missing"
        with self.assertRaisesRegex(ValueError, "prop.material"):
            self.run_plan()
        self.assertFalse((self.game/"generated").exists())
