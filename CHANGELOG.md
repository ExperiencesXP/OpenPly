# Changelog

All notable changes to OpenPly are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and OpenPly adheres
to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

### Added
- Local-first desktop chess game review shell built with Tauri 2 and TypeScript (`apps/openply`).
- SQLite game archive with PGN import, watched PGN folders, Chess.com and Lichess account sync,
  tags, collections, and favourites.
- Progressive multi-pass UCI engine analysis, expected-point move grading, deterministic coaching
  notes, decision journal, analysis studies, and Insights reports.
- Local training suite: puzzles (including starter set and optional Lichess puzzle DB import),
  endgame/repertoire practice, calculation drills, and clock management.
- Optional local neural read-aloud TTS (verified Hugging Face voice models served via the
  `openply-voice:` protocol) and optional Ply Link native messaging host (`openply-link`).
- Signed/checksum-verified in-app updater defaulting to public GitHub Releases (`SHA256SUMS.txt`
  verification before installer staging and launch) with graceful GitHub API rate-limit handling.
- Cross-platform desktop installers (Windows NSIS/MSI, Linux `.deb`/AppImage, macOS `.dmg`) with
  full icon sets, `LICENSE` (`AGPL-3.0-or-later`), and `THIRD_PARTY_NOTICES.md`.
