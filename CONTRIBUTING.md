# Contributing to OpenPly

Thanks for contributing to OpenPly! By participating in this project you agree to abide by our [Code of Conduct](CODE_OF_CONDUCT.md). For security issues, please follow [SECURITY.md](SECURITY.md) instead of opening a public issue.

## Workspace layout

OpenPly is a Rust Cargo workspace paired with a Tauri 2 + TypeScript frontend:

| Path | Responsibility |
| --- | --- |
| `Cargo.toml` | Workspace manifest — every dependency version is declared once here (`dep = { workspace = true }`) |
| `crates/openply-core` | Shared domain model, SQLite archive (`openply.sqlite`), game IDs, time-control parsing, and interchange envelope |
| `crates/openply-analysis` | Deterministic move grading, expected-point curve, classes, accuracy, rating estimate, clock, and opening book |
| `crates/openply-coach` | Deterministic templated coaching notes and `grounding` prompt/reply validation |
| `crates/openply-engine` | UCI parsing, supervised engine process, progressive passes, discovery, and sealed live store |
| `crates/openply-import` | PGN parser, Chess.com public API client, and Lichess export client |
| `crates/openply-insights` | Archive analytics, Benjamini–Hochberg FDR screening (`q = 0.05`), principles aggregation, and trends |
| `crates/openply-principles` | Eight practical chess principles evaluated move by move |
| `crates/openply-puzzles` | Local puzzles, CC0 Lichess import, Glicko rating, Woodpecker cycles, and blunder drills |
| `crates/openply-practice` | Curated endgames, tablebase judging, repertoire drills, conversion challenges, and Maia-2 encoding |
| `crates/openply-cloud` | Opt-in Lichess cloud evaluation lookup |
| `crates/openply-ml` | Embedded compact plain-label inference models |
| `crates/openply-link` | Ply Link native-messaging host (`openply-link`, enabled per browser in **Settings → Ply Link** on `main`; disabled in `0.2.0`) |
| `crates/openply-mcp` | Optional MCP server (`openply-mcp`) that annotates finished games for AI agents; the app does not use it |
| `extension/` | First-party Ply Link browser extension for Firefox and Chromium (on `main`) |
| `apps/openply/src-tauri` | Tauri 2 shell, IPC commands, analysis queue, deep links, updater, CSP, and installers |
| `apps/openply/ui` | Framework-free TypeScript frontend (Vite, Chessground, `chess.js`, ONNX Runtime Web, Vitest) |
| `spec/` | Cross-repo contracts (`link/` schemas and transcripts, `grading/` golden fixtures, `parity/` corpus) |
| `tools/` | CI scripts (`ci/`), release preflight/asset checks (`release/`), accuracy, data, ML, and parity tools |
| `docs/` | Specifications, benchmark report, localization guide, and curated README screenshots (`images/`) |

## Development prerequisites

- **Rust** via [rustup](https://rustup.rs/) — Cargo picks up `rust-toolchain.toml` automatically (currently `1.99.1` with `rustfmt` and `clippy`).
- **Node.js 24+** (matching `apps/openply/ui/package.json` and CI).
- **Linux desktop libraries** (Debian / Ubuntu 24.04):
  ```sh
  sudo apt-get update
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev patchelf
  ```
- **Windows:** install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (C++ workload) and WebView2. Running `tools/ci/verify-local.ps1` also requires Bash (Git for Windows) and GNU `sha256sum`.
- **macOS:** install Xcode Command Line Tools (`xcode-select --install`).
- **Python 3.12** (optional for basic UI/Rust work; required to run the five Python suites in CI).

## Running local checks

### One-command verification

From the repository root:

```sh
bash tools/ci/verify-local.sh
```

Or in PowerShell on Windows:

```powershell
.\tools\ci\verify-local.ps1
```

It downloads the UI packages from the lockfile (`npm ci`) and, unless `CHROMIUM_PATH` is set, Playwright's headless Chromium shell. It then runs formatting checks (`cargo fmt --all -- --check`), release-asset tests, UI tests and build, the browser smoke tests (`npm --prefix apps/openply/ui run smoke`), `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and all five Python suites when Python dependencies are installed. If they are missing it prints a loud warning that the Python suites were skipped. It stops at the first failure.

Pass `--a11y` to also ensure Playwright's headless Chromium is installed and run the WCAG 2.2 A/AA accessibility audit (`npm --prefix apps/openply/ui run a11y`). On Linux, install Chromium's system libraries once first:

```sh
npx --prefix apps/openply/ui playwright install-deps chromium
```

### Manual commands

```sh
# Rust formatting, lints, and tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# Frontend (browser preview uses synthetic data)
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui run typecheck
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
npm --prefix apps/openply/ui run dev

# Accessibility audit (after building the UI)
npm --prefix apps/openply/ui run a11y

# Python test suites & grading parity check
python3 -m pip install -r tools/ci/requirements.txt
bash tools/ci/test-python.sh python3
python3 tools/openply-parity/tools/benchmark.py --check

# Release asset & preflight checks
bash tools/release/test-release-assets.sh
bash tools/release/preflight.sh --allow-dirty
```

### Running optional Stockfish tests

Unit tests must never hit the network. Engine integration tests read the binary path from `OPENPLY_TEST_STOCKFISH` and skip with a printed reason when it is unset:

```sh
export OPENPLY_TEST_STOCKFISH=/path/to/stockfish
cargo test --workspace --locked
```

## Coding conventions

- **Conventional Commits:** write concise English commit titles in the format `type(scope): summary` (for example `feat(core): ...`, `fix(ui): ...`, `docs: ...`, `test(analysis): ...`).
- **Frozen crate contracts:** existing public types and function signatures in `openply-core`, `openply-analysis`, `openply-coach`, and `openply-link::framing` (plus schemas in `spec/link/`) are the integration surface. Implement existing shapes and add private items or new public helpers rather than renaming, removing, or breaking existing public signatures without prior coordination.
- **Single-source workspace dependencies:** declare every Rust dependency version once in the root `Cargo.toml` under `[workspace.dependencies]` and reference it with `dep = { workspace = true }` in member crates. Keep `license.workspace = true` and `repository.workspace = true` on all workspace members (verified by `tools/release/preflight.sh`).
- **No network in tests:** use local fixture servers or recorded responses for HTTP tests.
- **UI tokens, contrast, and motion:** define visual tokens in `apps/openply/ui/src/styles/tokens.css`, keep dark/light contrast pairs passing (`src/styles/contrast.test.ts`), and route script-driven animation through `apps/openply/ui/src/ui/motion.ts` so `prefers-reduced-motion` is respected.
- **Localization:** user-facing UI strings go through `t(key, params)` / `tn(key, count)` in `apps/openply/ui/src/i18n/` and must stay complete across English, Spanish, and German. See [docs/localization.md](docs/localization.md).
- **Screenshots:** keep local captures out of git (`apps/openply/ui/screenshots/` and `*.capture.png` are ignored). Only curated synthetic screenshots belong in `docs/images/`.
- **Third-party notices:** if you add, remove, or upgrade a bundled runtime dependency or asset, update [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) to match.

## Pull request expectations

1. Keep pull requests focused on one change and explain the motivation and testing performed.
2. Add or update unit tests for new behaviour; pin specified thresholds and formulas explicitly.
3. Confirm CI passes (`.github/workflows/checks.yml` runs `rustfmt`, `ui`, `desktop` on Windows, `desktop-linux` on Ubuntu 24.04 including Clippy, axe-core a11y and debug `.deb` verification, `python` including `benchmark.py --check`, and optional `desktop-macos` when `OPENPLY_MACOS=true`). Pull requests that change only Markdown or images under `docs/` automatically skip the heavier build jobs while still running `rustfmt` and release-asset tests. Changes to `README.md`, `CHANGELOG.md`, `THIRD_PARTY_NOTICES.md` or `docs/grading-parity.md` run the full workflow, as checks read them.
4. Do not commit secrets, personal paths, raw API caches, or private game exports.
5. By submitting a pull request, you agree that your contribution is licensed under [AGPL-3.0-or-later](LICENSE).

For deeper background, see [apps/openply/src-tauri/README.md](apps/openply/src-tauri/README.md), [apps/openply/ui/README.md](apps/openply/ui/README.md), and [tools/openply-accuracy/README.md](tools/openply-accuracy/README.md).
