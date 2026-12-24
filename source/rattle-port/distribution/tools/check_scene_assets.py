#!/usr/bin/env python3
"""End-to-end local checks for static mesh admission and catalog-pinned saves."""
import argparse
import copy
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

TOOL = Path(__file__).with_name("import_static_obj.py")
OBJ = "v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvn 0 0 1\nf 1//1 2//1 3//1\n"
BASE = dict(format="aero-scene",version=2,id="mesh-check",camera=dict(eye=[0,0.4,4],target=[0,0,0],fov=50),
            environment={"sky":[0.04,0.08,0.12]},
            lights=dict(sun_direction=[-0.4,-1,-0.5],sun_color=[255,244,243],sun_intensity=1.8,
                        ambient_color=[244,244,244],ambient_intensity=0.8),
            templates=[],objects=[])


class Backend:
    def __init__(self, binary, workspace, catalog):
        self.cmd=[str(binary),"--scene",str(workspace),"--catalog",str(catalog)]
        self.rev=1

    def __enter__(self):
        env=os.environ.copy()
        env.setdefault("AERO_EGL","surfaceless")
        self.p=subprocess.Popen(self.cmd,env=env,text=True,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        return self

    def __exit__(self,*exc):
        self.p.stdin.close()
        try:
            self.p.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.p.kill()
            self.p.wait()
        self.p.stdout.close()
        self.p.stderr.close()

    def ask(self,op,expected_error=None,**kw):
        if op not in ("info","catalog"):
            kw["base"]=self.rev
        self.p.stdin.write(json.dumps(dict(op=op,**kw),separators=(",",":"))+"\n")
        self.p.stdin.flush()
        line=self.p.stdout.readline()
        if not line:
            raise EOFError(self.p.stderr.read())
        reply=json.loads(line)
        if expected_error is not None:
            assert not reply["ok"] and expected_error in reply["error"] and self.rev==reply["revision"], reply
            return
        assert reply["ok"],reply
        self.rev=reply["revision"]
        return reply["result"]

    def pixels(self,doc=None):
        kw={} if doc is None else {"document":doc}
        result=self.ask("preview",tick=0,reduced=True,**kw)
        assert result["origin"]=="offscreen"
        assert result["optics_snapshot_ready"] is False
        ppm=bytes.fromhex(result["ppm_hex"])
        assert ppm.startswith(b"P6\n")
        return ppm


def write(path,value):
    path.write_text(json.dumps(value,separators=(",",":"),ensure_ascii=False,allow_nan=False),encoding="utf-8")


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("graphical",type=Path,help="aero_lab_graphical with matching descriptor/resources alongside")
    ap.add_argument("catalog",type=Path)
    o=ap.parse_args()
    binary,catalog=o.graphical.resolve(),o.catalog.resolve()
    with tempfile.TemporaryDirectory(prefix="aero-assets-check-") as tmp:
        root=Path(tmp)
        base=root/"base.json"
        obj=root/"test.obj"
        out=root/"new.json"
        work=root/"main"
        work.mkdir()
        write(base,BASE)
        obj.write_text(OBJ,encoding="utf-8")
        run=[sys.executable,str(TOOL),str(obj),str(base),str(out),"--id","triangle","--material","lobby.coral"]
        good=subprocess.run(run,check=True,capture_output=True)
        original=out.read_bytes()
        assert subprocess.run(run,capture_output=True).returncode!=0 and out.read_bytes()==original
        assert base.read_text(encoding="utf-8")==json.dumps(BASE,separators=(",",":"))
        doc=json.loads(original)
        assert doc["version"]==3 and len(doc["meshes"])==1
        alpha=copy.deepcopy(doc); alpha["meshes"][0]["positions"][2][1]=0.3
        with Backend(binary,work,catalog) as b:
            state=b.ask("info")
            assert state["catalog_binding"]=="not-yet-saved"
            sky=b.pixels(BASE)
            model=b.pixels(doc)
            assert sky!=model
            changed=b.pixels(alpha)
            assert changed not in (sky,model)
            assert b.pixels(doc)==model
            assert b.pixels(BASE)==sky
            assert b.ask("info")["generation"]==0 and not list(work.iterdir())
            print("PASS OBJ geometry visible; different bytes in same slot refresh GPU cache; repeated source deterministic")
            bad_index=copy.deepcopy(doc);bad_index["meshes"][0]["indices"][0]=999
            zero=copy.deepcopy(doc);zero["meshes"][0]["normals"][0]=[0,0,0]
            degenerate=copy.deepcopy(doc);degenerate["meshes"][0]["indices"]=[0,0,2]
            miss=copy.deepcopy(doc);miss["objects"][0]["mesh"]="custom:no-such-mesh"
            wrong=copy.deepcopy(doc);wrong["version"]=2
            for bad,why in [(bad_index,"index out of range"),(zero,"unit length"),(degenerate,"degenerate"),
                            (miss,"unresolved"),(wrong,"unknown field")]:
                b.ask("edit",why,document=bad)
            assert b.ask("info")["document"]==state["document"]
            assert b.ask("open",document=doc)["document"]==doc
            assert b.ask("save")["generation"]==1
            pinned=work/"scene-00000000000000000001.json"
            pinned_data=pinned.read_bytes()
            assert json.loads(pinned_data)["format"]=="aero-scene-save"
            print("PASS custom asset validation rejects malformed imports without changing scene")
        with Backend(binary,work,catalog) as b:
            assert b.ask("info")["catalog_binding"]=="pinned"
            assert b.pixels()==model
        equivalent=root/"equivalent.aero"
        lines=catalog.read_text(encoding="utf-8").splitlines()
        equivalent.write_text("\n".join([lines[0],"# reordering and comments are nonsemantic",*reversed(lines[1:])])+"\n",encoding="utf-8")
        with Backend(binary,work,equivalent) as b:
            assert b.ask("info")["catalog_binding"]=="pinned"
            assert b.pixels()==model
        print("PASS canonically equivalent reordered catalog is accepted")
        alt=root/"alternate.aero"
        alt.write_text(re.sub(r"albedo=[0-9.,]+","albedo=0.03,0.85,0.34",catalog.read_text(encoding="utf-8")),encoding="utf-8")
        with Backend(binary,work,alt) as b:
            try:
                b.ask("info")
            except EOFError as e:
                assert "scene catalog mismatch" in str(e),str(e)
            else:
                raise AssertionError("changed catalog was accepted")
        assert pinned.read_bytes()==pinned_data
        print("PASS save/restart renders same bytes; drifted catalog refused")
        legacy=root/"legacy";legacy.mkdir()
        old=legacy/"scene-00000000000000000001.json"
        write(old,BASE);orig=old.read_bytes()
        with Backend(binary,legacy,catalog) as b:
            assert b.ask("info")["catalog_binding"]=="legacy-unpinned"
            b.ask("open",document=json.loads(pinned_data))
            assert b.ask("save")["generation"]==2
        assert old.read_bytes()==orig
        with Backend(binary,legacy,catalog) as b:
            assert b.ask("info")["catalog_binding"]=="pinned"
            assert b.pixels()==model
        print("PASS legacy read warns, explicit save pins without writing prior generation")
        imported=root/"no-shared-material";imported.mkdir()
        with Backend(binary,imported,alt) as b:
            b.ask("open","scene catalog mismatch",document=json.loads(pinned_data))
            assert b.ask("info")["generation"]==0
        print("PASS Open JSON cannot silently rebind sealed generations")


if __name__=="__main__":
    main()
