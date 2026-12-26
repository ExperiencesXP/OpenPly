# Installed desktop smoke test

Run **Installed desktop** from the Actions tab. It also runs nightly, on version tags and
on changes to the release workflow, packaging inputs or these tests. Use only GitHub-hosted
VMs. The tests install and remove software and may change file and URL associations.

- `build.py` builds two unsigned packages per format from the same source. Only the runner's
  checkout gets temporary workspace, lockfile, UI and Tauri version changes. Cargo uses the
  release profile with optimisations and LTO disabled to keep build time down. The Debian
  package goes through the release workflow's version adjustment.
- Each format gets a clean VM. `installed.py` pins the published v0.2.0 checksum list, checks
  the installer against it, installs it silently and seeds the 12-game archive from the
  repository fixture. The old GUI does not run. The candidate must display the upgrade copy,
  and the final must replace the candidate. A framed Ply Link handshake checks which binary
  actually ran. SQLite checks cover both the upgrade and uninstall.
- `ui.mjs` uses WebKitWebDriver directly on Linux and Playwright over WebView2's local
  debugging connection on Windows. The latter avoids needing an Edge driver matching the
  runner's installed WebView2 runtime. On the elevated Windows VM the test sets the
  [WebView2 machine policy](https://github.com/tauri-apps/wry/issues/1782) for
  `openply-app.exe` only. Both drivers interact with the installed window through its DOM.
  The tests use no preview server, test-only app code or direct Tauri commands.
- The fresh archive and webview profile live separately from the upgrade fixture. Stockfish
  is Ubuntu's package or a checksum-pinned official Windows build on PATH. The test imports
  a PGN, queues analysis, marks the player in the summary, opens Insights, switches to German
  and reopens the review after restarting. Both archives live under `RUNNER_TEMP` with the keychain
  disabled. The uninstall check covers those overridden paths.

This does not test signing, interactive installer screens, default user data locations, the
in-app updater, browser registration, extension delivery, macOS or AppImage. The release
workflow does not consume any artifacts from these tests.

## A run without a log

On Windows, look for the `upgrade-msi` or `upgrade-nsis` artifact (kept for seven days).
It is uploaded after both version and archive checks, before fresh analysis, restart and
uninstall. A completed upload confirms the upgrade passed even if the later job log is lost.
A missing artifact alone does not establish an installer failure.

Now and then a Windows VM stops responding during the `installed` job: GitHub cancels it at the
time limit and keeps no log. When PR 190 was written this hit 8 of 48 Windows runs: 7 of 36
with NSIS and 1 of 12 with MSI. The cause is unknown. In the runs that reported their progress from the VM, it
stopped at different points within seconds of the app closing, once after every check had passed.
It did not happen on 56 VMs that ran only Stockfish, sat idle, opened and closed the app ten times,
ran two analyses, or ran only the upgrade. The cause of a missing log cannot be determined from the timeout alone.
The eight-minute watchdog spans both Windows steps, but can only report while the runner
is responsive.
