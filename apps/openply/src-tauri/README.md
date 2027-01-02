# OpenPly desktop shell (`apps/openply/src-tauri`)

The Tauri 2 shell around the review UI: the archive of record, the analysis queue, the command
surface the webview calls, and `openply://` deep links.

```
apps/openply/src-tauri/
  tauri.conf.json           identifier org.openply.app, productName OpenPly, window "main"
  capabilities/default.json least-privilege event listen/unlisten permissions for the main window
  src/lib.rs                the Tauri builder: plugins, state, worker, discovery, deep links
  src/ipc.rs                #[tauri::command] wrappers (snake_case arguments)
  src/commands.rs           Backend: command surface root (split by topic under src/commands/)
  src/queue.rs              the analysis worker: passes, grading, storage, analysis-progress (split under src/queue/)
  src/engine.rs             discovery state + the one engine process (EngineRunner)
  src/bundle.rs             get_bundle in the UI's ReviewBundle shape
  src/settings.rs           settings store (one archive key per field)
  src/secrets.rs            API keys and tokens in the OS credential store (archive fallback)
  src/archive_backup.rs     Settings → Backup: archive copies, and restores applied at startup
  src/start.rs              asks before an upgrade when the archive could not be copied
  src/sealed_live.rs        the sealed-live opt-in and its verbatim policy warning
  src/deeplink.rs           openply:// parsing (untrusted input)
  src/updater.rs            in-app updater (GitHub Releases and local branch builds; split under src/updater/)
  src/error.rs              AppError, serialized to one string for the UI
  tools/make_icon.py        regenerates every icon (desktop, UI logo, extension) without external tools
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

Logs go to stderr and to `logs/openply.log` in the data folder; the Ply Link host writes only to
`logs/openply-link.log`. Each keeps at most three files of 1 MiB. `OPENPLY_LOG=debug` raises the
level (`OPENPLY_LINK_LOG` for the host). Both outputs pass through `openply_link::redact`, and the
text of a log field appears only when the field is listed in `openply_link::logging`: use a listed
name for text that can never identify a person or a game, and quote user input in error messages.
Startup logs `archive opened` and
`engine discovered` with the candidates, which is what the smoke test checks.

## Managed Stockfish

The desktop UI calls `stockfish_releases` for every installable release, newest first, each with
its compatible builds in preference order and the installed executable, if any. It sends
`install_stockfish` a `version`, a `build_id` and a Tauri progress channel. When that release is
already installed and still verifies, the command switches to it without downloading. The command
returns the new `engine_status` after saving the path. `pick_engine_file` only fills the manual
path field. Each release keeps its own versioned file under `managed_engines/`.

Releases in the `PINS` table of `src/engine_install.rs` pin the archive and executable digests.
The shell checks an installed executable against its compiled digest before launching it.
Only **Check for new releases** in Settings → Engine asks the GitHub Releases API for newer
versions. Automatic lists use local pins, receipts and results cached for one hour. Only final `sf_X` or `sf_X.Y` releases with assets named for a
compatible build and a GitHub `sha256:` digest qualify. The download URL is built from the tag and
build ID, not taken from the API. After the archive matches GitHub's digest and the executable
answers UCI, the installer records the executable's digest in `managed_engines/discovered.json`.
That receipt is honoured only for versions newer than every pin, so it can never stand in for a
compiled digest.

To pin a new release, download its assets, check them against the official GitHub release asset
digests, and hash the exact regular executable member in each archive. Then add one `PINS` row per
build. If a release renames its assets, extend `preference()` as well. Removing an old pin also
revokes permission to run that version under `managed_engines/`. Set
`OPENPLY_STOCKFISH_ARCHIVES` to a directory of `sf_<version>/<asset>` downloads and run
`cargo test --locked -p openply-app local_release_archives` to check the pins of the archives found
and probe compatible builds offline.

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

Until those secrets exist, **macOS test build** (`.github/workflows/macos.yml`, started by hand for any tag or branch)
runs the workspace tests with Stockfish on a Mac, builds a `.dmg` per architecture and starts the app once. The app has
only an ad hoc signature: the first start needs **System Settings → Privacy & Security → Open Anyway**.

The release also runs **Installed desktop** as a required reusable workflow against the exact resolved tag commit;
a version tag does not start a second, independent installer-test run. A failed, timed-out or cancelled installer
test blocks publishing. After fixing or confirming a transient failure, use **Re-run failed jobs** on the release run;
the publish job remains blocked until the installer tests succeed.

Both workflows pin every action to a full commit SHA, with the release tag in a trailing comment; Dependabot's
`github-actions` updates move the SHA and the comment together. Release jobs restore no cache (no `rust-cache`, no npm
cache), so a cache entry written by another run can never end up in a published or signed installer. Cold builds are
slower, which is why the Windows and Linux release jobs have 75-minute timeouts.

A manual run (`workflow_dispatch`) builds a tag that already exists on the remote: push the `v*` tag first, then
start the run with it (or from it). The tag's version must match `Cargo.toml` and `tauri.conf.json`, and it must
still point at the built commit when the publish job runs. Only a draft release has its assets replaced; the assets of
a published release are never overwritten, so the run fails instead. Bump the version (or delete the release) to
publish again.

Every release must ship `SHA256SUMS.txt` (or one `<asset>.sha256` per installer): the in-app updater refuses to
install a release whose installer it cannot verify, and never installs the running version or an older one.

Release checksums can also be signed with [minisign](https://jedisct1.github.io/minisign/). The public keys the
updater trusts are compiled in from `tools/release/update-signing-keys.txt`. While that file lists none, releases
are checked by checksum alone. Once it lists a key, every build made from it installs a release only when
`SHA256SUMS.txt.minisig` verifies against one of the keys with the trusted comment `openply-release <tag>`, so a
signed manifest can't be republished under another tag. The publish job then signs with the
`OPENPLY_MINISIGN_SECRET_KEY` secret (`tools/release/sign-release.sh`) and fails without it. To set up signing:

1. On a trusted computer, run `minisign -G -W -p openply-update.pub -s openply-update.key`. `-W` leaves the key
   unencrypted, which CI needs. Keep an offline copy of both files.
2. In GitHub, open Settings → Environments → `release`. Limit it to `v*` tags, then add the contents of
   `openply-update.key` as the secret `OPENPLY_MINISIGN_SECRET_KEY`.
3. Add the second line of `openply-update.pub` (it starts with `RW`) to `tools/release/update-signing-keys.txt`
   and release as usual. The updater never installs an older release, so earlier unsigned releases don't matter.

To rotate keys, list the new key next to the old one, switch the secret, and remove the old key a release later.

Branch mode builds a branch on the user's computer, running that branch's npm and cargo build scripts, so it
builds only `main` and branches GitHub's branches API marks `protected` (`AppUpdater::ensure_branch_buildable`).
Any other branch needs `updater.allow_unprotected_branches` (Settings → Updates → "Allow unprotected branches");
when protection can't be confirmed, offline or rate-limited, the build is refused. Protect a branch on GitHub
before asking testers to build it.

## Where state lives

Everything is in the archive both the app and `openply-link` open:
`openply_core::paths::default_archive_path()` (`%APPDATA%\OpenPly\OpenPly\data\openply.sqlite`
on Windows, `OPENPLY_DATA_DIR` overrides it).

Settings are one key per field in the archive's `settings` table: the UI's `ReviewSettings` fields,
plus `class_labels`, `accuracy_method`, `engine.path`, `engine.depths` and `link.sealed_live`
(default `false`).

Secrets are the exception: `coach_ai.api_key`, `updater.github_token` and `lichess.explorer_token`
live in the OS credential store under the service `org.openply.app`, with the settings key as the
account (`src/secrets.rs`). `SettingsCache` reads them at startup, moving any value still in the
archive into the store and clearing it there, and on save writes only the secrets that changed. When
no store answers within 3 seconds, or `OPENPLY_NO_KEYCHAIN=1` is set, they stay in the archive as
before and `get_settings` reports `secrets_in_keychain: false`. With no saved Coach AI key, the
app falls back to `OPENPLY_COACH_AI_API_KEY` for any OpenAI-compatible server, and to
`OPENAI_API_KEY` only for OpenAI's own servers. Unit tests never touch the real store
(`SecretVault::for_app` keeps them in the archive under `cfg(test)`). Several archives on one OS
account share the same secrets.

Settings → Backup and restore copies the archive with `VACUUM INTO` from a read-only connection
(`openply_core::backup`), so a backup is consistent while the app and the link host keep writing.
A restore never swaps files under an open archive: the chosen file is checked (an intact OpenPly
archive no newer than this build) and copied to `openply.sqlite.restore`. The next start, before
anything opens the archive, saves the current archive as `openply-before-restore-<UTC time>.sqlite`
in the same folder and copies the backup in with SQLite's online backup API, so a failed restore
leaves the archive as it was. The result stays in `restore-result.json` until dismissed in Settings;
a staged file that fails is renamed `openply.sqlite.restore-failed` and not retried.

Before a schema upgrade, the app or the link host, whichever opens the archive first, saves a copy as
`openply-before-upgrade-v<schema>-<UTC time>.sqlite` in the same folder. If that fails (a full disk,
a read-only folder), nothing opens the archive. The window shows the reason and offers to try again, go
on without a copy or quit (`src/start.rs`, `ui/src/ui/startGate.ts`). The link host cannot ask, so it
reports the archive as unavailable until the app has dealt with it.

After an upgrade the app says once that a copy was kept (`upgrade-copies-noticed.json` remembers it).
Settings → Backup and restore lists the copies and can delete them; OpenPly never does so by itself.
A start removes `.partial` files that an interrupted copy left next to the archive once they are a day old,
and no other files.

To go back to the older version:

1. Close OpenPly and the browser.
2. Move `openply.sqlite`, `openply.sqlite-wal` and `openply.sqlite-shm` (the last two may be missing)
   to another folder. SQLite replays a `-wal` file that is left behind into whatever takes the
   archive's place, which corrupts it.
3. Copy, do not move, the saved copy to `openply.sqlite` and install the older version.

`tests/upgrade.rs` covers the upgrade from 0.2.0; see `tools/release/upgrade/README.md`.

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

The authoritative list is `generate_handler!` in `src/lib.rs`. By area:

- **Library, import & sync:** `list_games`, `count_games`, `get_game`, `get_analysis`,
  `set_favourite`, `set_game_owner_override`, `get_editable_pgn`, `save_game_pgn`, `import_pgn`,
  `import_pgn_url`, `sync_account`, `watched_pgn_status`, `set_watched_pgn_folder`, `pick_watched_pgn_folder`, `list_accounts`,
  `add_account`, `account_game_counts`, `remove_account`, `set_account_auto_sync`, `set_account_owner`,
  `export_annotated_pgn`, `pick_pgn_export_path`, `export_library_pgn`,
  `cancel_library_pgn_export`, `list_library_tags`, `edit_library_tag`, `set_library_favourites`,
  `delete_library_games`, `list_library_collections`, `save_library_collection`
- **Start and quit (`src/start.rs`):** `start_status`, `start_choose`, `quit_app`
- **Review, bookmarks, journal & studies:** `get_bundle`,
  `grade_branch_move`, `get_grading_status`, `regrade_stale_games`, `dismiss_grading_notice`,
  `review_cloud_eval`, `cloud_eval_fen`, `review_threat`, `review_tablebase`, `review_find_position`,
  `mark_local_only_positions`, `game_is_local_only`, `position_is_local_only`,
  `list_review_bookmarks`, `save_review_bookmarks`, `list_decision_journal`, `save_decision_entry`,
  `delete_decision_entry`, `get_review_progress`, `list_review_progress`, `save_review_progress`,
  `reset_review_progress`, `list_analysis_studies`, `save_analysis_study`, `delete_analysis_study`
- **Ask Coach (optional AI):** `coach_ai_chat`, `coach_ai_list_models`, `coach_ai_test_connection`
- **Engine, analysis queue & live analysis:** `request_analysis`, `prioritise_analysis`,
  `request_analysis_batch`, `cancel_analysis`, `cancel_all_analysis`, `pause_analysis`,
  `resume_analysis`, `analysis_queue`, `analyse_position`, `position_talk`, `analyse_infinite`,
  `stop_infinite`, `analyse_position_exact`, `validate_position`, `explain_candidate_move`, `compare_engines`, `engine_status`,
  `stockfish_releases`, `install_stockfish`, `pick_engine_file`, `pick_compare_engine_file`
- **Insights & opening explorer:** `get_insights`, `archive_opening_explorer`, `opening_explorer`
- **Puzzles, Practice & training results:** `puzzle_counts`, `list_puzzles`, `woodpecker_sets`,
  `create_woodpecker`, `save_woodpecker`, `rename_woodpecker`, `delete_woodpecker`, `blunder_shield`, `daily_puzzle`, `generate_puzzles`,
  `cause_training_puzzles`, `add_training_puzzle`, `record_puzzle_attempt`, `puzzle_stats`,
  `puzzle_history`, `puzzle_theme_rates`, `remove_puzzle_database`, `lichess_puzzle_info`,
  `download_puzzle_database`, `puzzle_download_status`, `cancel_puzzle_download`,
  `record_training_result`, `import_training_baseline`, `training_totals`, `practice_lessons`,
  `practice_overview`, `practice_tablebase`, `practice_judge`, `practice_best_defence`,
  `practice_tablebase_enabled`, `practice_set_tablebase`, `practice_record_lesson`,
  `practice_mine_repertoire`, `practice_import_repertoire`, `practice_repertoires`,
  `practice_rename_repertoire`, `practice_delete_repertoire`,
  `practice_add_repertoire_reply`, `practice_opening_stats`, `practice_review_move`,
  `practice_due_reviews`, `practice_choose_move`, `practice_engine_strength`, `practice_from_game`,
  `practice_finish`,
  `practice_predict_human_moves`, `practice_coach_move`, `practice_conversion_challenges`
- **Settings, backups, Ply Link, models, updater & deep links:** `get_settings`, `set_settings`,
  `get_sealed_live_warning`, `backup_archive`, `stage_archive_restore`, `cancel_archive_restore`,
  `archive_backup_status`, `dismiss_restore_result`, `dismiss_upgrade_notice`,
  `delete_upgrade_copy`, `restart_app`, `install_link_host`, `uninstall_link_host`,
  `link_host_status`, `check_link_host`, `voice_models_status`, `download_voice_model`,
  `cancel_voice_download`, `delete_voice_model`, `maia_models_status`, `download_maia_model`,
  `cancel_maia_download`, `delete_maia_model`, `updater_status`, `updater_check_prerequisites`,
  `updater_list_branches`, `updater_check`, `updater_start`, `updater_cancel`,
  `updater_install_and_restart`, `pick_update_build_folder`, `take_pending_deep_links`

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
`GameQuery.opening` searches the opening's name and ECO code by words; `opponent_rating_min` and
`opponent_rating_max` are inclusive and leave out games without that rating.

`get_bundle` returns `{game, repertoire_deviation (optional), analysis, coach, summaryLine, talk,
positions, openings, principles}` (`src/bundle.rs`). `positions` holds per-ply FEN before/after,
up to three engine alternatives in the position before (SAN and UCI), stored depth, evaluation
source, legal-move count, and `sacrifice` (true when the played move offers two or more pawn units).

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
only ever reached from an explicit settings action. The registered program is `openply-link` when it
lies next to the app (a development build) or `OPENPLY_LINK_PATH` names it, else the app itself:
`main.rs` recognises the arguments a browser passes and serves the host instead of opening a window.
An installed app therefore ships no second binary. An AppImage registers the image file.

`link_host_status` reads that registration back from disk, so settings can show the state without
installing anything first. A manifest that exists but does not work is reported with a `problem`
code, and `registry_key` is only filled in on Windows when the registration is live.
`check_link_host` starts the registered program the way the browser does and reports what it
answered. The codes are listed in [spec/link](../../../spec/link/README.md#status).

## Window

`tauri.conf.json` sets `dragDropEnabled: false`: with the default, WebView2 swallows a file dropped
on the window and the page never sees the `drop` event, so the Import screen's drop target would
silently do nothing. The file picker works either way.

## Security, capabilities and CSP

`capabilities/default.json` applies least privilege to the `main` window:

- Grants only `core:event:allow-listen` and `core:event:allow-unlisten`, which `@tauri-apps/api/event`
  uses to subscribe to shell events (`analysis-progress`, `analysis-queue`, `sync-progress`,
  `deep-link`, `updater-status`, `watched-pgn-update`).
- Omits `core:default` (which would also expose window/webview/menu/tray/path/image commands the UI
  never calls) and `deep-link:default` (deep links are parsed and validated in Rust via
  `deeplink::parse` before delivery through `deep-link` events and `take_pending_deep_links`).
- File and folder dialogs open only from purpose-specific Rust commands with fixed titles and
  filters, so the webview needs no dialog or file system capability.
- `withGlobalTauri: false` keeps `window.__TAURI__` unset; the UI imports `@tauri-apps/api` as ES
  modules only.
- The Tauri `asset:` protocol is not enabled.

Every directive in `app.security.csp` (`tauri.conf.json`) is scoped to a concrete runtime need:

| Directive | Why it is required |
| --- | --- |
| `default-src 'self'` | Baseline: only assets embedded in the app origin are allowed unless widened below. |
| `script-src 'self' 'wasm-unsafe-eval'` | Bundled ES modules (`'self'`) plus WebAssembly compilation (`'wasm-unsafe-eval'`, not `'unsafe-eval'`) required by `onnxruntime-web` and `phonemizer` (eSpeak NG) for local neural read-aloud TTS. |
| `worker-src 'self' blob:` | The UI's module Web Workers (`ui/src/tts/worker.ts` and `ui/src/maia/worker.ts`) and `blob:` workers spawned internally by `onnxruntime-web` multi-threaded WASM and `phonemizer`. |
| `img-src 'self' data:` | Bundled chess pieces and UI artwork (`'self'`), inline SVG board pattern (`styles/board.css`), and `data:image/svg+xml` rendering in `ui/src/ui/shareImage.ts`. |
| `style-src 'self' 'unsafe-inline'` | Bundled stylesheets (`'self'`) plus dynamic inline `style="..."` attributes used by Chessground piece transforms, eval bars, and progress tracks. |
| `font-src 'self' data:` | Bundled/system fonts (`'self'`) and inlined `data:` font assets if produced by Vite. |
| `connect-src 'self' ipc: http://ipc.localhost openply-voice: http://openply-voice.localhost openply-maia: http://openply-maia.localhost` | `'self'` lets the speech and Maia workers `fetch()` bundled `.wasm`/`.data` files; `ipc:` / `http://ipc.localhost` is Tauri 2's IPC transport across macOS/Linux/Windows; `openply-voice:` / `http://openply-voice.localhost` is the read-only custom protocol (`src/voice_models.rs`) serving verified local voice models from `<data dir>/voices/`; `openply-maia:` / `http://openply-maia.localhost` serves verified local Maia models. |
| `frame-src 'none'` | Blocks nested `<iframe>` creation. |
| `object-src 'none'` | Blocks `<object>`, `<embed>`, and `<applet>` plugin sinks. |
| `base-uri 'self'` | Prevents `<base href>` hijacking of relative URLs. |
| `form-action 'none'` | Blocks native HTML `<form>` submissions (all forms are handled in JS). |

`app.security.headers` sends `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: credentialless` so the webview is cross-origin isolated and exposes
`SharedArrayBuffer` to `onnxruntime-web`'s multi-threaded SIMD WebAssembly runtime.

Before tagging a public release, run `bash tools/release/preflight.sh` from the repository root to
verify version parity (`Cargo.toml`, `tauri.conf.json`, `ui/package.json`, `CHANGELOG.md`),
workspace crate license/repository inheritance, bundle icons, `LICENSE` / `THIRD_PARTY_NOTICES.md`,
`tools/release/test-release-assets.sh`, and a clean git working tree.

## Tests

`cargo test -p openply-app` runs the command surface against a temp archive, the worker against a
scripted runner (no engine), the deep-link parser, the settings store and the bundle shape (the key
sets are compared with `../ui/src/data/types.ts`).

The import and sync paths call `openply-import`; the shell's own unit tests exercise the store path
directly through `Backend::store_parsed`.

### Release channel and Windows upgrade checklist

The updater defaults to stable releases. **Settings → Updates → Include pre-releases** saves
`updater.channel` as `prerelease` or `stable`. Both channels select the highest eligible
published version. A final version takes precedence over its release candidates.

The pinned Tauri CLI 2.13.1 uses tauri-bundler 2.11.1. Its
[WiX version conversion](https://docs.rs/crate/tauri-bundler/2.11.1/source/src/bundle/windows/msi/mod.rs#339)
maps `0.2.0-1` to `0.2.0.1` and leaves `0.2.0` unchanged. Windows Installer compares only
the first three fields, so these versions compare equal. The default
[WiX template](https://docs.rs/crate/tauri-bundler/2.11.1/source/src/bundle/windows/msi/main.wxs)
uses `MajorUpgrade` with `AllowDowngrades="yes"` under our current configuration.
Recheck the generated packages when upgrading the CLI or changing the Windows bundle settings.

Before publishing a final Windows build, test the actual signed MSI upgrade on a clean Windows VM.

1. Install the preceding candidate (for example `0.2.0-1`), launch it, and save a test game and settings.
2. Inspect both MSI Property tables for ProductVersion, ProductCode and UpgradeCode. Confirm the version
   mapping above, distinct ProductCodes, and a shared UpgradeCode.
3. Run the final MSI (for example `0.2.0`) with verbose logging. Verify that only one OpenPly
   installation remains, the app reports the final version, and the archive and settings survive.
4. If the upgrade is refused or installs side by side, fix the MSI upgrade rules and repeat before release.
