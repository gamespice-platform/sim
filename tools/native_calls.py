#!/usr/bin/env python3
"""Every #[func] of gs-sim-gdext starts with crate::calls::hit("Class.method"); (GSSimCalls, the native call counter).

  native_calls.py --check   exit 1 and list each #[func] without its line (CI)
  native_calls.py --fix     add the missing lines (and correct a wrong name)
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent / "rust" / "crates" / "gs-sim-gdext" / "src"
SKIP = {"calls.rs"}
IMPL = re.compile(r"^\s*impl(?:<[^>]*>)?\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>]*>)?\s*\{")
FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
HIT = re.compile(r'^\s*crate::calls::hit\("([^"]*)"\);\s*$')


def scan(path: pathlib.Path, fix: bool) -> list[str]:
    lines = path.read_text().split("\n")
    out: list[str] = []
    missing: list[str] = []
    cls = ""
    after_api = False
    i = 0
    while i < len(lines):
        line = lines[i]
        out.append(line)
        s = line.strip()
        if s.startswith("#[godot_api"):
            after_api = True
        m = IMPL.match(line)
        if m and " for " not in line:
            cls = m.group(1) if after_api else ""
            after_api = False
        elif m:
            after_api = False
        if s == "#[func]" and cls:
            # The fn line, then the line ending its signature with "{".
            j = i + 1
            while j < len(lines) and not FN.match(lines[j]):
                j += 1
            name = FN.match(lines[j]).group(1)
            k = j
            while not lines[k].rstrip().endswith("{"):
                k += 1
            out.extend(lines[i + 1 : k + 1])
            want = f"{cls}.{name}"
            indent = re.match(r"^(\s*)", lines[j]).group(1) + "    "
            nxt = lines[k + 1] if k + 1 < len(lines) else ""
            h = HIT.match(nxt)
            if h and h.group(1) == want:
                i = k + 1
                continue
            missing.append(f"{path.name}:{j + 1}: {want}")
            if h:
                k += 1  # replace the wrong one
            out.append(f'{indent}crate::calls::hit("{want}");')
            i = k + 1
            continue
        i += 1
    if fix and missing:
        path.write_text("\n".join(out))
    return missing


def main() -> int:
    fix = "--fix" in sys.argv
    missing: list[str] = []
    for p in sorted(ROOT.glob("*.rs")):
        if p.name not in SKIP:
            missing += scan(p, fix)
    for m in missing:
        print(("fixed " if fix else "missing ") + m)
    if not fix and missing:
        print(f"{len(missing)} #[func] without crate::calls::hit; run tools/native_calls.py --fix", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
