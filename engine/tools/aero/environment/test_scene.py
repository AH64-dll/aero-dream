import json
from pathlib import Path
import tempfile
import unittest
from scene import generate, EXAMPLE


class Scenes(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.game = Path(self.tmp.name)
        self.recipe = self.game / "environment.json"
        self.start = self.game / "start.aero"
        self.start.write_bytes(b"add manual place\r\n")
        self.save(EXAMPLE)

    def save(self, obj):
        self.recipe.write_text(json.dumps(obj), encoding="utf-8")

    def test_dry_run_and_fresh_build(self):
        r = generate(self.game)
        self.assertEqual(len(r["objects"]), 6)
        self.assertFalse((self.game / "generated").exists())
        original = generate(self.game, True)
        self.assertEqual(r["objects"], original["objects"])
        self.assertEqual(generate(self.game, True)["writes"], 0)
        self.assertFalse(generate(self.game)["scene_changed"])
        second = self.game / "other"
        second.mkdir()
        (second / "start.aero").write_bytes(b"add manual place\r\n")
        (second / "environment.json").write_bytes(self.recipe.read_bytes())
        self.assertEqual(generate(second, True), original)
        self.assertEqual(self.start.read_bytes(), (second / "start.aero").read_bytes())

    def test_stable_ids_and_staged_commit(self):
        generate(self.game, True)
        with self.start.open("ab") as f:
            f.write(b"set manual.place.position=1,0,0\r\n")
        for i, field, val in [(0, "radius", 1.9), (1, "pitch", .22), (5, "count", 81)]:
            recipe = json.loads(self.recipe.read_text())
            obj = recipe["objects"][i]
            obj[field] = val
            self.save(recipe)
            previous = self.start.read_bytes()
            with self.assertRaises(InterruptedError):
                generate(self.game, True, before_commit=lambda: (_ for _ in ()).throw(InterruptedError()))
            self.assertEqual(self.start.read_bytes(), previous)
            result = generate(self.game, True)
            self.assertEqual([r["id"] for r in result["objects"] if r["status"] != "unchanged"], [obj["id"]])
            self.assertTrue(self.start.read_bytes().endswith(b"set manual.place.position=1,0,0\r\n"))

    def test_manual_edit_inside_block_is_protected(self):
        generate(self.game, True)
        self.start.write_bytes(self.start.read_bytes().replace(b"add steps ", b"add mine "))
        with self.assertRaisesRegex(ValueError, "manual change"):
            generate(self.game, True)

    def test_storage_only_moves_unreferenced_owned_meshes(self):
        from storage import report
        result = generate(self.game, True)
        old = [self.game / row["asset"] for row in result["objects"]]
        recipe = json.loads(self.recipe.read_text())
        recipe["objects"] = recipe["objects"][2:]
        self.save(recipe)
        generate(self.game, True)
        pin = Path(str(old[0])+".pin")
        pin.touch()
        dry = report(self.game)
        self.assertEqual([c["name"] for c in dry["candidates"]],[old[1].name])
        self.assertTrue(old[1].exists())
        moved = report(self.game, True)
        self.assertEqual(moved["quarantined"], [old[1].name])
        self.assertTrue((Path(moved["recovery"]) / old[1].name).is_file())
        self.assertTrue(old[0].exists())
        self.assertFalse(generate(self.game)["scene_changed"])
        self.assertEqual(generate(self.game)["writes"],0)

    def test_sloped_wall_and_surface_only_edit(self):
        item = dict(id="border",kind="wall",path=[[0,0,0],[0,1,-3],[1,1.2,-5]],
                    courses=3, rise=.2, colors=["977263","857148"])
        doc=dict(version=1,objects=[item])
        self.save(doc)
        r=generate(self.game,True)["objects"][0]
        self.assertEqual(r["surface"],"stone")
        self.assertGreater(r["max_m"][1],1.8)
        self.assertLess(r["min_m"][1],.01)
        self.assertIn("profile=3",self.start.read_text())
        item["surface"]="timber"
        self.save(doc)
        result=generate(self.game,True)
        self.assertEqual(result["writes"],0)
        self.assertEqual(result["objects"][0]["status"],"changed")
        self.assertIn("profile=4",self.start.read_text())
        for bad in [dict(path=[[0,0,0],[0,1,0]]), dict(courses=0), dict(surface="ston")]:
            self.save(dict(version=1,objects=[dict(item,**bad)]))
            with self.assertRaises(ValueError):
                generate(self.game,True)

    def test_positive_yaw_and_unrotated_negative_z_bounds(self):
        from scene import transform
        self.assertEqual(transform((1,2,-6),(3,4,5),0), (4,6,-1))
        a=transform((1,2,-6),(3,4,5),90)
        for got, expected in zip(a,(-3,6,4)):
            self.assertAlmostEqual(got,expected)
        self.save(dict(version=1,objects=[dict(id="rail",kind="sweep",path=[[0,0,-1],[0,0,-4]],radius=.05)]))
        r=generate(self.game)["objects"][0]
        self.assertLess(r["max_m"][2],0)
        self.assertAlmostEqual(r["min_m"][2],-4)

    def test_range_and_typo(self):
        for param in [dict(radius=-1), dict(raduis=25), dict(id="../example"), dict(id="manual")]:
            obj = dict(EXAMPLE["objects"][0], **param)
            self.save(dict(version=1, objects=[obj]))
            with self.assertRaises(ValueError):
                generate(self.game, True)


if __name__ == "__main__":
    unittest.main()
