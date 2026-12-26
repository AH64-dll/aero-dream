#!/usr/bin/env python3
"""A picture of the whole hidden desktop: see.py FILE.png. Only within hidden-desktop.sh."""
import os, sys, threading
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
if os.environ.get("AERO_HIDDEN") != "1": sys.exit("only for a hidden desktop: see hidden-desktop.sh")
r, w = os.pipe(); got = []
def read():
    while part := os.read(r, 1 << 20): got.append(part)
t = threading.Thread(target=read); t.start()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
fds = Gio.UnixFDList.new_from_array([w])
out, _ = bus.call_with_unix_fd_list_sync("org.kde.KWin", "/org/kde/KWin/ScreenShot2", "org.kde.KWin.ScreenShot2", "CaptureWorkspace",
    GLib.Variant("(a{sv}h)", ({}, 0)), None, 0, 8000, fds, None)
del fds; t.join(8); d = out.unpack()[0]
from PIL import Image
# QImage: 4 to 6 keep blue first, 16 to 18 red first.
order = "RGBX" if d["format"] in (16, 17, 18) else "BGRX"
Image.frombytes("RGB", (d["width"], d["height"]), b"".join(got), "raw", order, d["stride"], 1).save(sys.argv[1])
