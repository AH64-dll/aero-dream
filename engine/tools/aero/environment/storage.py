"""Read-only byte counts by default. Only versioned, verified recipe assets may be quarantined."""
import argparse
from collections import defaultdict
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import time


def allocation(path, stat):
    if hasattr(stat, "st_blocks"):
        return stat.st_blocks * 512
    if os.name == "nt":
        hi = ctypes.c_uint32()
        query = ctypes.windll.kernel32.GetCompressedFileSizeW
        query.restype = ctypes.c_uint32
        lo = query(str(path), ctypes.byref(hi))
        if lo != 0xffffffff:
            return (hi.value << 32) + lo
    return None


def refs(root):
    found = set()
    for path in root.rglob("*"):
        parts = path.relative_to(root).parts
        if parts[0] in (".aero","generated") or not path.is_file() or path.is_symlink():
            continue
        if path.suffix.lower() in (".aero",".json",".rs",".shape",".txt",".md",".toml"):
            text = path.read_text(encoding="utf-8-sig",errors="replace")
            found.update(x.lower() for x in re.findall(r"[\w-]+-[0-9a-fA-F]{16}\.glb",text))
    return found


def category(parts):
    if parts[0] != ".aero":
        return "generated" if parts[0] == "generated" else "project"
    for i, part in enumerate(parts):
        if part.endswith(".film"):
            return "takes/" + "/".join(parts[1:i+1])
    if len(parts)>2 and parts[1]=="cache":
        return "cache/" + (parts[2] if len(parts)>3 else "index")
    return parts[1] if len(parts)>2 else "runtime"


def report(root, quarantine=False):
    root=root.resolve(strict=True)
    if not (root/"start.aero").is_file() or (root/".aero"/"shipped").exists():
        raise ValueError("storage needs a development project")
    protected=refs(root)
    totals=defaultdict(lambda:dict(files=0,logical_bytes=0,allocated_bytes=0,unknown_allocations=0))
    moves=[]
    seen=set()
    for folder, subdirs, files in os.walk(root,followlinks=False):
        base=Path(folder)
        subdirs[:]=[f for f in subdirs if not (base/f).is_symlink() and (base/f).resolve().parent==base]
        for f in files:
            p=base/f
            if p.is_symlink() or not p.is_file():
                continue
            stat=p.stat()
            bucket=totals[category(p.relative_to(root).parts)]
            bucket["files"]+=1
            bucket["logical_bytes"]+=stat.st_size
            key=stat.st_dev,stat.st_ino
            if key not in seen:
                seen.add(key)
                n=allocation(p,stat)
                if n is None:bucket["unknown_allocations"]+=1
                else:bucket["allocated_bytes"]+=n
            if base!=root/"generated" or f.lower() in protected or (base/".pin").exists() or (base/(f+".pin")).exists():
                continue
            match=re.fullmatch(r"[a-z][a-z0-9_-]{0,47}-([0-9a-f]{16})\.glb",f)
            if match and hashlib.sha256(p.read_bytes()).hexdigest()[:16]==match[1]:
                moves.append(dict(name=f,logical_bytes=stat.st_size))
    result=dict(groups=totals,candidates=moves,quarantined=[],dry_run=not quarantine)
    if quarantine and moves:
        state=root/".aero"
        dst=state/"recovery"/str(time.time_ns())
        if state.resolve().parent!=root or (state/"recovery").resolve().parent!=state:
            raise ValueError("refusing linked recovery directory")
        if (state/"live").exists() or list(state.glob("reviews/*/live")):
            raise ValueError("close active players and review sessions before moving old models")
        dst.mkdir(parents=True)
        result["recovery"]=str(dst)
        for row in moves:
            f=row["name"]
            src=root/"generated"/f
            if f in refs(root) or (src.parent/".pin").exists() or (src.parent/(f+".pin")).exists():
                continue
            if src.resolve().parent==root/"generated" and hashlib.sha256(src.read_bytes()).hexdigest()[:16]==f[-20:-4]:
                src.rename(dst/f)
                result["quarantined"].append(f)
    return result


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game",type=Path)
    parser.add_argument("--quarantine",action="store_true")
    args=parser.parse_args()
    try:
        print(json.dumps(report(args.game,args.quarantine)))
    except (ValueError,OSError) as e:
        sys.exit(str(e))
