# Ply Link: the contract between OpenPly and browser extensions

Ply Link connects a browser extension to OpenPly. It is a native-messaging host, `openply_link`,
registered per browser for Firefox, Chrome, Edge, Brave and Chromium, only when the user asks
(section 6). Its clients are:

* **OpenPly's own extension** ([`extension/`](../../extension/README.md)). It uses `hello`,
  `game.status`, `archive.add` and `app.open`, for finished games only.
* **OpenSkak**, optional. Version 1.0.0 already speaks protocol 1 against its Node engine host
  (`openskak_desktop`); the v2 methods extend that. Names that start with `openskak`, such as the
  envelope schema `openskak.games.v1`, stay readable. Anything new gets a neutral name.

This folder is the **cross-repo source of truth**. Neither repository imports the other: OpenSkak
vendors a pinned copy of this folder under `bridge/openply-link/` (with `VERSION` and a `sha256`
lock) and runs the same fixtures from TypeScript. The Rust side lives in `crates/openply-link`
and replays the same fixtures (`cargo test -p openply-link`).

```
spec/link/
  VERSION                     contract + protocol version this folder describes
  README.md                   this document
  schemas/types/*.schema.json shared types (engine profile, PlyEval, game envelope, error)
  schemas/requests/*.json     one per method an extension may send
  schemas/responses/*.json    one per frame the host may send
  transcripts/*.json          golden request → response replays
```

## 1. Transport

* Native messaging (Firefox and Chromium use the same framing): 4-byte **little-endian** length,
  then that many bytes of UTF-8 JSON. Both directions.
* Nothing but frames is ever written to stdout. The host logs to a file under the OS data
  directory; diagnostics never enter the stream.
* The extension opens the connection and sends `hello` first.
* Every request carries `requestId` (`id` is an accepted v1 alias): 1–128 characters of
  `[A-Za-z0-9._:-]`. Every response echoes it.
* Frame limits: 64 MiB inbound (the host refuses more and then closes, because a lost frame
  boundary cannot be resynchronised), 1 MiB outbound (the browsers' own cap for host → extension).
  `archive.push` is additionally capped at 200 games per message; `archive.has` at 500 ids.
* A frame that is not valid JSON is answered with `malformed_message` and the connection keeps
  serving. A frame whose declared length exceeds the cap is answered with `malformed_frame` and
  the host exits.
* An answer that would exceed the 1 MiB outbound cap is never sent half-way or dropped silently:
  the host sends `error {code:"too_large"}` with the same `requestId` instead. Error messages that
  echo request text (an unknown `type` or field name, for example) quote at most 64 characters.

## 2. Versioning

`hello {protocolVersion}` is the extension's version. The host answers with
`min(peer, 2)` and states it in `hello.protocolVersion`. So:

| peer asks | host answers | behaves as |
| --- | --- | --- |
| 1 | 1 | v1 only — OpenSkak 1.0.0 works unchanged |
| 2 | 2 | v1 + capability-gated v2 |
| > 2 | 2 | v2 (the host ignores methods it does not know) |
| 0 | error `protocol_mismatch` | — |

**When to bump `protocolVersion`** (these rules are the contract, not a suggestion):

* **Bump to 3** for anything a correct v2 client would get *wrong* by not knowing about it:
  removing or renaming a field, changing a value's meaning or units, tightening a limit, changing
  an error code's meaning, or making a previously optional field required.
* **Do not bump** for purely additive changes a v2 client can ignore: a new method gated by a new
  capability, a new optional request field, a new optional response field, a new error code for a
  new method. Add the capability name to `CAPABILITIES` and to `hello.capabilities`.
* `hello.capabilities` lists what the *host* implements; the extension gates its calls on it.
  A v1 `hello` carries no capability list at all.
* Bump `VERSION`'s `contract:` number whenever this folder changes in a way OpenSkak must
  re-vendor (schemas, transcripts, this document). The host's own build version
  (`hostVersion`/`version` in `hello`) is unrelated and moves freely.
* Additive changes still update the schemas and, ideally, a transcript — the fixtures are the
  contract test on both sides.

## 3. v1 methods (OpenSkak 1.0.0, unchanged)

| Request | Answer |
| --- | --- |
| `hello {protocolVersion:1, client?, clientVersion?}` | flat `hello` frame (see `schemas/responses/hello.schema.json`) |
| `ping {requestId?}` | `result` frame with `{type:"pong", protocolVersion, at}`, or a bare `pong` frame when there is no id |
| `analyze {requestId, fen, multipv, depth?/nodes?/movetime?, profile}` | zero or more `update` frames, then exactly one `done` |
| `cancelAnalysis` / `cancel {requestId?/jobId?}` | nothing (the stream ends with `done{cancelled:true}`), or `result {status:"already_completed"}`, or `unknown_request` |
| `analyzeGame`, `job` | `unsupported_message` — v1 never implemented them and the host keeps that answer |

v1 rules carried over verbatim:

* The handshake is permissive about extra fields (v1's host never policed it), so a client that
  adds a field keeps its connection. Every other message is strict: an unknown field is
  `invalid_request`, and a spawn-directive field is `forbidden_override` everywhere.
* `analyze` before `hello` → `handshake_required`.
* The request's `profile` must equal a configured stamp **exactly** (`id`, `version`,
  `weightsHash`, `backend`, `threads`, `hashMb`, `skillLimit`, `epCurveVersion`,
  `protocolVersion`). A different id is `unknown_profile`; a different value is `stamp_mismatch`.
* No spawn directive may appear in a request: any of `executable`, `exec`, `executablePath`,
  `command`, `cmd`, `exe`, `path`, `enginePath`, `engine_path`, `program`, `bin`, `args`, `argv`,
  `options`, `uciOptions`, `uci_options`, `env`, `cwd`, `shell`, `spawn`, `weights`,
  `weightsFile`, `weightsPath`, `library`, `dll` → `forbidden_override`, before any process is
  touched. Engines come from the user's local configuration only.
* Unknown request fields → `invalid_request`. `multipv` must be 1–5, `depth` 1–64, `nodes` up to
  1e12, `movetime` up to 600 000 ms, and at least one of the three must be present.
* At most 64 analyses in flight → `refused`; a running id cannot be reused → `duplicate_request`.
  Of those, at most two run an engine process at a time; the rest wait their turn (a `cancel`
  while waiting ends the stream with `done{cancelled:true}` without starting an engine).
* `cancel` sends the engine `stop`: a running search ends promptly with `done{cancelled:true}`
  and no `update` for the cancelled search.
* Engine failures are reported as `engine_error` with a message that names no local path; the
  details are in the host log.
* One unreadable `update` must fail its stream in the extension's parser; the host never sends a
  half-formed frame.

## 4. v2 methods (capability-gated)

All v2 answers use the v1 envelope: `{type:"result", requestId, payload:{type:"…"}}`. That is
what OpenSkak's existing request/response client already resolves.

| Capability | Request | Answer payload |
| --- | --- | --- |
| `engine` | v1 `analyze` / `cancel` | v1 `update`/`done` |
| `archive.push` | `archive.push {envelope}` | `archive.ack {results:[{gameId, status, error?}]}`, status ∈ `inserted\|duplicate\|updated\|failed` |
| `archive.add` | `archive.add {games:[{pgn} \| {headers, moves, clocksMs?}]}` | the same `archive.ack` |
| `archive.query` | `archive.has {gameIds}` (alias `archive.query`) | `archive.has.result {games:[{gameId, present, analysedDepth?, profile?}]}` |
| `analysis.fetch` | `analysis.get {gameId}` (alias `analysis.fetch`) | `analysis.result {gameId, present, profile?, depth?, complete?, evals?}` |
| `insights.summary` | `insights.summary {limit?}` | `insights.summary.result {generatedAt, counts, insights, record?}` |
| `game.status` | `game.status {gameIds}` | `game.status.result {games:[{gameId, state, analysedDepth?, complete?, active?}]}` |
| `app.open` | `app.open {route}` | `app.ack {opened:true, route}` |
| `live.sealed` | `live.begin` / `live.ply` / `live.end` / `live.abandon` | `live.ack` (see below) |

v2 invariants:

* **Pushes are idempotent.** The dedupe key is the game id: `chesscom:<id>` or `lichess:<id>` from
  a `[Link]`/`Site` header, else `pgn:<96-bit content hash>` over normalised players, date, result,
  start FEN and the SAN sequence (OpenSkak `src/core/ids.ts`; OpenPly re-implements it in
  `openply_core::ids`). A push of a game already stored answers `duplicate` (or `updated` when
  missing fields were filled in) and never creates a second row.
* **Batching.** One `archive.push` carries at most 200 games. The host stores what it can and
  reports one result per entry, in order; an unreadable entry is `failed` with an `error` string
  and does not abort the rest.
* **`archive.add` is for games the user chose to send** (contract 5). An entry is a complete PGN, or
  PGN headers with UCI moves, so the client needs no chess library. The host replays the moves and
  answers `failed` for a game without a final result, with an illegal move, or without a Chess.com or
  Lichess game address in `Link` or `Site`. Because the user asked for it, it also brings back a game
  they had deleted from the archive; `archive.push` skips such a game. Same 200-game limit and
  idempotence as `archive.push`.
* **No unasked data.** `analysis.get` answers for exactly the id it was given. The host never
  returns PGN, evals or insights for games the extension did not ask about by id.
* **Insights come from OpenPly's insights engine** (see below). The five original claim fields
  are unchanged; everything else in the answer is optional and additive.
* **A host without a capability does not answer its method.** A client checks `hello.capabilities`
  before calling, and falls back (or hides the feature) when the name is missing; the host answers
  an unknown method with `unsupported_message`.

### insights.summary

`counts.games` and `counts.analysed` cover the whole archive; `counts.insights` is how many claims
qualified before `limit` (1–10, default 10) was applied. Claims are ordered:

1. OpenPly's **"work on next"** items, by `focusRank` (at most three; they may be `emerging`);
2. other **established** claims (n ≥ 20, Benjamini-Hochberg screened), by `ratingPoints`.

Resolved and stale claims, neutral observations, and claims with no counterpart among the eight
wire `dimension`s (colour/speed/hour splits, rating trends) stay in the app. The mapping:

| OpenPly claim id | `dimension` |
| --- | --- |
| `openings:*`, `phases:accuracy:opening` | `opening` |
| `phases:accuracy:middlegame`, `errors:rushed:*`, `trends:accuracy:*` | `calculation` |
| `phases:accuracy:endgame`, `errors:cause:endgame_technique` | `endgame` |
| other `errors:cause:*`, `trends:blunders:*` | `tactics` |
| `errors:pressure:*`, `time:*` | `time_pressure` |
| `conversion:winning:*` | `conversion` |
| `conversion:losing:*` | `recovery` |

`kind` is `trend` for `trends:*` claims, else `strength` or `weakness`. `text` is the claim's
plain-English body (numbers and sample size included). `gameIds` lists the most telling games
first and is capped at 50; `gameCount` is the full number. Additive fields (contract 2): `title`,
`action`, `status` (`established`/`emerging`), `focusRank`, `ratingPoints`, `gameCount`, and the
top-level `record {wins, draws, losses, accuracy?, recentAccuracy?, previousAccuracy?}` — the
archive owner's results, absent when no game can be attributed to them.

The host computes the report with the accuracy method chosen in the app and reuses it for up to
ten minutes while the archive's game and analysis counts do not change.

### game.status

Where each named game stands, for the badges the extension shows beside a game:

| `state` | Meaning |
| --- | --- |
| `not_archived` | OpenPly does not hold the game |
| `archived` | stored, no analysis and none pending |
| `queued` | waiting (`active:false`) or being analysed (`active:true`); `analysedDepth` is set when an earlier pass is already stored |
| `review_ready` | a stored analysis can be opened; `complete` says whether it reached its target depth |

Same id rules and 500-id cap as `archive.has`, one entry per id in request order. `queued` comes
from two places: the app's analysis queue, which the app publishes into the shared archive on every
change (setting `link.analysis_queue`, `{updatedAt, active[], queued[]}`; ignored once two hours
stale, cleared when the app starts), and reviews the host itself queued after `live.end`. A host
without `game.status` still answers `archive.has`, from which a client can tell `archived` from
`review_ready` but never `queued`.

The fair-play rule is unchanged: a game in progress has no game id on the host side (the sealed
store is keyed by `liveId`), and the extension never asks about one. After `live.end`, the game
reads as `queued` until its review is stored.

### live.sealed — the fair-play contract

During-game analysis is opt-in in OpenPly's settings (off by default).

* `live.begin {liveId, initialFen?}` → `{type:"live.ack", liveId, accepted:true}`.
* `live.ply {liveId, ply, san, uci?, clockMs?}` → **the same** `{type:"live.ack", liveId,
  accepted:true}` for every position. `ply` is 1-based. When `uci` is absent the host replays
  `san` from the live game's start position. A move that is not legal in the live game's
  position — an illegal SAN, or a `uci` that does not apply — is refused with `invalid_request`
  and the live game does not advance; `accepted` is never `false`.
* `live.end {liveId, gameId, result}` → `{type:"live.ack", liveId, gameId, queued:true}`. The
  finished game must already be in the archive (send it with `archive.push` first) and a review
  engine must be configured; otherwise the answer is `unknown_game` or `refused`, the live entry
  is **kept**, and the extension may push the game and send `live.end` again. `queued:true` is
  only sent once the review really is queued. Nothing about the game's content is returned.
* `live.abandon {liveId}` → the same ack as `begin`; the entry is dropped, never revealed.

**Current host behaviour.** The sealed store records the moves and queues positions for
background analysis, but this host does not yet run a background worker: no analysis happens
while the game is live, and the review after `live.end` analyses the whole game from scratch.
The contract (acks only, analysis readable only after `live.end`) is unaffected; a later host
may start analysing during the game without any wire change.

Enforced in OpenPly's Rust core: the only way to read a live game's analysis is `live.end`, which
consumes the entry. Before that, no score, best move, arrow, class, sound or position-dependent
progress figure exists on the wire. `crates/openply-link/tests/contract.rs` pins the acks as
byte-identical for different positions and asserts they carry no eval-like field.

If the feature is off, every `live.*` — `begin`, `ply`, `end` and `abandon` — answers
`disabled`: one code, no leak of whether a live game exists. The host re-reads the setting on
every `live.*` message (and every few seconds while a live game is tracked), so a change in the
app applies to a running connection; switching it off drops every live game unrevealed.

While the feature is on, the host analyses each live position in the background at the deepest
default pass and keeps the results sealed; `live.end` hands them to the review it queues as seed
evaluations, so the review only searches what the live analysis has not covered.

## 5. PlyEval mapping (`analysis.get`)

`schemas/types/ply-eval.schema.json` is OpenSkak's stored `PlyEval`. OpenPly stores richer,
1-based `PlyAnalysis`; the wire conversion is deliberate and documented:

| Wire | From |
| --- | --- |
| `ply` | OpenPly ply − 1 (**zero-based on the wire**, 1-based in storage) |
| `fenBefore` / `fenAfter` | the game's start FEN / previous move's FEN / this move's FEN |
| `cpBefore` / `cpAfter` | `Score::Cp`; a mate score becomes ±10000 (OpenSkak's `MATE_SCORE_CP`) |
| `multipv` | one line — OpenPly stores the best line only — with `mate` set when the score was a mate |
| `best` | `best_uci`, else the played move |
| `grade` | OpenPly `MoveClass` id; `Forced` is sent as `best` with `forced:true` (OpenSkak has no forced grade) |
| `motifsBefore` / `motifsAfter` | the same list: OpenPly records motifs once per ply |
| `depth` | the analysis's guaranteed depth (lowest across positions) |
| `nodes`, `thinkRatio`, `excessEp` | omitted when unknown; `nodes` is not stored per ply |

## 6. Browser host registration

The host is registered per browser, on explicit user action only: OpenPly's settings (Settings →
Ply Link) show each browser with its own Install, Repair and Remove buttons, and the `openply-link`
command line does the same with `--browser`. Nothing is registered at install time or when the app
starts, and removing one browser's registration never touches another's.

| Browser id | Browser | Manifest dialect |
| --- | --- | --- |
| `firefox` | Firefox | Firefox |
| `chrome` | Google Chrome | Chromium |
| `edge` | Microsoft Edge | Chromium |
| `brave` | Brave | Chromium |
| `chromium` | Chromium | Chromium |

Other Chromium forks (Vivaldi, Opera, …) are not registered separately. Flatpak and Snap browser
builds keep their profiles inside a sandbox and are not covered either.

### Manifests

Canonical host name: **`openply_link`** (see the legacy name below). Both dialects share
`{name, description, path, type:"stdio"}`. They differ only in the allowlist, which names OpenPly's
own extension and at most one second client:

```json
{ "name": "openply_link", "description": "OpenPly Ply Link native-messaging host",
  "path": "/opt/OpenPly/openply", "type": "stdio",
  "allowed_extensions": ["openply-link@experiencesxp.github.io", "openskak@experiencesxp.github.io"] }
```

```json
{ "name": "openply_link", "description": "OpenPly Ply Link native-messaging host",
  "path": "/opt/OpenPly/openply", "type": "stdio",
  "allowed_origins": ["chrome-extension://bgoidknfdhghjoalddjpgemgnloibjde/"] }
```

* **`path`** is absolute. It is the desktop app itself, which serves the host instead of opening a
  window when a browser starts it (recognised by the arguments browsers pass), or a separate
  `openply-link` binary when one lies next to the app. For an AppImage it is the image file.
* **Firefox** uses `allowed_extensions`: the Gecko ids of OpenPly's extension and of OpenSkak.
* **Chromium** uses `allowed_origins`: `PINNED_CHROMIUM_EXTENSION_ID` in
  `crates/openply-link/src/manifest.rs`, which follows from the public `key` in
  `extension/manifest.json`, and optionally one more id, entered in settings (or
  `--extension-id`). OpenSkak has no published Chromium id, so its users enter theirs there.
  A manifest never carries both keys. An id is exactly 32 characters from `a` to `p`; wildcards,
  typed `chrome-extension://` prefixes, upper-case and hex ids are refused before anything is written.
* A registration from before contract 5 allows OpenSkak only. It reads as `extension_missing`, and
  Repair adds OpenPly's extension while keeping the old one.

### Locations

Per user, no admin rights, no system paths. `<name>` is `openply_link` (or `openskak_desktop`).

| Browser | Windows registry key (default value = manifest path) | macOS | Linux |
| --- | --- | --- | --- |
| Firefox | `HKCU\Software\Mozilla\NativeMessagingHosts\<name>` | `~/Library/Application Support/Mozilla/NativeMessagingHosts/<name>.json` | `~/.mozilla/native-messaging-hosts/<name>.json` |
| Chrome | `HKCU\Software\Google\Chrome\NativeMessagingHosts\<name>` | `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/<name>.json` | `$XDG_CONFIG_HOME/google-chrome/NativeMessagingHosts/<name>.json` |
| Edge | `HKCU\Software\Microsoft\Edge\NativeMessagingHosts\<name>` | `~/Library/Application Support/Microsoft Edge/NativeMessagingHosts/<name>.json` | `$XDG_CONFIG_HOME/microsoft-edge/NativeMessagingHosts/<name>.json` |
| Brave | `HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\<name>` | `~/Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts/<name>.json` | `$XDG_CONFIG_HOME/BraveSoftware/Brave-Browser/NativeMessagingHosts/<name>.json` |
| Chromium | `HKCU\Software\Chromium\NativeMessagingHosts\<name>` | `~/Library/Application Support/Chromium/NativeMessagingHosts/<name>.json` | `$XDG_CONFIG_HOME/chromium/NativeMessagingHosts/<name>.json` |

`$XDG_CONFIG_HOME` defaults to `~/.config`. On Windows the manifest files live in OpenPly's data
directory: `native-messaging\<name>.json` for Firefox (unchanged from earlier releases) and
`native-messaging\<browser id>\<name>.json` for the Chromium browsers, one file per browser.

### Status

Settings reads every registration back from disk and shows one badge per browser:

| Badge | Meaning |
| --- | --- |
| Installed | the manifest parses, names this host, allows OpenPly's extension and nothing unknown, points at a program that exists and, on Windows, is the file the registry key points at |
| Needs repair | a manifest is there but fails one of those checks (the reason is shown); Repair rewrites it |
| Not installed | the browser has a profile for this user but no registration |
| Browser not found | no profile was found (Firefox `profiles.ini`, a Chromium browser's `Local State`); installing is still allowed, for portable setups |

**Connection check.** Settings (`check_link_host {browser}`) and `openply-link --check` start the
registered program with the arguments that browser would pass, send `hello`, and report
`{ok, code, detail}`. It cannot see whether the extension is installed in the browser. The codes are
stable. A status uses `unreadable` to `registry` as its `problem`:

| Code | Meaning |
| --- | --- |
| `ok` | the host answered and can open the archive |
| `not_installed` | no registration (check only) |
| `unreadable` | the manifest is not valid |
| `other_host` | it names another host |
| `extension_missing` | it does not allow OpenPly's extension |
| `extension_unknown` | its allowlist holds something that is not an extension id we accept |
| `program_missing` | the program it points at is gone |
| `registry` | the Windows registry key is missing or points elsewhere |
| `start_failed` | the system refused to start the program (`detail` says why) |
| `no_answer` | it started but did not answer in time |
| `bad_answer` | it answered with something that is not a Ply Link `hello` |
| `archive_unavailable` | the host runs but cannot open the archive |

The desktop shell's `link_host_status` / `install_link_host {browser?, extension_id?}` /
`uninstall_link_host {browser?}` all answer with the same report: the Firefox registration in the
original four top-level fields (`installed`, `host`, `manifest_path`, `registry_key`), plus
`browsers[]` (`browser`, `label`, `format`, `detected`, `installed`, `manifest_path`,
`registry_key`, `extension_id`, `problem`) and `pinned_chromium_extension_id`. Omitting `browser`
keeps the original Firefox-only meaning.

### Command line

```
openply-link --install   [--browser <id>] [--extension-id <id>] [--legacy]
openply-link --uninstall [--browser <id>] [--legacy]
openply-link --print-manifest [--browser <id>] [--extension-id <id>] [--legacy]
openply-link --status [--legacy]
openply-link --check [--browser <id>]
```

`--browser` defaults to `firefox`. Install and uninstall are idempotent: repeating either leaves
the same files and keys. `--print-manifest` prints the JSON the installer would write, so a user
can inspect or install it by hand.

**Legacy name.** OpenSkak 1.0.0 connects to the application id `openskak_desktop`
(`DEFAULT_APPLICATION` in `src/services/desktop-analyzer.ts`). OpenPly's proposal, implemented as
`openply-link --install --legacy`, is to offer that name as a **separate opt-in** ("use OpenPly as
OpenSkak's desktop host"): registering `openskak_desktop` replaces the user's existing Node host
registration, so it must never be part of a normal install or done silently. It allows OpenSkak
only and needs `--extension-id` on a Chromium browser. With it, an unmodified OpenSkak 1.0.0 user
gets OpenPly's engines and archive without touching the extension.
The host answers the v1 protocol identically either way, so the only difference is the registry
name. Settings registers `openply_link` only; the legacy name stays a command-line choice
(`--legacy`, which combines with any `--browser`).

## 7. Local configuration (OpenPly side)

`<data dir>/engines.json`, in OpenSkak's desktop `config.json` shape, so an existing profile list
works verbatim:

```json
{
  "profiles": [
    {
      "id": "stockfish-17",
      "version": "17",
      "weightsHash": "nnue-default",
      "threads": 4,
      "hashMb": 512,
      "epCurveVersion": "lichess-win-percent-v1",
      "protocolVersion": 1,
      "skillLimit": null,
      "executable": "C:\\Chess\\stockfish\\stockfish-windows-x86-64-universal.exe",
      "args": [],
      "options": { "Ponder": false },
      "maxDepth": 40
    }
  ]
}
```

`protocolVersion` in a profile is the host protocol the profile is stamped for; it must be `1`.
`executable` must be absolute and exist; `args` are simple printable strings; option values are
scalars. Problems are reported per profile in `hello.configErrors` and that profile is excluded.
`configErrors` name files by their file name only (`engines.json`, `stockfish.exe`), never by
their full local path; the full path is in the host log.

**`args` are accepted but not used.** OpenPly starts engines without command-line arguments and
configures them through UCI `options`. A non-empty `args` list is validated (so an existing
OpenSkak config still loads) and logged as ignored.

Data directory (`org.OpenPly.OpenPly`): archive `openply.sqlite` (WAL, shared with the GUI),
`engines.json`, `logs/openply-link.log` (and its older `.1.log` and `.2.log`), and, on Windows, the generated native-messaging manifests.

Settings read by the host from the archive: `link.sealed_live` (bool, default false),
`engine.profile_id` (the default profile for queued reviews), `accuracy_method` (the app's
accuracy formula, for insights) and `link.analysis_queue` (written by the app, see
`game.status`).

## 8. Compact summary of the golden transcripts

| File | Covers |
| --- | --- |
| `v1-session.json` | handshake, ping, one streamed analysis, cancel-after-done, `forbidden_override`, unsupported `analyzeGame` |
| `v2-session.json` | handshake with capabilities, push + ack, archive.has, game.status (three states), analysis.get with evals, insights.summary with a focus item and record, app.open |
| `v2-live.json` | begin, two plies, end, game.status reads `queued`, then a ply after the game ended (refused) |
| `errors.json` | handshake_required, protocol_mismatch, v2-on-v1, unknown_profile, stamp_mismatch, invalid FEN, unknown field, unknown type |
| `unconfigured-host.json` | honest hello with a config error, then unknown_profile and disabled |

Both placeholders used by the fixtures are documented at the top of
`crates/openply-link/tests/transcripts.rs`: `"<version>"` matches any string and `"<clock>"`
matches any integer, so host build numbers and wall-clock fields do not make the fixtures brittle.

## 9. Cancellation (resolved)

Earlier hosts could not interrupt a search already inside the engine and reported
`done{cancelled:true}` only once it returned. The host now sends the engine `stop` as soon as
`cancel` arrives (`openply_engine::EngineHandle::stop`), so the stream ends promptly. Nothing in
the contract changed; `crates/openply-link/tests/live_backend.rs` pins the behaviour with an
engine that never finishes on its own.
