# Changelog

All notable changes to OpenPly are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

### Added
- Local-first chess game review desktop app (Tauri 2 shell, SQLite archive, Rust analysis workspace, TypeScript/Vite UI with Chessground).
- Progressive multi-pass UCI engine analysis, move classification, coach explanations, insights, opening explorer, puzzles, and practice lessons.
- Optional read-aloud neural voices served via the restricted `openply-voice:` custom protocol with SHA-256 verification.
- In-app updater defaulting to public GitHub Releases (`UpdateMode::Releases`) with strict `SHA256SUMS.txt` verification and graceful GitHub API rate-limit handling.
- Full standard Tauri desktop icon set (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.icns`, `icon.ico`, `icon.png`) and AGPL-3.0-or-later bundle metadata.
