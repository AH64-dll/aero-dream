"""Validated local material inputs and glTF texture bindings."""
import hashlib
import struct
import zlib
from pathlib import Path
from geometry import number

SLOTS = ("albedo", "normal", "orm")


def png_size(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("expected a PNG signature")
    cursor, size, image = 8, None, bytearray()
    while cursor + 12 <= len(data):
        length, tag = struct.unpack_from(">I4s", data, cursor)
        end = cursor + length + 12
        if end > len(data):
            raise ValueError("truncated PNG chunk")
        if zlib.crc32(data[cursor+4:end-4]) != struct.unpack_from(">I", data, end-4)[0]:
            raise ValueError("PNG checksum mismatch")
        payload = data[cursor+8:end-4]
        cursor = end
        if tag == b"IHDR":
            if size or length != 13:
                raise ValueError("invalid PNG header")
            w, h, depth, mode, comp, filt, interlace = struct.unpack(">IIBBBBB", payload)
            if not (1 <= w <= 4096 and 1 <= h <= 4096):
                raise ValueError("PNG sides must be 1 to 4096 pixels")
            if depth != 8 or mode not in (2, 6) or comp or filt or interlace:
                raise ValueError("use a non-interlaced 8-bit RGB or RGBA PNG")
            size = [w, h]
        elif not size:
            raise ValueError("PNG header missing")
        elif tag == b"IDAT":
            image.extend(payload)
        elif tag == b"IEND" and not length and end == len(data):
            stride = w * (3 if mode == 2 else 4) + 1
            decoder = zlib.decompressobj()
            try:
                pixels = decoder.decompress(image, stride*h+1)
            except zlib.error as error:
                raise ValueError("invalid compressed PNG data") from error
            if (len(pixels) != stride*h or not decoder.eof or decoder.unused_data
                    or any(x > 4 for x in pixels[::stride])):
                raise ValueError("invalid PNG scanlines")
            return size
    raise ValueError("PNG end missing")


def read_map(root, name):
    if not isinstance(name, str) or not name or "\\" in name or ":" in name:
        raise ValueError("use a relative PNG path with forward slashes")
    rel = Path(name)
    if rel.is_absolute() or ".." in rel.parts or rel.suffix.lower() != ".png":
        raise ValueError("expected a PNG inside the project")
    path = (root / rel).resolve()
    if not path.is_relative_to(root.resolve()) or not path.is_file():
        raise ValueError(f"missing or external map {name!r}")
    if path.stat().st_size > 80 << 20:
        raise ValueError("PNG exceeds 80 MiB")
    data = path.read_bytes()
    return data, dict(path=name, size_px=png_size(data), sha256=hashlib.sha256(data).hexdigest())


def inputs(root, spec, cache, field):
    maps = spec.get("maps", {})
    if not isinstance(maps, dict) or set(maps)-set(SLOTS):
        raise ValueError(f"{field}.maps accepts albedo, normal and orm")
    tile = spec.get("tile_m", [1, 1])
    if not isinstance(tile, list) or len(tile) != 2:
        raise ValueError(f"{field}.tile_m expects [width, height] in metres")
    for side in tile:
        number(side, .001, 100000, field+".tile_m")
    number(spec.get("metallic", 0), 0, 1, field+".metallic")
    data, info = {}, {}
    for role in SLOTS:
        if role in maps:
            name = maps[role]
            try:
                if not isinstance(name, str):
                    raise ValueError("expected a relative PNG path")
                if name not in cache:
                    cache[name] = read_map(root, name)
                data[role], info[role] = cache[name]
            except (ValueError, OSError, RuntimeError) as error:
                raise ValueError(f"{field}.maps.{role}: {error}") from error
    return data, info, tile


def attach(doc, blob, coords, maps):
    views = doc["bufferViews"]
    def append(data):
        view = len(views)
        views.append(dict(buffer=0, byteOffset=len(blob), byteLength=len(data)))
        blob.extend(data)
        blob.extend(bytes(-len(blob) % 4))
        return view

    packed = bytearray()
    for u, v in coords:
        packed.extend(struct.pack("<2f", u, v))
    view = append(packed)
    views[view]["target"] = 34962
    attrs = doc["meshes"][0]["primitives"][0]["attributes"]
    attrs["TEXCOORD_0"] = len(doc["accessors"])
    doc["accessors"].append(dict(bufferView=view, componentType=5126, count=len(coords), type="VEC2"))
    doc["textures"], doc["images"] = [], []
    material = doc["materials"][0]
    pbr = material["pbrMetallicRoughness"]
    known = {}
    for role, data in maps.items():
        if data not in known:
            known[data] = len(doc["images"])
            doc["images"].append(dict(bufferView=append(data), mimeType="image/png", name=role))
            doc["textures"].append(dict(source=known[data]))
        ref = dict(index=known[data])
        if role == "albedo":
            pbr["baseColorTexture"] = ref
        elif role == "normal":
            material["normalTexture"] = ref
        elif role == "orm":
            pbr["metallicRoughnessTexture"] = material["occlusionTexture"] = ref
    doc["buffers"][0]["byteLength"] = len(blob)
