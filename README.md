<p align="center">
  <img src="apps/openply/ui/public/favicon.svg" alt="OpenPly logo" width="92" height="92">
</p>

<h1 align="center">OpenPly</h1>

<p align="center">
  Local-first chess review, statistically grounded Insights, and focused training.<br>
  Unlimited Stockfish analysis on your own machine — zero paywalls, zero telemetry.
</p>

<p align="center">
  <a href="https://github.com/ExperiencesXP/OpenPly/actions/workflows/checks.yml"><img src="https://github.com/ExperiencesXP/OpenPly/actions/workflows/checks.yml/badge.svg" alt="Checks workflow status"></a>
  <a href="https://github.com/ExperiencesXP/OpenPly/releases"><img src="https://img.shields.io/github/v/release/ExperiencesXP/OpenPly?include_prereleases&style=flat-square" alt="Latest GitHub Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--or--later-81B64C?style=flat-square" alt="License: AGPL-3.0-or-later"></a>
  <a href="#download--quickstart"><img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-4B5563?style=flat-square" alt="Platforms: Windows, Linux, macOS"></a>
  <a href="#build--test"><img src="https://img.shields.io/badge/stack-Rust%20%C2%B7%20Tauri%202%20%C2%B7%20TypeScript-334155?style=flat-square" alt="Stack: Rust, Tauri 2, TypeScript"></a>
  <a href="SECURITY.md#security-boundaries"><img src="https://img.shields.io/badge/telemetry-none%20%C2%B7%20local--first-2563EB?style=flat-square" alt="Zero telemetry"></a>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#download--quickstart">Download</a> ·
  <a href="#fair-play">Fair Play</a> ·
  <a href="#build--test">Build &amp; Test</a> ·
  <a href="docs/grading-parity.md">Move-Class Benchmark</a> ·
  <a href="docs/localization.md">Localization</a>
</p>

---

OpenPly is an open-source desktop chess review and training app licensed under **AGPL-3.0-or-later**. Import finished games from PGN files, Chess.com, or Lichess into a local SQLite archive, analyse them with Stockfish or any trusted UCI engine, study move grades and grounded coaching explanations, explore statistically screened Insights, and drill your own mistakes offline.

- **Local-first by design:** your archive, evaluations, bookmarks, studies, puzzles, and training history live in `openply.sqlite` on your machine.
- **No accounts, subscriptions, or telemetry:** no analytics, no tracking beacons, and no remote paywalls on analysis depth or game count.
- **Interface languages** — Choose English, Spanish, or German in **Settings → Appearance → Language** for the interface, including Library, Import, Game Review, Principles, Analysis, Insights, Train, and Settings, and for the built-in Coach: its move notes, answers, game summary and Analysis talk. No native speaker has reviewed the Spanish and German wording yet. Regional number and date formatting follows your system locale independently. ([Contribute a translation](docs/localization.md))

<p align="center">
  <img src="docs/images/review.png" alt="OpenPly Game Review of Donald Byrne against Bobby Fischer, 1956, with Fischer's 11...Na4 graded Brilliant, the coach's explanation, the move list and the evaluation graph" width="760">
</p>

| Insights | Library (dark) | Library (light) |
| --- | --- | --- |
| ![Insights overview for 792 Bobby Fischer games, with the two main things to work on, accuracy, rating and score](docs/images/insights.png) | ![Library in the dark theme showing favourite Fischer games against Spassky, Petrosian, Larsen and Taimanov, with accuracy and analysis depth](docs/images/library-dark.png) | ![The same Library in the light theme](docs/images/library-light.png) |

<sub>The screenshots show the desktop app with 792 real Bobby Fischer games from 1955 to 1972, analysed by the app with Stockfish 19 (most at depth 12, twelve well-known games at depth 18 or 24). Game scores are from <a href="https://www.pgnmentor.com/">PGN Mentor</a>; exact dates, where shown, are from <a href="https://www.olimpbase.org/">OlimpBase</a> and Wikipedia. OpenPly is not connected to or endorsed by any player shown. Local captures stay out of git (<code>apps/openply/ui/screenshots/</code> and <code>*.capture.png</code> are ignored).</sub>

## Features

> **Note on versions:** This README describes `main` (the upcoming `0.3.0` release). Features added on `main` since the released `0.2.0` installers include gradings 17 to 20, coach personalities and multi-step built-in coach conversations across Review/Analysis/Insights/Train, the multi-view Insights redesign, the first-party Ply Link browser extension, screenshot-position local-only tracking, automatic pre-upgrade archive backups, and saved training drill results (archive schema 18).

### Game Review
- **Progressive multi-pass engine analysis** (default depths 12 / 18 / 24, configurable in settings) that opens the review after the fast pass and refines grades, accuracy, and graphs in place.
- **Expected-point move grading** with both **Lichess** and **chess.com-style** accuracy formulas, plus published [move classification benchmark results](docs/grading-parity.md) ([JSON data](docs/grading-parity.json) · [reproduce](spec/grading/README.md#public-move-class-benchmark)). On 14,904 Chess.com Game Review labels from 191 held-out games, OpenPly matches 69.2% of labels (10,309 of 14,904) and finds 197 of 239 Brilliants, with a confusion matrix for every class.
- **Deterministic coaching (`openply-coach`)** grounded in engine lines and board facts, **8 practical chess principles** (`openply-principles`), opening classification and repertoire deviation tracking, decision journal, replay without spoilers, **Review across games**, saved bookmarks/notes/named branches, and annotated PGN export.
- **Optional Ask Coach (off by default):** connect a local Ollama server or an OpenAI-compatible endpoint in **Settings → Coach AI** to ask questions about a position, full game, archive report, or finished training exercise. For positions, the model can explain opening theory, plans and tactics using the bundled opening book, board observations and available engine lines. Treat explanations as coaching suggestions. OpenPly checks moves with `shakmaty` and marks engine lines for replay. Archive answers stay limited to the selected report. A screenshot study can only be asked about with a model running on your computer. **Reasoning** sets how long the model may think before it answers. Keys saved in Settings → Coach AI are kept in the operating system's credential store; set `OPENPLY_NO_KEYCHAIN=1` to keep them in the archive instead. A saved key takes precedence over `OPENPLY_COACH_AI_API_KEY` (for any OpenAI-compatible server); `OPENAI_API_KEY` is used only for OpenAI's own servers.

### Insights
- **Benjamini–Hochberg FDR screening (`q = 0.05`):** findings stay labelled *emerging* with exact sample counts needed until observation gates are met, avoiding noisy advice from small samples.
- **Full archive reporting:** Focus next (ranked by estimated rating impact), recurring principle patterns, 5-axis skill profile and cohort benchmarks, motif index, ladders, game bands, coach brief, opening explorer, move classifications, error patterns, time and conversion analysis, and colour/speed/hour splits.
- **Shareable recap cards:** export a local 2400 × 1600 PNG recap for any period, speed, and colour with no account names included.

### Train Hub
Seven integrated training sections under **Train**:
- **Today** — daily exercises curated from your archive and active training tools.
- **Puzzles** — Rated, **Puzzle Rush**, Themes, Daily, **Your mistakes**, Stats, and Database (ships with a 300-puzzle CC0 starter set plus optional full Lichess puzzle database import). Only Rated changes your puzzle rating, unless you switch it on for another mode, and you choose after how many days missed puzzles come back.
- **Woodpecker Method** — fixed cycle repetition sets persisted locally.
- **Blunder Shield** — timed decision drills built from your own mistake positions.
- **Practice** — curated endgames (with optional Lichess Syzygy tablebase judging), spaced-repetition opening repertoire drills, clock-restored conversion challenges, **Maia-2** ONNX human-like opponent (downloaded on request, SHA-256 verified), and Play Coach mode.
- **Calculation** — tactical and strategic variation drills mined from games, puzzles, and curated sets.
- **Clock** — time-management decision drills from real game clock data and curated positions.

### Analysis Board
- Branching variation tree, multi-line preview (up to three candidate lines), infinite position analysis, and local saved studies.
- **Collapsible opening panel** that follows the board, freezes on the last known opening once play leaves theory, uses OpenPly's own offline descriptions, and can optionally fetch English notes from Wikibooks ("Chess Opening Theory", CC BY-SA 4.0) under **Settings → Cloud** (off by default).
- **Multi-Engine Compare** to evaluate the same position side by side with two UCI engines.
- **Depth Stability** to track how evaluation, best move, and grade evolve across configured passes.
- **Board editor with screenshot / paste-image recognition** using the bundled `board.onnx` model via ONNX Runtime Web (with local piece-template fallback; image pixels never leave memory).
- **Built-in offline coach** for the current position (once analysed by the local engine), plus **Ask Coach** free-form questions when Coach AI is configured.

### Offline Neural Voice
- Read coach notes aloud with your system voice or an optional local neural voice running inside a Web Worker (`onnxruntime-web` + eSpeak NG WASM). Each language keeps its own voice under **Settings → Voice**, and OpenPly says so when it has none for a text.
- Select any text in the app and right-click to have it read aloud with the same voice.
- 33 pinned, SHA-256-verified voice downloads fetched on demand from Hugging Face and served via the read-only `openply-voice:` protocol: **Kokoro 82M** (full precision and 8-bit), **Kitten TTS 0.8** (nano in 8-bit and full precision, micro, mini), and 27 **Piper** voices. Kokoro and Kitten speak English; Piper also speaks Spanish, German, French, Italian, Brazilian Portuguese, Dutch, Polish, Russian and Ukrainian. Other languages use a system voice.

### Library & Opponent Prep
- **Virtualized SQLite library** supporting PGN import (file, paste, drag-and-drop), watched PGN folders, Chess.com and Lichess public account sync, tags, collections, favourites, inline PGN editing, and saved filters. Deleting a game keeps its IDs so automatic imports skip it. Import its PGN manually to restore it.
- **Opponent Prep** (`#/player/<platform>/<username>`) summarizing head-to-head results, recurring positions, and common opening lines by colour.
- **Deep links & Ply Link:** validated `openply://` deep links, and a small [browser extension](extension/README.md) for Firefox and Chromium browsers that sends finished Chess.com and Lichess games to OpenPly. Turn it on per browser under Settings → Ply Link. The extension is not in the browser stores yet and has to be loaded by hand.
- **In-app updater** defaulting to public GitHub Releases with mandatory `SHA256SUMS.txt` verification before staging any installer.

## Download & Quickstart

Installers are published on [GitHub Releases](https://github.com/ExperiencesXP/OpenPly/releases) for tagged `v*` releases alongside `SHA256SUMS.txt`.

| Platform | Architecture | Packages | Notes |
| --- | --- | --- | --- |
| **Windows** | x86-64 | `.exe` (NSIS setup), `.msi` | Built by `.github/workflows/release.yml` on `windows-latest` |
| **Linux** | x86-64 | `.deb`, `.AppImage` | Built on `ubuntu-24.04`; `chmod +x` the AppImage before launching |
| **macOS** | Apple silicon (`aarch64`), Intel (`x64`) | `.dmg` | Built, signed, notarized, and stapled when `OPENPLY_MACOS=true` and Apple signing secrets are configured |

### Engine setup (Stockfish / UCI)

You can import and browse games without an engine. To analyse positions and games:

- **Automatic setup (recommended):** open the Library, **Settings → Engine**, or the sidebar engine menu and choose **Install Stockfish automatically**. OpenPly downloads the newest [Stockfish release](https://github.com/official-stockfish/Stockfish/releases) from GitHub, verifies SHA-256 checksums for both the archive and the executable, probes the UCI handshake, and enables it immediately (no restart required). **Settings → Engine → Stockfish versions** lists every supported release (19, 18, 17.1, 17, 16.1, 16; Stockfish 16 has no Apple silicon build, so it is not offered there). Install any of them in one click, or switch between installed ones without downloading again. Releases published after your OpenPly build (Stockfish 20 and later) appear there after you select **Check for new releases**. Their archives are checked against the SHA-256 that GitHub publishes, and the executable's digest is recorded at install. Supports x86-64 Windows and Linux (universal builds from Stockfish 19, earlier releases prefer AVX2 when compatible), Intel and Apple silicon macOS, and from Stockfish 19 on, arm64 Windows and Linux.
- **Manual setup:** install a trusted UCI engine such as [Stockfish](https://stockfishchess.org/download/) outside OpenPly's data and temporary folders:
  - **Windows** — extract the ZIP to a permanent folder and copy the full path to the `.exe`.
  - **Debian / Ubuntu** — `sudo apt install stockfish` (usually `/usr/games/stockfish`).
  - **macOS (Homebrew)** — `brew install stockfish` (locate with `which stockfish`).

  Then open **Settings → Engine**, select **Browse…** or paste the absolute executable path, and choose **Use this file**. OpenPly checks path safety and runs a UCI handshake before saving it.

## Fair Play

OpenPly is designed for reviewing **finished** games and offline study.

Sealed during-game analysis (`link.sealed_live`) is **off by default**. Even when enabled, it never shows live evaluations, best moves, arrows, move classifications, or sounds while a game is still running — the review opens only after the game ends. Turning it on requires an explicit acknowledgement citing chess.com's Fair Play Policy verbatim, noting that while games against chess.com bots are explicitly exempt, using engines or automated analysis during live human games violates platform rules and can lead to account closure. Enabling it is solely the user's responsibility.

## Build & Test

### Prerequisites
- **Rust** installed via [rustup](https://rustup.rs/) (picks up `rust-toolchain.toml`, currently `1.99.1` with `rustfmt` and `clippy`)
- **Node.js 24+**
- **Linux desktop libraries** (Debian/Ubuntu 24.04): `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev patchelf`
- **Python 3.12** (optional for local checks; required to run the five Python suites)

### Run from source

From the repository root (build the UI first because the Tauri shell embeds `apps/openply/ui/dist`):

```sh
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
cargo test --workspace --locked
cargo build --locked -p openply-app
cargo run --locked -p openply-app
```

To develop only the frontend with synthetic fixtures in your browser, run `npm --prefix apps/openply/ui run dev`.

### Full local verification

Run `bash tools/ci/verify-local.sh` (or `.\tools\ci\verify-local.ps1` in PowerShell; both require Bash and GNU `sha256sum`). It downloads the UI packages from the lockfile with `npm ci` and Playwright's headless Chromium shell (unless `CHROMIUM_PATH` is set; `--a11y` always ensures it). It then checks formatting, runs the release-asset tests, UI tests and build, the browser smoke tests, Clippy with warnings as errors, the workspace tests, and the five Python suites. When Python dependencies are missing it prints a loud warning that those suites were skipped. Pass `--a11y` to also run the headless Chromium WCAG 2.2 A/AA audit (on Linux, run `npx --prefix apps/openply/ui playwright install-deps chromium` once after `npm ci`).

```sh
python3 -m pip install -r tools/ci/requirements.txt
bash tools/ci/test-python.sh python3
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full workspace map, frozen crate contracts, commit conventions, and PR expectations.

## Documentation & Community

| Resource | Purpose |
| --- | --- |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Workspace layout, dev setup, local checks, conventions, and PR workflow |
| [SECURITY.md](SECURITY.md) | Supported versions, private vulnerability reporting, and security boundaries |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Contributor Covenant v2.1 community standards |
| [CHANGELOG.md](CHANGELOG.md) | Release notes following Keep a Changelog |
| [apps/openply/src-tauri/README.md](apps/openply/src-tauri/README.md) | Desktop shell, IPC commands, deep links, updater, CSP, and capabilities |
| [apps/openply/ui/README.md](apps/openply/ui/README.md) | Frontend architecture, puzzle/practice flows, TTS, board importer, and a11y |
| [docs/grading-parity.md](docs/grading-parity.md) | Move classification benchmark (191 held-out games) and confusion matrix |
| [docs/principles.md](docs/principles.md) | Eight practical chess principles specification |
| [docs/review-spec.md](docs/review-spec.md) | Review pipeline, grading, coaching, and sealed-live specification |
| [docs/localization.md](docs/localization.md) | Translation guide (English, Spanish, German) and Coach template rules |
| [spec/grading/README.md](spec/grading/README.md) | Grading fixtures and public benchmark reproduction |
| [spec/link/README.md](spec/link/README.md) | Ply Link native-messaging protocol schemas and transcripts |
| [extension/README.md](extension/README.md) | Browser extension: loading it, permissions, fair play, tests |
| [docs/ply-link-publishing.md](docs/ply-link-publishing.md) | What publishing the extension in the browser stores needs |
| [spec/parity/README.md](spec/parity/README.md) | Parity corpus details |
| [tools/openply-accuracy/README.md](tools/openply-accuracy/README.md) | Accuracy research tools and API etiquette |
| [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) | Bundled and on-demand third-party licences and attributions |

## License

OpenPly is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). Bundled third-party code, artwork, and data remain under their respective licences — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
