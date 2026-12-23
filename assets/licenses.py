#!/usr/bin/env python3
"""Write LICENSES.txt: the license texts of every Rust package in the app, for
Windows and Linux. Run it again when a package is added or updated."""
import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGETS = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
NAMES = ("license", "licence", "copying", "notice", "unlicense", "copyright")

packages = {}
for target in TARGETS:
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features",
               "--filter-platform", target]
    data = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True).stdout)
    known = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    todo = [i for i, package in known.items() if package["name"] == "laxy-toolbox"]
    seen = set()
    while todo:
        here = todo.pop()
        if here in seen:
            continue
        seen.add(here)
        # Only what ends up in the program, not what builds or tests it.
        todo += [dep["pkg"] for dep in nodes[here]["deps"]
                 if any(kind["kind"] is None for kind in dep["dep_kinds"])]
    packages |= {i: known[i] for i in seen if known[i]["source"]}

texts, without = {}, []
for package in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
    label = f"{package['name']} {package['version']} ({package['license'] or 'see its files'})"
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and f.name.lower().startswith(NAMES)
             and f.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache")]
    for file in files:
        text = "\n".join(line.rstrip() for line in file.read_text("utf-8", "replace").strip().splitlines())
        texts.setdefault(text, [])
        if label not in texts[text]:
            texts[text].append(label)
    if not files:
        without.append(f"{label}  {package['repository'] or ''}")

line = "=" * 80
out = [f"The licenses of the {len(packages)} Rust packages in Laxy's Toolbox."]
for text, users in texts.items():
    out.append(f"{line}\n" + "\n".join(users) + f"\n{line}\n\n{text}")
out.append(f"{line}\nThese packages come without a license file. The terms they name:\n{line}\n\n" + "\n".join(without))
target = ROOT / "assets" / "LICENSES.txt"
target.write_text("\n\n".join(out) + "\n", "utf-8")
print(f"{len(packages)} packages, {len(texts)} texts, {len(without)} without a file, {target.stat().st_size // 1000} KB")
