#!/usr/bin/env python3
"""Check a Mach-O's imports against an older iOS: every library it links, and every symbol it asks for without
weak linking, must be in that system, or dyld stops the program before it starts.

    python3 -I scripts/ios-imports-check.py <binary> <runtime root>

The runtime root is an iOS simulator runtime's RuntimeRoot (its libraries export what the device's do). Prints what
is missing and exits 1 if anything strongly imported is.
"""
import os
import re
import subprocess
import sys

binary, root = sys.argv[1], sys.argv[2]


def run(*args):
    return subprocess.run(args, capture_output=True, text=True).stdout


def linked(path):
    """(install name, weak) of each library the Mach-O links."""
    out = run("otool", "-arch", "arm64", "-l", path)
    libs = []
    for block in out.split("Load command")[1:]:
        cmd = re.search(r"cmd (LC_\w+)", block)
        name = re.search(r"name (\S+) \(offset", block)
        if cmd and name and cmd.group(1) in ("LC_LOAD_DYLIB", "LC_LOAD_WEAK_DYLIB", "LC_REEXPORT_DYLIB", "LC_LOAD_UPWARD_DYLIB"):
            libs.append((cmd.group(1), name.group(1)))
    return libs


def resolve(name):
    if name.startswith("@"):
        return None
    path = os.path.join(root, name.lstrip("/"))
    return path if os.path.exists(path) else None


exports_cache = {}


def exports(name, seen=None):
    """Symbols the library exports, with those of the libraries it re-exports."""
    if name in exports_cache:
        return exports_cache[name]
    seen = seen or set()
    seen.add(name)
    path = resolve(name)
    symbols = set()
    if path:
        for line in run("nm", "-arch", "arm64", "-gUj", path).splitlines():
            symbols.add(line.strip())
        for cmd, sub in linked(path):
            if cmd == "LC_REEXPORT_DYLIB" and sub not in seen:
                symbols |= exports(sub, seen)
    exports_cache[name] = symbols
    return symbols


libs = linked(binary)
short = {}
missing_libs = []
print(f"== libraries {os.path.basename(binary)} links, looked for in {root}")
for cmd, name in libs:
    base = os.path.basename(name).split(".")[0]
    if base.startswith("lib"):
        base = base[3:]
    short[base] = name
    where = resolve(name)
    weak = cmd == "LC_LOAD_WEAK_DYLIB"
    state = "present" if where else ("@rpath (bundled?)" if name.startswith("@") else "MISSING")
    print(f"  {'weak  ' if weak else 'strong'} {name}: {state}")
    if not where and not name.startswith("@") and not weak:
        missing_libs.append(name)

missing = []
weak_absent = 0
for line in run("nm", "-arch", "arm64", "-m", binary).splitlines():
    m = re.match(r"\s*\(undefined(?: \[lazy bound\])?\) (weak )?external (\S+) \(from (\S+)\)", line)
    if not m:
        continue
    weak, symbol, lib = bool(m.group(1)), m.group(2), m.group(3)
    name = short.get(lib) or short.get(lib.removeprefix("lib"))
    if not name or name.startswith("@"):
        continue
    if symbol in exports(name):
        continue
    if weak:
        weak_absent += 1
    else:
        missing.append((name, symbol))

print(f"== weak imports absent from this system (fine, if guarded): {weak_absent}")
print(f"== strong imports absent from this system: {len(missing)}")
for name, symbol in missing:
    print(f"  MISSING {symbol}  (from {name})")
for name in missing_libs:
    print(f"  MISSING library {name}")
sys.exit(1 if missing or missing_libs else 0)
