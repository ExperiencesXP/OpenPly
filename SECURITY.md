# Security Policy

## Supported versions

OpenPly is currently in pre-release development (`0.3.x`). Security fixes are applied to the latest state of `main` and the latest tagged release.

| Version | Supported |
| --- | --- |
| `0.3.x` / `main` | Yes |
| `0.2.x` | Until `0.3.0` is released |
| Older commits / tags | No |

## Reporting a vulnerability

**Please do not report security vulnerabilities through public GitHub issues, pull requests, or discussions.**

Report vulnerabilities privately using [GitHub Security Advisories](https://github.com/ExperiencesXP/OpenPly/security/advisories/new) on `ExperiencesXP/OpenPly`.

Please include as much of the following as you can:
- A clear description of the vulnerability and its potential impact.
- Affected OpenPly version or commit SHA, operating system, and CPU architecture.
- Step-by-step reproduction instructions or a minimal proof of concept.
- Whether the issue involves the desktop shell, webview UI, `openply-link` native host, engine installer, updater, or a dependency.

Maintainers will acknowledge and triage reports on a best-effort basis, coordinate a fix privately, and credit reporters who wish to be acknowledged once a patch is released.

## Security boundaries

OpenPly is designed as a local-first desktop app with narrow trust boundaries:

- **UCI engine path validation (`apps/openply/src-tauri/src/engine_path.rs` & `engine_install.rs`):**
  OpenPly accepts only absolute paths to existing regular executable files (`.exe` on Windows, executable bit on Unix). It refuses binaries inside the temporary directory or OpenPly's own data directory, with one exception: managed Stockfish binaries under `managed_engines/` whose SHA-256 is verified on download *and* on every launch. Releases compiled into OpenPly pin both the archive and the executable digest. Releases published after the build are checked against the archive SHA-256 that GitHub publishes for the asset, and the extracted executable's digest is recorded in `managed_engines/discovered.json` at install; a recorded digest never stands in for a compiled-in pin. Candidate engines must complete a timed UCI handshake (`uci` / `uciok`, 10 s timeout) before being saved.
- **Least-privilege Tauri capabilities & strict CSP (`apps/openply/src-tauri/tauri.conf.json`, `capabilities/default.json`):**
  The `main` window grants only `core:event:allow-listen` and `core:event:allow-unlisten` (omitting `core:default` and `deep-link:default`), sets `withGlobalTauri: false`, and disables Tauri's `asset:` protocol. The CSP restricts scripts to `'self' 'wasm-unsafe-eval'` (no `'unsafe-eval'`), blocks iframes/plugins/form submissions (`frame-src 'none'`, `object-src 'none'`, `form-action 'none'`), locks `base-uri 'self'`, and pairs `Cross-Origin-Opener-Policy: same-origin` with `Cross-Origin-Embedder-Policy: credentialless` for cross-origin-isolated WebAssembly.
- **Local-only data & zero telemetry:**
  Games, evaluations, bookmarks, studies, puzzles, and training history stay in your local SQLite archive (`openply.sqlite`). OpenPly ships no telemetry, analytics, or crash-reporting SDKs. Outbound network connections occur only when you initiate them (account sync, PGN import from a link you enter, the Lichess opening explorer, optional Lichess cloud eval, chessdb.cn evals, Syzygy tablebases, optional Wikibooks opening descriptions, verified asset downloads, manual Stockfish release checks, optional update checks, or opt-in Ask Coach).
- **Pinned, read-only model schemes (`voice_models.rs`, `maia_models.rs`):**
  Optional neural voice models (`openply-voice:`) and Maia-2 weights (`openply-maia:`) are restricted to compiled-in catalogue allow-lists, downloaded over HTTPS from Hugging Face, verified against exact byte size and SHA-256 before retention, and served strictly read-only from OpenPly's data directory.
- **Verified in-app updater (`updater.rs`, `updater/`):**
  Release updates default to public GitHub Releases and refuse to stage any installer without a matching checksum from `SHA256SUMS.txt` (or `<asset>.sha256`), and never downgrade or reinstall the running version. Downloads and redirects are restricted to HTTPS on OpenPly's current repository (`ExperiencesXP/OpenPly`), its planned GitHub organization (`OpenPly-app/OpenPly`), the repository's permanent GitHub API ID, and GitHub's release asset hosts. Once `tools/release/update-signing-keys.txt` lists a minisign key, builds made from it also require `SHA256SUMS.txt.minisig` signed by a listed key for that release's tag, so publishing a release on GitHub is no longer enough to ship an installer. Local branch builds disable git hooks via `core.hooksPath` and only operate inside managed checkouts created by OpenPly. Because a build runs the branch's own npm and cargo scripts, Branch mode builds only `main` and branches GitHub marks protected; any other branch needs the "Allow unprotected branches" setting, and a branch whose protection can't be confirmed (offline, rate-limited) is refused.
- **Untrusted inputs & isolated keys:**
  - `openply://` deep links (`deeplink.rs`) are capped at `16 KiB` and strictly validated in Rust (rejecting control characters, whitespace, quotes, unknown routes, and malformed percent escapes); links only navigate or pre-fill forms; they never import games or change settings by themselves. A review link to a game that has not been analysed yet starts its analysis, as opening it from the Library does, and the result is saved in the archive.
  - Ply Link (`crates/openply-link`, enabled per browser in **Settings → Ply Link** on `main`; disabled in Settings in `0.2.0`) caps native-messaging frames (`1 MB` host-to-extension) and never sends position-dependent data for sealed live games.
  - Optional Ask Coach (`coach_ai.rs`) is off by default; API keys stay inside the Rust process (never logged, never returned to the webview, scrubbed from errors), prompts are built from verified Rust facts, and every cited move is re-checked with `shakmaty`.
  - Optional Wikibooks opening descriptions (`wikibooks.rs`) are off by default; requests are made only from Rust (without widening the webview CSP), send only validated opening SAN moves from the standard starting position (never player names, game IDs, accounts, custom FENs, or screenshot-derived positions), enforce timeouts, a `128 KiB` response cap, rate-limit backoff, and cached expiry in `openply.sqlite`, refuse redirects, and reduce the answer to plain text. The source and licence links open in the browser through a command that allows `https://en.wikibooks.org/wiki/` and `https://creativecommons.org/licenses/` addresses, the exact [Lichess Opening Explorer documentation URL](https://lichess.org/api#tag/Opening-Explorer), and the source and model card URLs listed in the voice catalogue.
  - Optional translation of those descriptions (`opening_translation.rs`) is off by default and needs both features above. Only the Translate button sends a request, through the Ask Coach client and to the server configured there, which may be remote. Rust takes the excerpt from its own cache and sends that text and the target language, with no game, player or archive data. The excerpt is delimited as untrusted input; the answer is reduced to bounded plain text and refused if its chess moves differ from the excerpt's. A target language typed in Settings becomes part of the prompt, so Rust accepts only one short line of letters, marks, spaces, hyphens, apostrophes and parentheses.
  - Saved secrets (the Coach AI API key, the updater's GitHub token, the Lichess explorer token and the optional Lichess sync token) are kept in the operating system's credential store (`secrets.rs`): Keychain on macOS, Credential Manager on Windows, the Secret Service on Linux. Secrets an older version stored in `openply.sqlite` move there on the next start. Where no credential store answers within 3 s, or with `OPENPLY_NO_KEYCHAIN=1`, legacy secrets stay in the archive and Settings → Coach AI says so; the Lichess sync token is stored only in the system keychain and is never written to `openply.sqlite`. A key saved in Settings → Coach AI takes precedence over `OPENPLY_COACH_AI_API_KEY`, and `OPENAI_API_KEY` is read only for OpenAI's own servers.
- **Fair Play isolation (`sealed_live.rs`):**
  Sealed during-game analysis (`link.sealed_live`) is disabled by default and cannot be turned on without explicit user acknowledgement (`acknowledged_warning: true`).

## Out of scope

- Findings that require an attacker to already have arbitrary local code execution as your OS user.
- Attacks against third-party services (Chess.com, Lichess, Hugging Face, GitHub, or user-configured LLM endpoints) outside OpenPly's client code.
- Voluntarily selecting a malicious local UCI engine binary outside OpenPly's managed installer.
