#!/usr/bin/env python3
"""Makes what other people download: python scripts/package.py [--no-editor] [--no-build] [--out FOLDER]

Windows: AeroEngine-VERSION-windows.zip and an installer with the same files. Linux: AeroEngine-VERSION-linux.tar.gz.
Each is made on its own system. Whoever gets one needs nothing else but the free Rust compiler, for games with code.
"""
import argparse
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

ENGINE = Path(__file__).resolve().parent.parent
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
VERSION = re.search(r'version = "(.+?)"', (ENGINE / "Cargo.toml").read_text(encoding="utf8")).group(1)
NAME = f"AeroEngine-{VERSION}-{'windows' if WINDOWS else 'linux'}"
# Files that every Windows has. Any other library has to come along.
SYSTEM = re.compile(r"^(api-ms-|ext-ms-)|^(kernel32|user32|advapi32|gdi32|ntdll|ole32|oleaut32|shell32|shlwapi|ws2_32|bcrypt|"
                    r"bcryptprimitives|combase|dwmapi|imm32|setupapi|version|winmm|uxtheme|dxgi|d3d11|d3d12|d3dcompiler_47|"
                    r"dcomp|propsys|userenv|msvcrt|ucrtbase|crypt32|comctl32|comdlg32|opengl32|secur32|uiautomationcore|"
                    r"usp10|dwrite|cfgmgr32|rpcrt4|mmdevapi|avrt|powrprof|vulkan-1|shcore|normaliz|dbghelp|iphlpapi)\.dll$", re.I)


def run(command, folder=ENGINE, **more):
    print("+", " ".join(map(str, command)), flush=True)
    if subprocess.run(command, cwd=folder, **more).returncode:
        sys.exit(f"FAILED {' '.join(map(str, command))}")


def put(source, to):
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, to)
    shutil.copymode(source, to)


def kept(folder):
    """What Git knows of it, so that nothing private or half made gets out."""
    said = subprocess.run(["git", "ls-files", "-z", "--", str(folder)], cwd=ENGINE, capture_output=True, check=True)
    return [Path(p) for p in said.stdout.decode("utf8").split("\0") if p]


def script_crates():
    """The crates that a game's code is compiled with, and nothing more."""
    said = subprocess.run(["cargo", "metadata", "--offline", "--no-deps", "--format-version=1"], cwd=ENGINE,
                          capture_output=True, check=True, text=True, encoding="utf8")
    all = {p["name"]: p for p in json.loads(said.stdout)["packages"]}
    found, left = [], ["aero-script"]
    while left:
        name = left.pop()
        if name not in found:
            found.append(name)
            left += [d["name"] for d in all[name]["dependencies"] if d["kind"] is None]
    return sorted(found)


def libraries(program):
    """The names of all .dll files that a Windows program asks for when it starts."""
    data = program.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    sections = [struct.unpack_from("<4I", data, pe + 24 + optional + 40 * i + 8) for i in range(count)]

    def at(address):
        for size, start, raw_size, raw in sections:
            if start <= address < start + max(size, raw_size):
                return address - start + raw
        raise ValueError(f"{program}: no section holds {address:#x}")

    table = struct.unpack_from("<I", data, pe + 24 + 112 + 8)[0]
    names, place = [], at(table) if table else None
    while place:
        name = struct.unpack_from("<I", data, place + 12)[0]
        if not name:
            break
        start = at(name)
        names.append(data[start:data.index(b"\0", start)].decode())
        place += 20
    return names


def bring_libraries(bin, near):
    """Copies every library that isn't part of Windows, and those that these ask for."""
    left = list(bin.glob("*.exe")) + list(bin.glob("*.dll"))
    while left:
        for name in libraries(left.pop()):
            if SYSTEM.match(name) or (bin / name).exists():
                continue
            found = next((folder / name for folder in near if (folder / name).is_file()), None)
            if not found:
                sys.exit(f"nobody knows where {name} is, and Windows doesn't have it")
            print(f"  with {found}")
            put(found, bin / name)
            left.append(bin / name)


def borrowed(to, cargo_home):
    """The licences of everything in the editor that others wrote."""
    said = subprocess.run(["cargo", "metadata", "--offline", "--format-version=1", "--filter-platform", target()],
                          cwd=ENGINE / "editor", capture_output=True, text=True, encoding="utf8", env=cargo_home)
    if said.returncode:
        sys.exit(said.stderr)
    known = json.loads(said.stdout)
    used, left = set(), [known["resolve"]["root"]]
    edges = {n["id"]: [d["pkg"] for d in n["deps"] if any(k["kind"] is None for k in d["dep_kinds"])] for n in known["resolve"]["nodes"]}
    while left:
        one = left.pop()
        if one not in used:
            used.add(one)
            left += edges[one]
    parts = ["The editor is built with Rune and these packages. Everything else in the engine was written for it.\n"]
    for package in sorted((p for p in known["packages"] if p["id"] in used and p["source"]), key=lambda p: p["name"]):
        parts.append(f"\n{'=' * 100}\n{package['name']} {package['version']}: {package['license'] or 'see below'}\n")
        folder = Path(package["manifest_path"]).parent
        texts = sorted(p for p in folder.iterdir() if p.is_file() and re.match(r"(?i)(licen[sc]e|copying|notice)", p.name))
        parts += [f"\n--- {p.name}\n{p.read_text(encoding='utf8', errors='replace').strip()}\n" for p in texts]
    to.parent.mkdir(parents=True, exist_ok=True)
    to.write_text("".join(parts), encoding="utf8", newline="\n")


def target():
    said = subprocess.run(["rustc", "-vV"], cwd=ENGINE, capture_output=True, text=True, check=True).stdout
    return re.search(r"host: (\S+)", said).group(1)


def main():
    asks = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asks.add_argument("--no-editor", action="store_true", help="leave it out; building it fetches Rune once")
    asks.add_argument("--no-build", action="store_true", help="take the programs that are there")
    asks.add_argument("--only-build", action="store_true", help="make the programs and stop, to package them on another system")
    asks.add_argument("--out", type=Path, default=ENGINE / "target/package")
    asked = asks.parse_args()
    release, editor = ENGINE / "target/release", ENGINE / "target/editor/release"
    programs = ["aero", "aero-run"]
    # Without the notes for debuggers they are a tenth as large.
    small = {**os.environ, "CARGO_PROFILE_RELEASE_STRIP": "symbols", "CARGO_PROFILE_RELEASE_DEBUG": "0", "AERO_PACKAGED": "1"}
    # Nor do they tell the name and the folders of whoever built them. This replaces the flags in .cargo/config.toml.
    cargo_home = os.environ.get("CARGO_HOME") or Path.home() / ".cargo"
    hidden = {Path.home(): "home", ENGINE.parent: "aero", Path(cargo_home): "cargo"}
    small["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(["-Ctarget-cpu=x86-64-v3"] + [f"--remap-path-prefix={Path(k)}={v}" for k, v in hidden.items()])
    if not asked.no_build:
        run(["cargo", "build", "--offline", "--release"] + [w for p in programs for w in ("-p", p)], env=small)
        if not asked.no_editor:
            run(["cargo", "build", "--release"], ENGINE / "editor", env={**small, "CARGO_TARGET_DIR": str(ENGINE / "target/editor")})
    if asked.only_build:
        return

    if WINDOWS:
        # The installer is alone when it starts, so it carries every library that Windows doesn't have.
        run(["cargo", "rustc", "--offline", "--release", "-p", "aero-setup", "--target-dir", asked.out / "alone", "--",
             "-C", "target-feature=+crt-static"], env=small)
        setup_program = asked.out / "alone/release/aero-setup.exe"
        missing = [n for n in libraries(setup_program) if not SYSTEM.match(n)]
        if missing:
            sys.exit(f"the installer would not start without {', '.join(missing)}")

    root = asked.out / NAME
    if root.exists():
        shutil.rmtree(root)
    bin = root / "bin"
    for name in ("aero", "aero-run"):
        put(release / f"{name}{EXE}", bin / f"{name}{EXE}")
    if not asked.no_editor:
        put(editor / f"aero-editor{EXE}", bin / f"aero-editor{EXE}")
        borrowed(root / "licenses/EDITOR.txt", small)
    if WINDOWS:
        put(ENGINE / "SDL2.dll", bin / "SDL2.dll")
        home = subprocess.run(["rustc", "--print", "sysroot"], cwd=ENGINE, capture_output=True, text=True, check=True).stdout.strip()
        near = [Path(home) / "bin", *(Path(p) for p in os.environ["PATH"].split(os.pathsep) if p)]
        bring_libraries(bin, near)

    crates = script_crates()
    for folder in ["shaders", "motions", "games"] + [f"crates/{name}" for name in crates]:
        for path in kept(folder):
            if "check_" not in path.name and "tests" not in path.name and path.suffix != ".sh":
                put(ENGINE / path, root / path)
    # `aero environment`, `compare` and `storage` are Python, and run from here.
    for path in kept("tools/aero/environment"):
        if path.suffix == ".py" and not path.name.startswith("test_"):
            put(ENGINE / path, root / path)
    members = ", ".join(f'"crates/{name}"' for name in crates)
    whole = (ENGINE / "Cargo.toml").read_text(encoding="utf8")
    whole = re.sub(r"members = .*\nexclude = .*\n", f"members = [{members}]\n", whole)
    (root / "Cargo.toml").write_text(whole, encoding="utf8", newline="\n")
    put(ENGINE / ".cargo/config.toml", root / ".cargo/config.toml")
    for path in kept("guide"):
        put(ENGINE / path, root / "docs" / path.name)
    put(ENGINE.parent / ".claude/skills/aero-game/SKILL.md", root / "docs/FOR-AGENTS.md")
    for path in sorted((ENGINE.parent / ".claude/skills/aero-game/more").glob("*.md")):
        put(path, root / "docs/more" / path.name)
    for name in ("aero-live", "aero-likeness", "aero-team", "aero-production"):
        put(ENGINE.parent / f".claude/skills/{name}/SKILL.md", root / f"docs/{name}.md")
    # This one has programs and pages of its own.
    for path in kept("../.claude/skills/aero-blender"):
        put(ENGINE / path, root / "docs/aero-blender" / str(path.as_posix()).split("aero-blender/", 1)[1])
    put(ENGINE.parent / "README.md", root / "README.md")
    for path in kept("licenses"):
        put(ENGINE / path, root / "licenses" / path.name)
    if (ENGINE.parent / "LICENSE").is_file():
        put(ENGINE.parent / "LICENSE", root / "LICENSE")
    else:
        print("WARNING there is no LICENSE yet, so nobody else may use what this makes")

    # A finished game made by the finished engine: that shows that nothing is missing, and leaves compiled shaders.
    tried = asked.out / "tried"
    shutil.copytree(root / "games/showcase", tried, dirs_exist_ok=True)
    os.environ["AERO_PYTHON"] = sys.executable
    run([bin / f"aero{EXE}", "environment", tried, "--init"], asked.out)
    run([bin / f"aero{EXE}", "environment", tried, "--apply"], asked.out)
    run([bin / f"aero{EXE}", "ship", tried, asked.out / "tried-finished"], asked.out)
    shutil.copytree(asked.out / "tried-finished/shaders/ready", root / "shaders/ready")
    for folder in (tried, asked.out / "tried-finished"):
        shutil.rmtree(folder)

    files = sorted(p for p in root.rglob("*") if p.is_file())
    if WINDOWS:
        made = asked.out / f"{NAME}.zip"
        inner = asked.out / "inner.zip"
        for path, top in ((made, root.parent), (inner, root)):
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
                for file in files:
                    out.write(file, file.relative_to(top).as_posix())
        setup = asked.out / f"AeroEngine-{VERSION}-setup.exe"
        packed = inner.read_bytes()
        setup.write_bytes(setup_program.read_bytes() + packed + struct.pack("<Q", len(packed)) + b"AEROZIP1")
        inner.unlink()
        # The same under a name that stays, for links to the latest release.
        shutil.copyfile(setup, asked.out / "AeroEngine-setup.exe")
        results = [made, setup]
    else:
        made = asked.out / f"{NAME}.tar.gz"
        with tarfile.open(made, "w:gz") as out:
            for file in files:
                # Nobody needs to know who made it.
                out.add(file, f"{NAME}/{file.relative_to(root).as_posix()}", filter=nobody)
        results = [made]
    for path in results:
        print(f"{path}  {path.stat().st_size / 1e6:.1f} MB")


def nobody(entry):
    entry.uid = entry.gid = 0
    entry.uname = entry.gname = ""
    return entry


main()
