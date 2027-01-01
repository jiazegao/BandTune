#!/usr/bin/env python3
"""Builds the AstroBox plugin and packs it as dist/BandTune-plugin-VERSION.abp.

Needs Rust with the target wasm32-wasip2:  rustup target add wasm32-wasip2
"""
import hashlib
import json
import os
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "plugin" / "astrobox"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
DIST = ROOT / "dist"
WASM = "wasm32-wasip2"


def main():
    # Without the folders of this computer in it the same source gives the same file anywhere.
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    flags = [f"--remap-path-prefix={ROOT}=.", f"--remap-path-prefix={cargo}=cargo"]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    build = ["cargo", "build", "--locked", "--profile", "plugin", "--target", WASM]
    subprocess.run([*build, "-p", "bandtune-plugin"], cwd=ROOT, env=env, check=True)
    manifest = json.loads((SOURCE / "manifest.json").read_text(encoding="utf-8"))
    files = {
        "manifest.json": SOURCE / "manifest.json",
        manifest["icon"]: SOURCE / manifest["icon"],
        manifest["entry"]: TARGET / WASM / "plugin" / manifest["entry"],
    }
    DIST.mkdir(exist_ok=True)
    package = DIST / f"BandTune-plugin-{manifest['version']}.abp"
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for name, path in files.items():
            # A fixed date: the same files always give the same package.
            entry = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = 0o100644 << 16
            entry.create_system = 3
            out.writestr(entry, path.read_bytes())
    digest = hashlib.sha256(package.read_bytes()).hexdigest()
    print(f"{package.name}: {package.stat().st_size} bytes, sha256 {digest}")


if __name__ == "__main__":
    main()
