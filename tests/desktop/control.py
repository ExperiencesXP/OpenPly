"""TEMPORARY: the analysis and the upgrade, each on its own."""
import gzip, os, sys, tempfile, time
from pathlib import Path
from installed import FIXTURE, hello, install, mark, published, stockfish, ui

mode = sys.argv[1]
root = Path(tempfile.mkdtemp(dir=os.environ["RUNNER_TEMP"])).resolve()
os.environ["OPENPLY_DATA_DIR"] = str(root)
stockfish()
new = Path("packages/0.3.0.exe").resolve()
if mode == "analysis":
    exe, _ = install("nsis", new, "0.3.0")
    for n in range(2):
        data = root / f"fresh{n}"
        data.mkdir()
        os.environ["OPENPLY_DATA_DIR"] = str(data)
        ui(exe, "fresh")
        mark(f"fresh {n} closed")
        ui(exe, "restart")
        mark(f"restart {n} closed")
        time.sleep(10)
        mark(f"alive after {n}")
else:
    install("nsis", published("nsis", root), "0.2.0")
    (root / "openply.sqlite").write_bytes(gzip.decompress(FIXTURE.read_bytes()))
    exe, _ = install("nsis", Path("packages/0.3.0-1.exe").resolve(), "0.3.0-1")
    ui(exe, "upgrade")
    hello(exe, "0.3.0-1")
    exe, _ = install("nsis", new, "0.3.0")
    ui(exe, "final")
    hello(exe, "0.3.0")
    mark("upgraded")
for n in range(4):
    time.sleep(12)
    mark(f"end, alive {12 * (n + 1)}s after")
