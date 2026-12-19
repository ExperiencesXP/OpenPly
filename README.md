# OpenPly

OpenPly is a local-first chess review desktop app. Import finished games, run Stockfish analysis, and review move grades and coaching notes. The Rust workspace contains the analysis engine, archive, importers, and Tauri shell. The TypeScript UI lives in `apps/openply/ui`.

[Move classification benchmark](docs/grading-parity.md) · [Download the JSON data](docs/grading-parity.json) · [Reproduce the scores](spec/grading/README.md#public-move-class-benchmark)

Choose English, Spanish or German in **Settings → Appearance → Language**. [Contribute a translation or Coach template](docs/localization.md).

<p align="center">
  <img src="docs/images/review.png" alt="Game review: the board, the coach's summary and the evaluation graph" width="720">
</p>

| Library (dark) | Library (light) | Insights |
| --- | --- | --- |
| ![Library in the dark theme](docs/images/library-dark.png) | ![Library in the light theme](docs/images/library-light.png) | ![Insights overview with focus areas](docs/images/insights.png) |

Screenshots come from the browser preview (`npm --prefix apps/openply/ui run dev`), which uses synthetic players and games. Keep local captures out of the repository: `apps/openply/ui/screenshots/` and `*.capture.png` are ignored, and only the curated images in `docs/images/` are committed.

## First review

Choose the installer for your system from [Releases](https://github.com/ExperiencesXP/OpenPly/releases) when available. Windows users can use the setup EXE or MSI. On Linux choose the Debian package or make the AppImage executable before opening it. For a macOS release choose the DMG for your processor.

If no engine is configured, choose **Install Stockfish automatically** in the Library, **Settings → Engine**, or the sidebar engine menu. OpenPly downloads [Stockfish 18](https://github.com/official-stockfish/Stockfish/releases/tag/sf_18) directly from the official GitHub release. It checks SHA-256 for both the archive and the executable, verifies that the engine speaks UCI, then selects it for local analysis. No restart is needed.

Automatic installation supports x86-64 Windows and Linux, plus Intel and Apple silicon Macs. OpenPly prefers the AVX2 build on compatible Windows and Linux computers. You can import games without an engine.

For manual setup, install a trusted UCI engine such as [Stockfish](https://stockfishchess.org/download/) outside the OpenPly data and temporary folders.

- Windows — extract the ZIP to a permanent folder and use **Copy as path** on the Stockfish executable.
- Debian or Ubuntu — run `sudo apt install stockfish`. The usual path is `/usr/games/stockfish`.
- macOS with Homebrew — run `brew install stockfish`. Find the path with `which stockfish`.

In **Settings → Engine**, choose **Browse…** or paste the full executable path, then choose **Use this file**. Only select a trusted binary. OpenPly starts it to verify the UCI handshake. Once the engine is ready, import a finished PGN, start analysis from the Library and open the game to review its moves.

## Build and test

Install Rust through rustup so Cargo picks up `rust-toolchain.toml`. Use Node.js 24 and the desktop prerequisites for your platform. From the repository root, build the frontend before compiling the shell, which embeds the generated assets.

```sh
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
cargo test --workspace --locked
cargo build --locked -p openply-app
cargo run --locked -p openply-app
```

### Verify a pull request locally

Run `bash tools/ci/verify-local.sh` or `.\tools\ci\verify-local.ps1` in PowerShell. Both use Bash (Git for Windows on Windows) and GNU `sha256sum`. The script checks formatting and release assets, installs UI dependencies from the lockfile, tests and builds the UI, then runs Clippy, workspace tests and the Python suites. It stops at the first failure. Platform packaging stays in GitHub Actions.

Add `--a11y` to install Playwright's headless Chromium and audit the built UI. On Linux, install the browser's system dependencies first with `npx --prefix apps/openply/ui playwright install-deps chromium` after `npm ci`.

The local script reports a skip if Python or its dependencies are missing. To include all five suites, activate a Python 3.12 virtual environment and install the CI requirements. You can also run each suite independently.

```sh
python -m pip install -r tools/ci/requirements.txt
python -m unittest discover -s tools/openply-accuracy/tests
python -m unittest discover -s tools/data/tests
python -m unittest discover -s tools/openply-ml/tests
python -m unittest discover -s tools/openply-parity/tools
python -m unittest discover -s crates/openply-analysis/tools
```

See the [desktop setup and engine discovery guide](apps/openply/src-tauri/README.md), [UI guide](apps/openply/ui/README.md), and [accuracy corpus guide](tools/openply-accuracy/README.md).

## License

OpenPly is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). Bundled third-party code, artwork and data keep their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
