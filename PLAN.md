# OpenPly ⇄ OpenSkak — bridge and orchestration plan

> **Historical design document.** This is the original planning record, kept for context. It is not
> maintained; the code, `README.md` and `docs/` describe how OpenPly works today.

Status: written 2026-11-23 as a **draft for review**; much of it has since been built (the Rust
workspace, the Tauri desktop app, `openply-link` and the `openply://` deep links). Where this plan
and the code or `docs/` disagree, the code and `docs/` win. The product vision is in
[IDEA.md](IDEA.md); this plan covers the architecture, the bridge and how the work is split.

## 0. Direction (revision 2, from the maintainer's review)

- **OpenPly is the product.** Most features live there, including the most advanced review. Analysis
  runs in OpenPly whenever it is reachable, because a separate desktop process is outside the
  browser and lowers ban risk. OpenPly stands completely alone and works better with OpenSkak.
- **OpenSkak becomes the live bridge plus a smaller standalone version** for people without OpenPly.
  Scouting is where it excels.
- **No sidebar.** OpenSkak integrates natively into chess.com's own pages. Every sidebar feature is
  either moved to an in-page placement or moved to OpenPly.
- **Premium popups:** an option removes chess.com's premium upsells and sends the user to the
  review destination instead: OpenPly if installed, otherwise OpenSkak, or OpenSkak when the user
  prefers it in options.
- **During-game background analysis** (optional, off by default): it analyses while the game is
  played so the post-game review is deeper and instant. It runs in OpenPly, and its results stay
  sealed until the game has ended. R5 quotes the fair-play rules on this verbatim.
- **Review UI:** clean, strong visual parity with chess.com's Game Review, more advanced, and it
  absorbs everything Chessigma has that chess.com lacks. The coach comment is never at the bottom.
  Portrait and landscape are both native layouts.
- Research wave 1 (R1–R7 in `research/`) grounds the classification taxonomy, time control,
  review components, layouts and integration surfaces before any UI is designed.

## 1. Roles

> **Historical note:** This section describes OpenSkak as the browser extension. On `main`, OpenPly
> ships its own first-party browser extension (`extension/`) for Firefox and Chromium while keeping
> OpenSkak working as an optional client.

| | OpenSkak | OpenPly |
| --- | --- | --- |
| What | Firefox extension: live bridge plus a light standalone | Desktop app: the full product |
| Where it lives | Inside chess.com's own pages (no sidebar) | On your machine, across every platform and your whole history |
| Strength | Native in-page scouting, review entry points, premium-popup redirect, game capture | Archive of record, the full review, all deep/GPU/overnight/during-game analysis, player intelligence |
| Engine | Bundled Stockfish WASM, used **only** when OpenPly is absent | Native UCI pool (Stockfish, LC0/GPU), batch queue, sealed during-game analysis |
| Storage | IndexedDB: a full archive alone, a recent cache when linked | SQLite (WAL): **owns the archive** when both are installed |
| Works alone | Yes, as a smaller version (light review, scouting, archive) | Yes: imports chess.com/Lichess/PGN by itself |

Rule for both: **the bridge is an upgrade, never a dependency.** Each repo builds, tests and ships
without the other. Nothing either app does requires the other one to be present.

## 2. Stack decision for OpenPly

**Pick: Tauri 2. The Rust workspace holds all logic; the TypeScript UI uses chessground.**

Considered: GPUI (+ gpui-component), Iced, Tauri.

- Neither GPUI nor Iced has a chess board, so either one means building and maintaining a board
  widget (drag, premoves, arrows, animation, themes) from scratch. Chessground is Lichess's board,
  already integrated and hardened in OpenSkak (the measured-resize fixes and piece-position
  checks).
- With one board and one theme vocabulary, the "obvious bridge" is also visual: a game opened from
  the extension looks like the same product in the app.
- OpenSkak's UI-side modules (review formatting, charts, metrics) can be ported almost unchanged.
- Cost: a WebView2 runtime (already present on Windows 11) and two languages. Acceptable.
- Hedge: the Rust core is UI-agnostic (§4). A GPUI or Iced frontend could replace the webview later
  without touching the core, the bridge or the data.

## 3. The bridge — three channels, increasing coupling

### 3.1 `openply://` deep links (the visible bridge)

The extension's buttons open the desktop app at a route. The app is single-instance (Tauri
deep-link + single-instance plugins), so a link focuses the running window.

| Route | Opens |
| --- | --- |
| `openply://game/{gameId}` | The game in OpenPly's review. It is imported first if it was pushed but not yet opened |
| `openply://player/{platform}/{username}` | Player / opponent profile (prep) |
| `openply://insights` | Your insights dashboard |
| `openply://import?source={chesscom\|lichess}&user={name}` | Import dialog, pre-filled, **user confirms** |

All parameters are untrusted. Routes only navigate or pre-fill; none of them writes data or starts
work without a click in the app. The extension shows these buttons only when the link (3.2) reports
the app as installed, so users without OpenPly never see dead buttons. Firefox asks once per
scheme ("open with OpenPly?"); that prompt is the browser's job and is documented, not worked
around.

### 3.2 Native messaging: the **Ply Link** protocol v2 (the data bridge)

OpenSkak already has a desktop bridge: native host `openskak_desktop` with protocol v1 (4-byte
framed JSON, `hello`/`ping`/`analyze`/`update`/`done`/`cancelAnalysis`, strict profile stamps,
no spawn directives from the extension). OpenPly takes that over instead of inventing a second
one.

- OpenPly ships a small binary **`openply-link`**, registered as native host `openply_link` for
  extension id `openskak@experiencesxp.github.io` only (HKCU, no admin rights, opt-in in the app's
  settings rather than at install time). *(Historical: on `main`, the host allows OpenPly's
  first-party Firefox and Chromium extension IDs as well as OpenSkak as an optional client, and an
  installed app serves the host itself without a second binary.)*
- `openply-link` links the same `openply-core` crate as the app. It works **whether or not the GUI is
  running**: it opens the SQLite archive directly (WAL handles the concurrent writer), runs engines
  from the app's configured profiles, and tells the GUI about new data over a local named pipe if
  it is open.
- **Version negotiation:** the extension says `hello {protocolVersion: 2, capabilities: [...]}`.
  The host answers with the highest version both support. A v1-only extension still gets a working
  v1 engine host, so OpenSkak 1.0.0 works against OpenPly with no changes.
  (Today the extension requires exact version equality. That check becomes "accept 1 or 2" in the
  OpenSkak client work.)

v2 = v1 unchanged + capability-gated messages:

| Capability | Messages | Purpose |
| --- | --- | --- |
| `engine` | v1 `analyze`/`update`/`done`/`cancel` | Native/GPU engine for in-extension review (exists) |
| `archive.push` | `archive.push {envelope: openskak.games.v1}` → `archive.ack {results:[{gameId, status: inserted\|duplicate\|updated}]}` | Finished games flow to the archive of record |
| `archive.query` | `archive.has {gameIds}` → `{present, analysedDepth, profile}` | "Already in OpenPly, deeper analysis available" |
| `analysis.fetch` | `analysis.get {gameId}` → `PlyEval[]` + profile stamp | Extension shows the app's deeper evals, stamped with the profile so they are never mixed silently |
| `insights.summary` | `insights.summary {}` → top N claims with game ids, focus ranks and the owner's record | In-page surfaces on chess.com show "from OpenPly" insights and what to work on next |
| `app.open` | `app.open {route}` | Opens a deep link without the browser's protocol prompt |
| `game.status` | `game.status {gameIds}` → `{state: not_archived\|archived\|queued\|review_ready}` | Per-game badges: "Already in OpenPly", "Analysis queued", "Review ready" |
| `live.sealed` | `live.begin {liveId, initialFen}` → `live.ply {liveId, ply, san, clockMs}`* → `live.end {liveId, gameId, result}` | During-game analysis (opt-in). The host replies with acks only, **never evals**; analysis is unsealed when `live.end` arrives, and only then is it attached to the finished game |

Invariants carried over from v1: the extension never names an executable, args or options;
profiles must match a configured stamp exactly; every message is validated, and one unreadable
update fails its stream rather than being dropped. New ones: pushes are idempotent (the dedupe key
is pinned in the spec, §3.4), `archive.push` is size-capped per frame and batched, and the link
never returns PGN/evals for games the extension did not ask about by id.

### 3.3 File interchange (the fallback that always works)

`openskak.games.v1` JSON + PGN export from OpenSkak can be imported into OpenPly, and OpenPly
exports the same envelope. No install, no permissions. Mostly for migration and support.

### 3.4 Shared contract, without shared code

- **Source of truth:** `openply/spec/link/` holds the protocol doc, JSON Schemas for every message
  and for `openskak.game(s).v1`, the game-id derivation (OpenSkak's `src/core/ids.ts` rules:
  server id from `[Link]`, else the 96-bit content hash over players/date/result/start FEN/SAN),
  and **golden fixtures**: request/response pairs, id-derivation cases, and `PlyEval[]` →
  grade/accuracy cases.
- **OpenSkak vendors a pinned copy** (`bridge/openply-link/`, with `VERSION` + `sha256` lock) and
  runs a contract test over the fixtures. OpenPly runs the same fixtures from Rust. Neither repo
  imports the other.
- **Grading parity:** OpenPly re-implements the expected-points grade and accuracy in Rust, and the
  shared fixtures pin it to OpenSkak's output. The same game shows the same grades in both apps,
  and a mismatch fails CI on either side.

### 3.5 What "obvious" looks like in each app

- **OpenSkak on chess.com (no sidebar):** a small native-styled link indicator in chess.com's own
  chrome (placement decided by R5), with `Get OpenPly` shown in settings only; never nag.
- **Premium popup replaced:** "Review this game in OpenPly" (or "in OpenSkak"). The destination
  setting is `auto` (OpenPly when linked) | `openply` | `openskak`.
- **During-game:** when enabled, a finished game's review opens already analysed. Nothing is shown
  while the game is running.
- **OpenSkak review page:** `Open in OpenPly`, and `Deeper analysis available (depth 28, LC0)`
  when `archive.query` says so.
- **OpenSkak settings:** "Send finished games to OpenPly" (on once linked), engine source picker
  `Bundled → OpenPly → OpenSkak desktop host`.
- **OpenPly:** "Browser extension" panel with link status, last pushes, enable/disable
  registration, and a per-game "Seen in OpenSkak" source badge.
- **Fallback chain in the extension:** `openply_link` → `openskak_desktop` (existing Node host) →
  bundled WASM, with the reason shown, as today.

## 4. OpenPly repository layout (proposed)

```
openply/
  Cargo.toml                 workspace
  crates/
    openply-core/            model, SQLite schema + migrations, dedupe, export/import envelope
    openply-import/          chess.com + Lichess public APIs, PGN; sync scheduler
    openply-engine/          UCI process pool, profile stamps, batch queue with checkpoints
    openply-analysis/        EP grading, accuracy, motifs, insights (deterministic)
    openply-link/            native-messaging host binary + registration (Win/Linux/macOS)
  apps/openply/              Tauri 2 shell + TS/chessground UI
  spec/link/                 Ply Link protocol, schemas, golden fixtures
  docs/                      IDEA.md (rewritten), architecture, decisions
```

License: **AGPL-3.0-or-later**, matching OpenSkak. Chessground (GPL-3.0) in the UI requires a
GPL-compatible licence anyway.

## 5. Milestones

| | Deliverable | Done when |
| --- | --- | --- |
| **M0 Contract** | `spec/link` v2 + fixtures; OpenPly workspace skeleton that builds; IDEA.md rewritten | `cargo test` runs fixtures green, Tauri window opens |
| **M1 Linked** | `openply-link` with `engine` + `archive.push` + `archive.query` + `app.open`; OpenSkak client with fallback chain and buttons; `openply://game` opens a game | A finished chess.com game lands in OpenPly's SQLite with no app window open, and the `Open in OpenPly` button shows it |
| **M2 Standalone app** | Importers, archive browser, review view (chessground), native batch analysis | 1,000 real games imported, deduped against extension pushes, pass-1 analysed |
| **M3 Intelligence** | Rust grading at parity, insights v0 (the IDEA.md questions), `insights.summary` in the sidebar | The same fixtures give the same grades in both apps; one established insight with its games listed |

## 6. Orchestration

I (orchestrator) own the frozen surface and every integration step. Children get file-disjoint
buckets and fixed output schemas.

**Model tiers:**
- **Frontend is `claude-work`** (fallback: `frontier-flex`). That covers every lane that designs or
  builds UI: OpenPly's review and app shell, and OpenSkak's in-page chess.com surfaces.
  `claude-work` runs one at a time, so the UI lanes are serialized and the non-UI lanes run beside
  them.
- `standard` for Rust/core/bridge implementers, `reason` for spec, security and review lanes.

**Design before code (frontend):**
1. Research R1–R7, verified by me, becomes `docs/review-spec.md`: the classification table,
   component list and layout rules.
2. A `claude-work` design lane builds clickable HTML prototypes of the review in landscape and
   portrait, against the chess.com visual language, with real game data.
3. You review those visually. Nothing gets implemented until the prototypes pass.
4. Implementation follows the approved prototypes. Every UI increment goes through a visual gate:
   screenshots at landscape, portrait and near-square sizes, checked for clipping, overlap,
   alignment and copy errors, plus comparison against the approved prototype.

**Wave 0 (me, serial):** rewrite IDEA.md from your idea → write `spec/link` + fixtures →
workspace skeleton with compiling **contract stubs** for every crate's public API → toolchain
install check (Rust, Tauri CLI, WebView2) → baseline commit *(needs your go for `git init` +
first commit in OpenPly)*.

**Wave 1 (parallel, file-disjoint):**

| Lane | Owns | Tier |
| --- | --- | --- |
| A core | `crates/openply-core` | standard |
| B import | `crates/openply-import` | standard |
| C engine | `crates/openply-engine` (ports the proven v1 host design: no shell, stamp checks, FIFO per engine, stop→kill) | standard |
| D link | `crates/openply-link` + Windows registration | standard |
| E extension | OpenSkak branch `feat/openply-link`: `src/services/openply-link.ts`, version negotiation in `desktop-analyzer.ts`, settings + sidebar chip + review button, `bridge/openply-link/` vendored spec | standard |
| F shell | `apps/openply`: Tauri shell, deep links, single instance, game list, board view | standard |
| R review | Read-only audit of spec ⇄ both implementations, security pass on link + deep links | reason |

Shared-resource rules in every brief: one cargo `target/` behind a mkdir spinlock; no `npm install`
by children (I install first); OpenSkak children run only their own vitest files + `tsc --noEmit`;
no GUI windows taking focus.

**Wave 2:** analysis/grading port + parity fixtures, batch queue, insights v0, and a cross-app E2E
smoke (headless Firefox with the production extension → `openply-link` → SQLite row asserted).

**Gates before anything is called done:** I re-run `cargo test` / `clippy -D warnings` /
`npm run check` on OpenSkak, the E2E smoke, and a manual-steps sheet for you (Firefox protocol
prompt, install flow, visual check). Commits per verified increment, only on branches, **no pushes
or PRs without asking each time.**

## 7. Open points for your review

1. Tauri + chessground over GPUI/Iced (§2). Is the hedge (UI-agnostic core) enough?
2. Spec lives in the OpenPly repo with OpenSkak vendoring a pinned copy, rather than a third
   `ply-link` repo. Fine?
3. When linked, OpenSkak keeps a **recent cache** (proposed: last 500 games + anything opened in the
   last 30 days) instead of a full mirror. Is that the right default, or keep the full archive?
4. `openply-link` registers only when you enable it in the app, not at install. OK?
5. AGPL-3.0 for OpenPly.
6. OpenSkak's desktop Node host: keep it as the standalone fallback (proposed), or retire it once
   OpenPly ships?
