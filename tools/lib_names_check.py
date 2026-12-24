#!/usr/bin/env python3
"""Fails when a built library lacks a class or method its sources register: a stale build.

  tools/lib_names_check.py <gdext src dir> <library>...

Reads every #[derive(GodotClass)] struct and every #[func] of the sources, except items under a #[cfg] (a feature may be
off), and looks for each name in the library's bytes, where godot-rust keeps it to register it.
"""
import pathlib
import re
import sys

CLASS = re.compile(r"((?:^[ \t]*(?:#\[[^\n]*\]|//[^\n]*)\n)*)^[ \t]*(?:pub(?:\([^)]*\))? )?struct (\w+)", re.M)
FUNC = re.compile(r"((?:^[ \t]*(?:#\[[^\n]*\]|//[^\n]*)\n)+)^[ \t]*(?:pub(?:\([^)]*\))? )?fn (\w+)", re.M)


def names(src: pathlib.Path) -> set[str]:
    out: set[str] = set()
    for f in sorted(src.rglob("*.rs")):
        text = f.read_text()
        for pattern, mark in ((CLASS, "GodotClass"), (FUNC, "#[func")):
            for attrs, name in pattern.findall(text):
                if mark in attrs and "#[cfg" not in attrs:
                    rename = re.search(r"#\[(?:func|class)\([^\n]*\brename\s*=\s*(\w+)", attrs)
                    out.add(rename.group(1) if rename else name)
    return out


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    want = names(pathlib.Path(sys.argv[1]))
    if not want:
        print(f"lib_names_check: no registered names under {sys.argv[1]}", file=sys.stderr)
        return 1
    bad = 0
    for lib in sys.argv[2:]:
        data = pathlib.Path(lib).read_bytes()
        missing = sorted(n for n in want if n.encode() not in data)
        if missing:
            bad = 1
            print(f"lib_names_check: {lib} is stale, {len(missing)} of {len(want)} names missing: {' '.join(missing[:20])}", file=sys.stderr)
        else:
            print(f"lib_names_check: {len(want)} names in {lib}")
    return bad


sys.exit(main())
