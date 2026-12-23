#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.txt for the Spotiflow release package.

Uses `cargo metadata` (filtered to the current host target) to collect every
runtime/transitive crate, its declared license, repository URL, and any
bundled LICENSE / NOTICE files.
"""

from __future__ import annotations

import json
import os
import pathlib
import re
import subprocess
import sys

LICENSE_FILE_RE = re.compile(
    r"^(license|copying|notice|authors|unlicense)([._-].*)?$",
    re.IGNORECASE,
)


def collect_target_triple() -> str:
    rustc = subprocess.check_output(["rustc", "-vV"], text=True, encoding="utf-8")
    for line in rustc.splitlines():
        if line.startswith("host: "):
            return line.split("host: ", 1)[1].strip()
    raise RuntimeError("Could not determine rustc host target")


def collect_packages(target: str) -> list[dict]:
    cmd = ["cargo", "metadata", "--format-version", "1", "--filter-platform", target]
    out = subprocess.check_output(cmd, text=True, encoding="utf-8")
    data = json.loads(out)

    resolve_nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    root_id = data["resolve"]["root"]

    # Walk only normal runtime dependencies (skip dev/build-only tools).
    reachable: set[str] = set()
    stack = [root_id]
    while stack:
        pkg_id = stack.pop()
        if pkg_id in reachable:
            continue
        reachable.add(pkg_id)
        node = resolve_nodes.get(pkg_id)
        if not node:
            continue
        for dep in node.get("deps", []):
            kinds = {dk.get("kind") for dk in dep.get("dep_kinds", [])}
            if None in kinds or not kinds:
                stack.append(dep["pkg"])

    pkgs = [
        p
        for p in data["packages"]
        if p["id"] in reachable and p["id"] != root_id
    ]
    pkgs.sort(key=lambda p: (p["name"].lower(), p["version"]))
    return pkgs


def read_license_files(manifest_path: str) -> list[tuple[str, str]]:
    pkg_dir = pathlib.Path(manifest_path).parent
    if not pkg_dir.is_dir():
        return []
    found: list[tuple[str, str]] = []
    for entry in sorted(pkg_dir.iterdir()):
        if not entry.is_file():
            continue
        if LICENSE_FILE_RE.match(entry.name):
            # Skip binary/huge files or non-text extensions.
            if entry.suffix.lower() in {".png", ".jpg", ".svg", ".pdf", ".rs", ".toml"}:
                continue
            try:
                text = entry.read_text(encoding="utf-8", errors="replace").strip()
            except OSError:
                continue
            if text:
                found.append((entry.name, text))
    return found


def render_notices(target: str, pkgs: list[dict]) -> str:
    lines: list[str] = [
        "THIRD-PARTY SOFTWARE NOTICES AND INFORMATION",
        "=============================================",
        "",
        f"Spotiflow includes the following open-source crates ({target}).",
        "Crates under MPL-2.0 are linked unmodified; their source code is",
        "available at the repository URLs listed below (or on crates.io).",
        "",
        f"Total third-party crates: {len(pkgs)}",
        "",
        "---------------------------------------------------------------------",
        "SUMMARY",
        "---------------------------------------------------------------------",
        "",
    ]

    for p in pkgs:
        lic = p.get("license") or "See license file"
        repo = p.get("repository") or f"https://crates.io/crates/{p['name']}/{p['version']}"
        lines.append(f"- {p['name']} {p['version']} ({lic}) — {repo}")

    lines.extend([
        "",
        "---------------------------------------------------------------------",
        "FULL LICENSE & NOTICE TEXTS",
        "---------------------------------------------------------------------",
        "",
    ])

    for p in pkgs:
        lic = p.get("license") or "See license file"
        repo = p.get("repository") or f"https://crates.io/crates/{p['name']}/{p['version']}"
        lines.append(f"=== {p['name']} {p['version']} ===")
        lines.append(f"License: {lic}")
        lines.append(f"Source:  {repo}")
        lic_files = read_license_files(p["manifest_path"])
        if lic_files:
            for fname, text in lic_files:
                lines.append(f"--- {fname} ---")
                lines.append(text)
        else:
            lines.append("(No standalone license file included in crate archive.)")
        lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def main() -> int:
    if len(sys.argv) != 2:
        print("Usage: gen_third_party_notices.py <output-path>", file=sys.stderr)
        return 2

    out_path = pathlib.Path(sys.argv[1])
    target = os.environ.get("CARGO_BUILD_TARGET") or collect_target_triple()
    pkgs = collect_packages(target)
    content = render_notices(target, pkgs)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(content, encoding="utf-8", newline="\n")
    print(f"Wrote {out_path} ({len(pkgs)} crates, {len(content.encode('utf-8'))} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
