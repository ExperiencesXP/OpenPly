# OpenPly desktop shell (`apps/openply/src-tauri`)

The Tauri 2 shell around the review UI: the archive of record, the analysis queue, the command
surface the webview calls, and `openply://` deep links.

```
apps/openply/src-tauri/
  tauri.conf.json           identifier org.openply.app, productName OpenPly, window "main"
  capabilities/default.json core:default + deep-link:default for the window
  src/lib.rs                the Tauri builder: plugins, state, worker, discovery, deep links
  src/ipc.rs                #[tauri::command] wrappers (snake_case arguments)
  src/commands.rs           Backend: every command as a plain, testable method
  src/queue.rs              the analysis worker: passes, grading, storage, analysis-progress
  src/engine.rs             discovery state + the one engine process (EngineRunner)
  src/bundle.rs             get_bundle in the UI's ReviewBundle shape
  src/settings.rs           settings store (one archive key per field)
  src/sealed_live.rs        the sealed-live opt-in and its verbatim policy warning
  src/deeplink.rs           openply:// parsing (untrusted input)
  src/updater.rs            in-app updater (GitHub Releases and local branch builds)
  src/error.rs              AppError, serialized to one string for the UI
  tools/make_icon.py        regenerates icons/ without an image toolchain
```

## Running and building

```bash
# UI once, because the config embeds ../ui/dist at compile time
npm --prefix apps/openply/ui install
npm --prefix apps/openply/ui run build

# debug binary (no bundling, no icon tooling needed)
cargo build -p openply-app        # -> target/debug/openply-app.exe

# full Tauri CLI path (rebuilds the UI via beforeBuildCommand, then bundles)
cd apps/openply/src-tauri && ../ui/node_modules/.bin/tauri build --debug --no-bundle
```

`build.beforeBuildCommand`/`beforeDevCommand` run `npm --prefix ui …`; the Tauri CLI runs them
from `apps/openply` (the parent of `src-tauri`), which is where the `ui/` project lives.

Logs go to stderr; `OPENPLY_LOG=debug` raises the level. Startup logs `archive opened` and
`engine discovered` with the candidates, which is what the smoke test checks.

## Platforms and releases

`.github/workflows/checks.yml` runs on every pull request: Windows (UI tests and build, workspace tests, app build),
Linux on `ubuntu-24.04` (the same, plus the UI accessibility audit and a debug `.deb` whose contents are checked) and,
when the repository variable `OPENPLY_MACOS` is `true`, macOS (tests and an unsigned debug `.app`).

`.github/workflows/release.yml` builds on a `v*` tag: NSIS and MSI on Windows, `.deb` and AppImage on Linux, and with
`OPENPLY_MACOS=true` one signed, notarized and stapled `.dmg` per architecture (`aarch64`, `x64`). The macOS job
needs these secrets, and fails early, naming the missing ones, if any are absent:

| Secret | What it is |
| --- | --- |
| `APPLE_CERTIFICATE` | base64 of the *Developer ID Application* certificate and key (`.p12`) |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12` password |
| `APPLE_ID` | the Apple ID notarization runs as |
| `APPLE_PASSWORD` | an app-specific password for that Apple ID |
| `APPLE_TEAM_ID` | the 10-character team id |

Tauri signs the `.app` with the hardened runtime and notarizes and staples it; the workflow then signs, notarizes and
staples the `.dmg` itself and checks both with `spctl`, `codesign --verify --deep --strict` and `stapler validate`
before uploading. DMG names carry the arch token the updater matches (`select_release_asset`). The publish job waits
for the macOS job when it runs and goes ahead without it when it is skipped.

A manual run (`workflow_dispatch`) builds a tag that already exists on the remote: push the `v*` tag first, then
start the run with it (or from it). The tag's version must match `Cargo.toml` and `tauri.conf.json`, and it must
still point at the built commit when the publish job runs. Only a draft release has its assets replaced; the assets of
a published release are never overwritten, so the run fails instead. Bump the version (or delete the release) to
publish again.

Every release must ship `SHA256SUMS.txt` (or one `<asset>.sha256` per installer): the in-app updater refuses to
install a release whose installer it cannot verify, and never installs the running version or an older one.

## Where state lives

Everything is in the archive both the app and `openply-link` open:
`openply_core::paths::default_archive_path()` (`%APPDATA%\OpenPly\OpenPly\data\openply.sqlite`
on Windows, `OPENPLY_DATA_DIR` overrides it).

Settings are one key per field in the archive's `settings` table: the UI's `ReviewSettings` fields,
plus `class_labels`, `accuracy_method`, `engine.path`, `engine.depths` and `link.sealed_live`
(default `false`).

## The analysis queue

One worker task, one engine process, three passes (12 / 18 / 24 by default; `engine.depths` changes
the depths, never the pass count or multi-PV width). After **each** pass the worker grades the game
with `openply_analysis::grade_game` (ratings from the game, `RULES_VERSION`) and stores the evals and
the analysis, then emits `analysis-progress`:

```jsonc
{ "gameId": "chesscom:123", "pass": 0, "index": 7, "total": 61, "depth": 12, "status": "running" }
{ "gameId": "chesscom:123", "pass": 2, "total": 61, "depth": 24, "status": "complete" }
```

`status` is `queued | running | partial | complete | cancelled | failed`. Cancelling a running game
stops the search (`EngineHandle::stop` through the watch channel `analyse_game` already honours) and
reports `cancelled`; cancelling a queued game drops it before the engine sees it.

`sync_account` is one long call, so it also reports counts as it goes: one `sync-progress` event per
stored batch, then one closing event with the totals (which is how a sync that found nothing reports).

```jsonc
{ "platform": "chesscom", "username": "example_player", "fetched": 120, "inserted": 118 }
```

The engine starts on the first job, with `Threads = available_parallelism - 1` (minimum 1) and
`Hash = 512`. A crashed engine is dropped so the next job starts a fresh process.

## Commands

`list_games`, `get_game`, `get_analysis`, `set_favourite`, `get_coach_notes`, `get_summary_line`,
`get_bundle`, `get_settings`, `set_settings`, `get_sealed_live_warning`, `import_pgn`,
`sync_account`, `list_accounts`, `add_account`, `remove_account`, `request_analysis`,
`cancel_analysis`, `engine_status`, `install_link_host`, `uninstall_link_host`, `link_host_status`.

Arguments are snake_case (`invoke('get_bundle', { id })`,
`invoke('set_settings', { settings, acknowledged_warning })`,
`invoke('set_favourite', { id, favourite })`); return values are the Rust serde JSON the UI types in
`../ui/src/data/types.ts` describe.

`list_games` returns one row per game: the display pair `title`/`subtitle` plus `white`, `black`,
`user_color`, `time_control_raw` (the raw control, never re-formatted), `opening`, `favourite`,
`analysis_depth`, `ply_count`, `analysed` and `accuracy`. All of it comes from the one query
(including the analysis left join), so the library does not follow a page with per-row reads.
`GameQuery.sort` is `newest_first | oldest_first | accuracy_first | rating_first`; the last two rank
the side the archive owner played and put rows without an accuracy or rating last.

`get_bundle` returns `{game, analysis, coach, summaryLine, positions}`. `positions` is the one part
no crate stores: per ply the FEN before/after, up to three engine alternatives in the position
before (SAN and UCI), and the legal-move count. `sacrifice` is `false` because `PlyAnalysis` does not
carry the sacrifice walk.

## Deep links

`openply://` is registered through `tauri-plugin-deep-link`; the app is single-instance, so a click
focuses the running window. Validated routes are emitted to the webview as `deep-link`:

| Link | Route |
| --- | --- |
| `openply://game/<id>`, `openply://review/<id>` | `{kind: "review", game_id}` |
| `openply://open?pgn=…` (percent-encoded) | `{kind: "open", pgn}` |
| `openply://import?source=chesscom\|lichess&user=…` | `{kind: "import", source, user}` |
| `openply://player/<platform>/<username>` | `{kind: "player", platform, username}` |
| `openply://insights` | `{kind: "insights"}` |

Parsing is the security boundary: control characters, whitespace, quotes, other schemes, unknown
routes and malformed percent-escapes are refused before anything reaches the webview. A link only
navigates or pre-fills; none of them writes to the archive or starts work on its own.

Windows normalises a registered link before the handler sees it — a path-less route arrives as
`openply://insights/` and a query arrives as `openply://import/?…` — so one trailing slash before
the query or the end of the path is not treated as a segment.

## Sealed live opt-in

`link.sealed_live` is off by default. `set_settings` refuses to turn it **on** unless the call
carries `acknowledged_warning: true`, and `get_sealed_live_warning` returns the text to show
(chess.com's Fair Play Policy quoted verbatim, the bot exemption, and that enabling it is the user's
decision). Turning it off, or saving other settings while it is on, needs no acknowledgement.

## Ply Link host

`install_link_host` / `uninstall_link_host` call `openply_link::manifest` for `openply_link` and are
only ever reached from an explicit settings action. The binary is looked up next to the app
(`openply-link.exe`), overridable with `OPENPLY_LINK_PATH`.

`link_host_status` reads that registration back from disk, so settings can show the state without
installing anything first. `installed` means the manifest parses, names `openply_link` and still
points at a binary that exists; a manifest whose executable moved is reported as not installed, and
`registry_key` is only filled in on Windows when the registration is live.

## Window

`tauri.conf.json` sets `dragDropEnabled: false`: with the default, WebView2 swallows a file dropped
on the window and the page never sees the `drop` event, so the Import screen's drop target would
silently do nothing. The file picker works either way.

## Security, CSP and capabilities

`app.withGlobalTauri` is `false` so only bundled ES modules using `@tauri-apps/api` can call the
IPC bridge. `capabilities/default.json` grants least-privilege access strictly to the `"main"`
window:

- `core:default`: Tauri core APIs (events for `analysis-progress`, `analysis-queue`,
  `sync-progress`, `deep-link`, and `updater-status`).
- `deep-link:default`: read-only `allow-get-current` only (it does not grant `register` or
  `unregister`). Incoming `openply://` links are parsed and validated in Rust (`src/deeplink.rs`)
  before anything reaches the webview.

Every directive in `app.security.csp` is required:

| Directive | Reason |
| --- | --- |
| `default-src 'self'` | Restricts all loads to the bundled app origin by default. |
| `script-src 'self' 'wasm-unsafe-eval'` | Required to compile and run the bundled `onnxruntime-web` and `phonemizer` (eSpeak NG) WebAssembly modules for read-aloud. Plain `'unsafe-eval'` and inline scripts remain blocked. |
| `worker-src 'self' blob:` | Required for Vite/module dedicated web workers (`src/tts/worker.ts`) and bundled WASM worker spawning. |
| `img-src 'self' data:` | Bundled artwork plus `data:` PNG URLs for the share-card preview (`src/ui/shareImage.ts`). |
| `style-src 'self' 'unsafe-inline'` | Dynamic inline `style` attributes for progress widths, board piece transforms, `--cls` custom properties, and bundled cburnett SVG styling. |
| `font-src 'self' data:` | Bundled fonts and any inlined `data:` font faces. |
| `connect-src 'self' ipc: http://ipc.localhost openply-voice: http://openply-voice.localhost` | `'self'` allows the speech worker to fetch bundled `.wasm` files from the app origin; `ipc:` / `http://ipc.localhost` carry Tauri IPC; `openply-voice:` / `http://openply-voice.localhost` serve verified local neural voice files registered in `src/lib.rs` (`src/voice_models.rs`). |
| `object-src 'none'; frame-src 'none'; base-uri 'self'; form-action 'none'` | Closes unused plugin, iframe, `<base>` injection, and form submission sinks. |

`Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: credentialless`
provide cross-origin isolation for the webview.

## Tests

`cargo test -p openply-app` runs the command surface against a temp archive, the worker against a
scripted runner (no engine), the deep-link parser, the settings store and the bundle shape (the key
sets are compared with `../ui/src/data/types.ts`).

The import and sync paths call `openply-import`, which is implemented in parallel (lane I); the
tests exercise the store path through `Backend::store_parsed`, so they do not need the parsers.
