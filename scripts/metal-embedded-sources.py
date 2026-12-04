#!/usr/bin/env python3
"""Take the Metal shader sources out of a built libggml-metal.a, exactly as they ship.

    python3 scripts/metal-embedded-sources.py <libggml-metal.a> <out-dir>

llama.cpp built with GGML_METAL_EMBED_LIBRARY (scripts/build-llama-embedded.sh) carries no precompiled metallib:
each kind of kernel's source is put whole into an object of its own (ggml-metal-embed-<kind>.s.o, section
__DATA,__ggml_metallib), and the system's Metal compiler compiles it when the model starts. This writes each one to
<out-dir>/<kind>.metal, so CI can compile what the app carries (.github/workflows/local-model.yml). Plain Python:
a BSD ar archive of thin 64-bit Mach-O objects, as Apple's libtool makes them.
"""

import os
import re
import struct
import sys

SECTION = (b"__DATA", b"__ggml_metallib")
MH_MAGIC_64 = 0xFEEDFACF
LC_SEGMENT_64 = 0x19


def members(data):
    """(name, bytes) for each member of a BSD or System V ar archive."""
    if not data.startswith(b"!<arch>\n"):
        raise SystemExit("not an ar archive")
    at = 8
    while at + 60 <= len(data):
        header = data[at : at + 60]
        name = header[0:16].decode("ascii", "replace").strip()
        size = int(header[48:58].decode("ascii").strip())
        body = data[at + 60 : at + 60 + size]
        if name.startswith("#1/"):
            # BSD: the name's length is in the header, the name itself starts the body.
            n = int(name[3:])
            name, body = body[:n].rstrip(b"\0").decode("utf-8", "replace"), body[n:]
        else:
            name = name.rstrip("/")
        yield name, body
        at += 60 + size + (size & 1)


def section(obj, wanted):
    """The bytes of section `wanted` (segment, section) of a 64-bit Mach-O object, or None."""
    if len(obj) < 32 or struct.unpack_from("<I", obj, 0)[0] != MH_MAGIC_64:
        return None
    ncmds = struct.unpack_from("<I", obj, 16)[0]
    at = 32
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", obj, at)
        if cmd == LC_SEGMENT_64:
            nsects = struct.unpack_from("<I", obj, at + 64)[0]
            for k in range(nsects):
                s = at + 72 + 80 * k
                sect, seg = obj[s : s + 16].rstrip(b"\0"), obj[s + 16 : s + 32].rstrip(b"\0")
                sect_size, offset = struct.unpack_from("<QI", obj, s + 40)
                if (seg, sect) == wanted:
                    return obj[offset : offset + sect_size]
        at += size
    return None


def main():
    if len(sys.argv) != 3:
        raise SystemExit(__doc__.strip().splitlines()[2])
    archive, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    with open(archive, "rb") as f:
        data = f.read()
    found = 0
    for name, body in members(data):
        m = re.fullmatch(r"ggml-metal-embed-(.+)\.s\.o", name)
        if not m:
            continue
        source = section(body, SECTION)
        if source is None:
            raise SystemExit(f"{name} has no {SECTION[0].decode()},{SECTION[1].decode()} section")
        # The assembler may pad the section; the source itself ends at its first NUL, if any.
        source = source.split(b"\0", 1)[0]
        with open(os.path.join(out, m.group(1) + ".metal"), "wb") as f:
            f.write(source)
        found += 1
    if not found:
        raise SystemExit(f"{archive} embeds no Metal sources: built without GGML_METAL_EMBED_LIBRARY?")
    print(f"{found} embedded Metal sources from {archive} into {out}")


if __name__ == "__main__":
    main()
