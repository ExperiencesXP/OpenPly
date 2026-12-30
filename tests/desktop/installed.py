"""Destructive installer smoke test. Run only on a fresh GitHub-hosted VM."""

from contextlib import closing
import faulthandler
import gzip
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zipfile

RELEASE = "https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/"
SUMS = "27e927199519cde36797d4e8e62051e2ec1483ccbf36805180cf7829ebfc9447"
ASSETS = {"nsis": "x64-setup.exe", "msi": "x64_en-US.msi", "deb": "amd64.deb"}
FIXTURE = Path("apps/openply/src-tauri/tests/fixtures/openply-0.2.0.sqlite.gz")


def download(url, digest, path):
    subprocess.run(
        ["curl", "-fsSL", "--connect-timeout", "30", "--max-time", "120", "--retry", "3", "-o", path, url],
        check=True,
        timeout=180,
    )
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError(f"Checksum mismatch for {url}")
    return path


def published(fmt, root):
    name = "OpenPly_0.2.0_" + ASSETS[fmt]
    sums = download(RELEASE + "SHA256SUMS.txt", SUMS, root / "SHA256SUMS.txt")
    entries = [line.split() for line in sums.read_text().splitlines()]
    digest, = [sha for sha, file in entries if file.lstrip("*") == name]
    return download(RELEASE + name, digest, root / name)


def stockfish():
    # The app rejects binaries under TEMP. Put the verified engine on PATH in the CI workspace.
    folder = Path.cwd() / "engines"
    folder.mkdir()
    archive = download(
        "https://github.com/official-stockfish/Stockfish/releases/download/sf_18/"
        "stockfish-windows-x86-64.zip",
        "40cc975817e7eee270b03f354810d20956df565420d320f6dd37d454dc81a139",
        folder / "stockfish.zip",
    )
    with zipfile.ZipFile(archive) as release:
        exe, = [name for name in release.namelist() if name.endswith(".exe")]
        (folder / "stockfish.exe").write_bytes(release.read(exe))
    os.environ["PATH"] = str(folder) + os.pathsep + os.environ["PATH"]


def read(*cmd):
    return subprocess.check_output(cmd, text=True, timeout=30).strip()


def install(fmt, package, version):
    print(f"Installing {package}", flush=True)
    if fmt == "deb":
        name = read("dpkg-deb", "-f", package, "Package")
        expected = version.replace("-", "~")
        assert read("dpkg-deb", "-f", package, "Version") == expected
        if version != "0.2.0":
            previous = read("dpkg-query", "-W", "-f=${Version}", name)
            subprocess.run(["dpkg", "--compare-versions", previous, "lt", expected], check=True, timeout=30)
        subprocess.run(["sudo", "dpkg", "--refuse-downgrade", "-i", package], check=True, timeout=180)
        assert read("dpkg-query", "-W", "-f=${Version}", name) == expected
        exe = Path("/usr/bin/openply-app")
        remove = ["sudo", "dpkg", "-r", name]
    elif fmt == "msi":
        subprocess.run(["msiexec", "/i", package, "/qn", "/norestart"], check=True, timeout=180)
        exe = Path(os.environ["ProgramFiles"], "OpenPly/openply-app.exe")
        remove = ["msiexec", "/x", package, "/qn", "/norestart"]
    else:
        subprocess.run([package, "/S"], check=True, timeout=180)
        exe = Path(os.environ["LOCALAPPDATA"], "OpenPly/openply-app.exe")
        remove = [exe.with_name("uninstall.exe"), "/S"]
    assert exe.is_file(), f"No installed executable at {exe}"
    return exe, remove


def hello(exe, version):
    payload = b'{"type":"hello","protocolVersion":2,"client":"installed-test"}'
    reply = subprocess.check_output(
        [exe, "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"],
        input=struct.pack("<I", len(payload)) + payload, timeout=30,
    )
    assert struct.unpack("<I", reply[:4])[0] == len(reply) - 4
    message = json.loads(reply[4:])
    assert message["type"] == "hello" and message["protocolVersion"] == 2, message
    assert message["host"] == "openply_link" and message["features"]["archive"], message
    # In particular, MSI must actually replace the candidate binary even though the
    # first three fields of the two ProductVersions compare equal.
    assert message["hostVersion"] == version, message
    print(f"Ply Link answered from installed {version}", flush=True)


def games(path, schema):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert db.execute("PRAGMA user_version").fetchone() == (schema,)
        return db.execute("SELECT id, game_json FROM games ORDER BY id").fetchall()


def analysis(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        rows = db.execute("""
            SELECT g.white_name, g.black_name, e.profile_id, a.status, e.json, a.json
              FROM games g JOIN evals e ON g.id = e.game_id
              JOIN analyses a USING (game_id, profile_id)
        """).fetchall()
        game, = rows
        assert game[:4] == ("Quinn", "Robin", "stockfish", "complete"), game[:4]
        # The aggregate depth is the minimum over all positions, including checkmate.
        positions = json.loads(game[4])["positions"]
        assert len(positions) == 5 and positions[0]["lines"][0]["depth"] > 0
        return game


def ui(exe, scenario):
    policy = r"SOFTWARE\Policies\Microsoft\Edge\WebView2"
    policy_keys = ("AdditionalBrowserArguments", "UserDataFolder")
    if os.name == "nt":
        # Hosted Windows jobs are elevated. WebView2 ignores environment overrides
        # there (tauri-apps/wry#1782). Scope the machine policy to this exe on this VM.
        import winreg

        options = {
            "AdditionalBrowserArguments": "--remote-debugging-port=9222 --disable-gpu",
            "UserDataFolder": str(Path(os.environ["OPENPLY_DATA_DIR"], "webview")),
        }
        for key, value in options.items():
            with winreg.CreateKey(winreg.HKEY_LOCAL_MACHINE, policy + "\\" + key) as handle:
                winreg.SetValueEx(handle, exe.name, 0, winreg.REG_SZ, value)
    try:
        subprocess.run(["node", "tests/desktop/ui.mjs", exe, scenario], check=True, timeout=360)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        # A surviving app inherits this step's output and would hold the job until its limit.
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/T", "/IM", exe.name], timeout=30)
            subprocess.run(["taskkill", "/F", "/IM", "stockfish.exe"], timeout=30)
        else:
            subprocess.run(["pkill", "-KILL", "-f", f"^{exe}|WebKitWebDriver"], timeout=30)
        raise
    finally:
        if os.name == "nt":
            import winreg

            for key in policy_keys:
                try:
                    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, policy + "\\" + key, 0, winreg.KEY_SET_VALUE) as handle:
                        winreg.DeleteValue(handle, exe.name)
                except OSError:
                    pass


def give_up():
    """End a stuck run while its output can still be read: GitHub drops the log of a job that has
    to be killed."""
    print("Still running after 8 minutes. Stacks and processes:", flush=True)
    faulthandler.dump_traceback(sys.stdout, all_threads=True)
    try:
        if os.name == "nt":
            subprocess.run(["pwsh", "-NoProfile", "-Command",
                            "Get-CimInstance Win32_Process | Sort-Object CreationDate | "
                            "Select-Object -Last 40 ProcessId,ParentProcessId,Name,CommandLine | "
                            "Format-Table -Wrap | Out-String -Width 220"], timeout=60)
            subprocess.run(["taskkill", "/F", "/T", "/IM", "openply-app.exe"], timeout=30)
        else:
            subprocess.run(["ps", "-ef"], timeout=30)
    finally:
        os._exit(1)


def main(fmt, phase="all"):
    if (os.getenv("RUNNER_ENVIRONMENT") != "github-hosted" or os.getenv("GITHUB_ACTIONS") != "true"
            or os.getenv("OPENPLY_NO_KEYCHAIN") != "1" or not __debug__):
        raise SystemExit("Use the Installed desktop workflow on a disposable hosted runner")
    # Both Windows steps run on the same VM and share one eight-minute budget.
    checkpoint = Path(os.environ["RUNNER_TEMP"], f"installed-{fmt}.json")
    if phase == "finish":
        os.environ["PATH"] = str(Path.cwd() / "engines") + os.pathsep + os.environ["PATH"]
        deadline, root, exe, remove, copy, expected = json.loads(checkpoint.read_text())
        root, exe, copy = Path(root), Path(exe), Path(copy)
        expected = [tuple(row) for row in expected]
    else:
        deadline = time.monotonic() + 480
    watchdog = threading.Timer(deadline - time.monotonic(), give_up)
    watchdog.daemon = True
    watchdog.start()
    if phase != "finish":
        root = Path(tempfile.mkdtemp(dir=os.environ["RUNNER_TEMP"])).resolve()
        exe, remove, copy, expected = upgrade_archive(fmt, root)
        if phase == "upgrade":
            state = [deadline, root, exe, remove, copy, expected]
            checkpoint.write_text(json.dumps(state, default=str))
            return

    archive = root / "upgrade" / "openply.sqlite"
    fresh = root / "fresh"
    fresh.mkdir()
    os.environ["OPENPLY_DATA_DIR"] = str(fresh)
    ui(exe, "fresh")
    saved = analysis(fresh / "openply.sqlite")
    ui(exe, "restart")
    assert analysis(fresh / "openply.sqlite") == saved

    print(f"Uninstalling {fmt}", flush=True)
    subprocess.run(remove, check=True, timeout=180)
    for _ in range(60):  # NSIS can relaunch its uninstaller from a temporary copy.
        if not exe.exists():
            break
        time.sleep(0.5)
    assert not exe.exists(), exe
    assert games(copy, 16) == expected == games(archive, 18)
    assert analysis(fresh / "openply.sqlite") == saved
    print(f"{fmt} retained both archives and the pre-upgrade copy")


def upgrade_archive(fmt, root):
    upgrade = root / "upgrade"
    upgrade.mkdir()
    os.environ["OPENPLY_DATA_DIR"] = str(upgrade)
    if fmt != "deb":
        stockfish()
    old = published(fmt, root)
    install(fmt, old, "0.2.0")
    archive = upgrade / "openply.sqlite"
    archive.write_bytes(gzip.decompress(FIXTURE.read_bytes()))
    expected = games(archive, 16)
    assert len(expected) == 12

    for version, scenario in [("0.3.0-1", "upgrade"), ("0.3.0", "final")]:
        package = Path("packages", version + old.suffix).resolve()
        exe, remove = install(fmt, package, version)
        # The GUI must open the old archive before the host or any other writer.
        ui(exe, scenario)
        hello(exe, version)
        copy, = upgrade.glob("openply-before-upgrade-*.sqlite")
        assert games(copy, 16) == expected == games(archive, 18)
    return exe, remove, copy, expected


if __name__ == "__main__":
    main(*sys.argv[1:])
