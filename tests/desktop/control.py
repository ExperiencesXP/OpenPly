"""TEMPORARY: open and close the installed app many times, with and without the test driver."""
import gzip, os, subprocess, sys, tempfile, time
from pathlib import Path
from installed import FIXTURE, install, mark, ui

mode = sys.argv[1]
root = Path(tempfile.mkdtemp(dir=os.environ["RUNNER_TEMP"])).resolve()
os.environ["OPENPLY_DATA_DIR"] = str(root)
exe, _ = install("nsis", Path("packages/0.3.0.exe").resolve(), "0.3.0")
(root / "openply.sqlite").write_bytes(gzip.decompress(FIXTURE.read_bytes()))
mark("installed " + mode)
for n in range(10):
    if mode == "driven":
        ui(exe, "upgrade" if n == 0 else "final")
    else:
        app = subprocess.Popen([exe], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(6)
        subprocess.run(["pwsh", "-NoProfile", "-Command", f"(Get-Process -Id {app.pid}).CloseMainWindow()"], check=True, timeout=60)
        app.wait(30)
    mark(f"closed {n + 1}")
for n in range(2):
    time.sleep(12)
    mark(f"alive {12 * (n + 1)}s after")
