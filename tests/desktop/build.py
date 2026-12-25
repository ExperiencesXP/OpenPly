"""Build disposable packages in the CI checkout, preserving the locked dependencies."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    raise SystemExit("Use the Installed desktop workflow on a disposable hosted runner")

windows = os.name == "nt"
desktop = Path("apps/openply/src-tauri")
cli = (desktop.parent / "ui/node_modules/.bin" / ("tauri.cmd" if windows else "tauri")).absolute()
formats = ["nsis", "msi"] if windows else ["deb"]
output = Path("packages")
output.mkdir()

cargo = Path("Cargo.toml")
lock = Path("Cargo.lock")
tauri = desktop / "tauri.conf.json"
ui = desktop.parent / "ui/package.json"
original = {file: file.read_text(encoding="utf-8") for file in (cargo, lock, tauri, ui)}
try:
    for version in ("0.3.0-1", "0.3.0"):
        cargo.write_text(re.sub(r'(?m)^version = "[^"]+"$', f'version = "{version}"',
                                original[cargo], count=1))
        lock.write_text(re.sub(r'(?m)^(name = "openply-[^"]+"\n)version = "[^"]+"$',
                               rf'\g<1>version = "{version}"', original[lock]))
        for file in (tauri, ui):
            file.write_text(json.dumps({**json.loads(original[file]), "version": version}))
        subprocess.run([cli, "build", "--ci", "--bundles", *formats, "--", "--locked"],
                       cwd=desktop, check=True)
        for fmt in formats:
            suffix = "exe" if fmt == "nsis" else fmt
            package, = Path("target/release/bundle", fmt).glob(f"*.{suffix}")
            if fmt == "deb":
                subprocess.run(["bash", "tools/release/deb-version.sh", package], check=True)
            shutil.move(package, output / f"{version}.{suffix}")
finally:
    for file, text in original.items():
        file.write_text(text, encoding="utf-8", newline="\n")
