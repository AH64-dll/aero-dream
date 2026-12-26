#!/usr/bin/env python3
"""Writes crates/aero-window/src/protocols.rs: the parts of Wayland that its C library doesn't bring,
from the descriptions in /usr/share/wayland-protocols. Run it only to add one."""
import xml.etree.ElementTree as X, pathlib
ROOT = pathlib.Path("/usr/share/wayland-protocols")
FILES = {
    "stable/xdg-shell/xdg-shell.xml": ["xdg_wm_base", "xdg_surface", "xdg_toplevel"],
    "unstable/xdg-decoration/xdg-decoration-unstable-v1.xml": ["zxdg_decoration_manager_v1", "zxdg_toplevel_decoration_v1"],
    "unstable/relative-pointer/relative-pointer-unstable-v1.xml": ["zwp_relative_pointer_manager_v1", "zwp_relative_pointer_v1"],
    "unstable/pointer-constraints/pointer-constraints-unstable-v1.xml": ["zwp_pointer_constraints_v1", "zwp_locked_pointer_v1"],
    "staging/fractional-scale/fractional-scale-v1.xml": ["wp_fractional_scale_manager_v1", "wp_fractional_scale_v1"],
    "stable/viewporter/viewporter.xml": ["wp_viewporter", "wp_viewport"],
    "staging/cursor-shape/cursor-shape-v1.xml": ["wp_cursor_shape_manager_v1", "wp_cursor_shape_device_v1"],
    "staging/single-pixel-buffer/single-pixel-buffer-v1.xml": ["wp_single_pixel_buffer_manager_v1"],
    "unstable/idle-inhibit/idle-inhibit-unstable-v1.xml": ["zwp_idle_inhibit_manager_v1", "zwp_idle_inhibitor_v1"],
}
LETTER = {"int": "i", "uint": "u", "fixed": "f", "string": "s", "object": "o", "new_id": "n", "array": "a", "fd": "h"}

def message(m):
    since = m.get("since", "1")
    signs, types = "" if since == "1" else since, []
    for a in m.findall("arg"):
        kind, of = a.get("type"), a.get("interface", "")
        if kind == "new_id" and not of:
            signs += "su"; types += ["", ""]
        signs += ("?" if a.get("allow-null") == "true" else "") + LETTER[kind]
        types.append(of if kind in ("object", "new_id") else "")
    return f'("{m.get("name")}", "{signs}", "{",".join(types)}")'

out = ["//! Written by scripts/wlgen.py from the descriptions of Wayland's protocols. Don't edit.", "",
       "/// Name, what goes in as in C's `wl_message`, and the interface of each argument.",
       "pub type Message = (&'static str, &'static str, &'static str);", "",
       "pub struct Protocol {", "    pub name: &'static str,", "    pub version: i32,",
       "    pub requests: &'static [Message],", "    pub events: &'static [Message],", "}", "",
       "pub const ALL: &[Protocol] = &["]
for file, names in FILES.items():
    tree = X.parse(ROOT / file).getroot()
    for name in names:
        i = next(i for i in tree.findall("interface") if i.get("name") == name)
        out.append(f'    Protocol {{\n        name: "{name}",\n        version: {i.get("version")},')
        for kind in ("request", "event"):
            all = [message(m) for m in i.findall(kind)]
            out.append(f"        {kind}s: &[" + ("" if not all else "\n            " + ",\n            ".join(all) + ",\n        ") + "],")
        out.append("    },")
out.append("];")
pathlib.Path(__file__).parent.parent.joinpath("crates/aero-window/src/protocols.rs").write_text("\n".join(out) + "\n")
