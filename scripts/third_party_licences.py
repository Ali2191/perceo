#!/usr/bin/env python3
"""Prints the licences of every crate a release binary is built from.

Usage: third_party_licences.py <target triple> > THIRD-PARTY-LICENCES.txt

Reads `cargo metadata`, so it lists what Cargo.lock pins for that target
(build-time crates included). Each licence text is printed once, under the
crates that carry it. Standard library only.
"""

import json
import pathlib
import subprocess
import sys

# V8 and the ICU library in it are linked as a prebuilt library, whose crate
# does not carry their licences.
INSIDE_V8 = {
    "V8 15.2.124 (https://github.com/v8/v8)": "v8-15.2.124.txt",
    "ICU (https://github.com/unicode-org/icu), inside V8": "icu.txt",
}
OTHERS_INSIDE_V8 = (
    "The prebuilt V8 library also holds Abseil, Highway, dragonbox, fast_float, simdutf and LLVM's libc++, "
    "each under the Apache License 2.0 (with LLVM exceptions for libc++), and fp16 (MIT)."
)

LICENCE_NAMES = ("licen", "copying", "notice", "unlicense", "copyright")


def licence_files(directory: pathlib.Path) -> list[pathlib.Path]:
    """The licence files a crate ships, those of code vendored in it included."""
    found = [
        path
        for path in directory.rglob("*")
        if path.is_file()
        and path.name.lower().startswith(LICENCE_NAMES)
        and path.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache", ".bsd")
        # A crate name may contain a dash, so "LICENSE-MIT" has no suffix.
    ]
    return sorted(found)


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", sys.argv[1]],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    crates = sorted(
        (package for package in metadata["packages"] if package["source"] and package["id"] in resolved),
        key=lambda package: (package["name"], package["version"]),
    )
    carried_by: dict[str, list[str]] = {}
    print("Perceo is built from the crates below. Their source code is at the address beside each.\n")
    for crate in crates:
        name = f"{crate['name']} {crate['version']}"
        address = crate["repository"] or f"https://crates.io/crates/{crate['name']}"
        files = licence_files(pathlib.Path(crate["manifest_path"]).parent)
        missing = "" if files else " (the crate ships no licence file; see its source)"
        print(f"{name}: {crate['license'] or 'see its licence file'}, {address}{missing}")
        for path in files:
            text = path.read_text(encoding="utf-8", errors="replace").strip()
            users = carried_by.setdefault(text, [])
            if name not in users:
                users.append(name)
    print(f"\n{OTHERS_INSIDE_V8}")
    here = pathlib.Path(__file__).resolve().parent / "licences"
    for name, file in INSIDE_V8.items():
        carried_by.setdefault((here / file).read_text(encoding="utf-8").strip(), []).insert(0, name)
    for text, users in carried_by.items():
        print(f"\n{'=' * 78}\n{', '.join(users)}\n{'=' * 78}\n\n{text}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
