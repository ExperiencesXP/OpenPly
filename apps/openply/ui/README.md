# OpenPly UI

The desktop frontend: TypeScript (strict), Vite, `@lichess-org/chessground` 10.5, `chess.js` 1.4. No UI
framework: each screen is a small class that renders into a stable DOM region.

Four screens behind a navigation rail (a bottom bar below 720 px): **Library**, **Review**, **Import**,
**Settings**. Inside the Tauri shell the data comes from `TauriSource` (one command per method); in a plain
browser it comes from `PreviewSource`, a deterministic in-memory backend built on three real analysed
fixtures, so every screen and state can be designed and tested without the desktop app.

```
npm install
npm run dev          # http://localhost:5173  (?games=5000 sizes the preview archive)
npm run typecheck
npm test             # vitest: logic, data layer, models
npm run build        # tsc --noEmit && vite build -> dist/
```

Desktop build (embeds `dist/`): `cd apps/openply/src-tauri && ../ui/node_modules/.bin/tauri build --debug --no-bundle`.
Set `OPENPLY_DATA_DIR` to point the app at a scratch archive.

## Layout

| Path | Role |
| --- | --- |
| `src/styles/tokens.css` | Design tokens (type, spacing, class and outcome colours, dark and light themes). Nothing else holds raw values. |
| `src/styles/shell.css` `library.css` `screens.css` | App frame, shared controls, modal; library list; import, settings, accounts, review pending states. |
| `src/data/types.ts` `appTypes.ts` | Wire types mirroring the Rust serde JSON (snake_case; events are camelCase). |
| `src/data/source.ts` `appTypes.ts#AppSource` | `ReviewSource` (reads, settings) and `AppSource` (library, import, accounts, queue, engine, Ply Link host, events). |
| `src/data/tauriSource.ts` | The desktop `AppSource`: `invoke` per method, `listen` for `analysis-progress` and `deep-link`. |
| `src/data/previewSource.ts` | Browser stand-in. Replays three analysis passes with shallower grades first; refuses the during-game toggle without the acknowledgement like the shell. Not product grading. |
| `src/logic/` | Pure, unit-tested logic: router, library filters/rows/virtual window, refinement, PGN counting, engine depths, layout, clocks, accuracy, insights. |
| `src/state/` | `Store` + `Controller` (review intents, live refinement), `LiveModel` (analysis events), `AccountsModel`. |
| `src/ui/shell.ts` | The frame: routes, deep links, shared models. |
| `src/ui/library.ts` `importView.ts` `settingsView.ts` `accounts.ts` `modal.ts` `pending.ts` | The screens and their parts. |
| `src/ui/reviewApp.ts` and friends | The review (summary, step-through, coach, board, charts, move list). |

## Behaviour worth knowing

- **Routes** live in the hash: `#/library`, `#/review/<game id>`, `#/import?source=&user=`, `#/settings?section=`.
  `deep-link` events map to them (`game/<id>` and `review/<id>` open the review, `import` and `open?pgn=` pre-fill
  Import and never start anything, `player/...` filters the library, `insights` opens the library).
- **Library** pages 100 rows at a time through `list_games` and renders only the visible window (fixed row height),
  so thousands of games stay fast. Ratings, colour, time control, opening, favourite and depth are filled lazily from
  `get_game` / `get_analysis` for the visible rows until `list_games` returns them (see "Backend gaps").
  Keyboard: one tab stop, arrows / Home / End / PageUp / PageDown move, `Enter` opens, `F` toggles the favourite.
- **Live analysis**: opening a game without an analysis queues it (`request_analysis`) and shows progress; the summary
  opens when the fast pass lands. Every later pass is re-read (`get_bundle`) and swapped in place: the class table,
  accuracy, graph and move list update, changed grades pulse once, and the top bar shows depth and progress with a
  stop button. Opening a game that only has the fast pass resumes the deeper passes.
- **Settings**: the during-game analysis toggle is off by default. Turning it on shows the warning text from
  `get_sealed_live_warning` verbatim and needs the checkbox and the button; only then is `set_settings` called with
  `acknowledged_warning: true`. Turning it off needs nothing.
- **Layout rule** (review, `logic/layout.ts`): rail when `(width - 320) >= 420 && height >= 480`, else stack, measured
  on the review's own container (the window minus the navigation). The board size is computed in JS, so coach text can
  never resize it; the eval bar always has the board's exact height.
- **Review tools** (`ui/reviewTools.ts`): one row, never wrapping. Compare, Threat and Play out are chips; every other
  tool goes in the **More** menu, and an open menu tool is promoted to the row until it is closed. New review features
  register in `reviewTools()` instead of adding chips. The coach card's footer holds only actions about the current move,
  and the top bar's secondary icons fold into a menu in the stack layout.
- **Review across games** (`logic/session.ts`): More → Review across games collects the owner's moves of one kind
  (blunders, mistakes and worse, misses) from the last 25 analysed games, optionally in this opening or time control,
  and a one-line session bar above the tool row steps through them across games (each stop is a `#/review/<id>?ply=`).
- **Colours**: green better, red threat, orange main idea / hover, blue only for the opponent's plan. No emoji; class
  icons are drawn SVG.
- **Saved positions** (bookmarks, notes, named branches) live in the archive (`list_review_bookmarks` /
  `save_review_bookmarks`, schema v5). `data/reviewBookmarks.ts` keeps a synchronous in-memory copy and writes the
  whole list back in order. On first start it merges any bookmarks left in localStorage into the archive and clears
  them from the webview. Without the commands (the browser preview, an older shell) it keeps using localStorage.
- **Read-aloud voices** (`src/tts/`, `ui/voice.ts`, `ui/voiceSettings.ts`): the coach is read by the system voice
  or by a neural voice model the user downloads once from Settings → Voice. Three engines, 16 downloads, all English:
  - Kokoro 82M: 28 voices; full precision (340 MB) or 8-bit (107 MB).
  - Kitten TTS 0.8: 8 voices; nano, micro and mini, 28 to 82 MB.
  - Ten Piper voices, 63 to 121 MB each.

  `tts/catalog.json` is generated by `tools/gen_voice_catalog.py` and pins every file's URL, size and sha256. It is
  also the shell's allow-list: `voice_models.rs` downloads only catalogue files from huggingface.co, discards a file
  whose hash differs, resumes partial files, and serves them to the webview on the `openply-voice` scheme. The browser
  preview fetches and checks the same files itself and keeps them in Cache Storage.

  Synthesis runs in a Web Worker (`tts/worker.ts`) on onnxruntime-web, whose WebAssembly ships with the app. The plain
  CPU build is the default; the 30 MB WebGPU-capable build loads only when a GPU adapter exists, because
  JavaScriptCore needs minutes to compile it. Multi-threaded when the page is cross-origin isolated: the shell sends
  COOP and `COEP: credentialless`, which WebView2 honours.

  Text becomes espeak-ng phonemes (`phonemizer`, WebAssembly). Each engine's tokenizer and inputs are in
  `tts/engines.ts`. Speech is synthesised sentence by sentence and queued on Web Audio, so it starts after the first
  sentence. If a neural voice fails (including NaN or silent output), the system voice reads the card and Settings
  shows why.

  `npx tsx tools/tts-smoke.ts <voices dir> <out dir>` writes a WAV per installed model. The Piper voices in the
  catalogue are the English ones Whisper transcribed correctly from such a run. fp16 Kokoro is left out because it
  overflows to NaN on the CPU.

## Accessibility and localization

- **Audit.** `npm run build && npm run a11y` serves `dist/` (the browser preview), opens every screen and a game
  review in both themes and runs axe-core's WCAG 2.2 A/AA rules, then tabs through each screen checking that focus
  always lands on something visible with a focus style, and that nothing animates under `prefers-reduced-motion`.
  It exits non-zero on any finding; `--report` prints without failing. CI runs it on Linux.
- **Contrast.** `src/styles/contrast.test.ts` checks the token pairs in `tokens.css` for both themes: every text
  token (`--text*`, `--primary-text`, `--book-text`, the outcome colours) at 4.5:1 on every surface, ink on the
  filled primary and danger controls at 4.5:1, and the focus ring at 3:1. Use `--primary` for fills and borders and
  `--primary-text` for green text; ink on a primary fill is `--on-primary` (dark: white on `#81b64c` is 2.4:1).
- **Reduced motion.** CSS handles transitions in `@media (prefers-reduced-motion: reduce)` blocks. Movement started
  from script goes through `src/ui/motion.ts`: `scrollBehavior()` for scrolls and `boardAnimation(ms)` for
  Chessground, so pieces jump instead of gliding.
- **Strings.** Interface text lives in the catalog in `src/i18n/messages.ts` and is read with `t(key, params)` or,
  for counts, `tn(key, count)`, which picks the plural form with `Intl.PluralRules`. The navigation, page titles,
  engine panel and update notices use it; other screens still have inline English and move over as they are
  touched. A translation is another catalog registered for its language; missing keys fall back to English.
- **Numbers and dates** follow the system locale (`navigator.languages`), not the interface language: use
  `formatNumber`, `formatPercent`, `formatShortDate`, `formatMediumDate` and friends from `src/i18n`, never
  `toLocaleString('en-US')`. The preview takes `?locale=de-DE` to try another locale. Tests run in `en-GB`
  (`src/test-setup.ts`). Machine formats (PGN dates, file names) stay fixed.

## Backend gaps (what the UI calls that the shell does not have yet)

| Needed | Why |
| --- | --- |
| `set_favourite(id: String, favourite: bool) -> ()` | The library star. Until it exists the click is reverted with a toast that carries the shell's error. |
| `GameListItem` fields `white`, `black` (`Player`), `user_color`, `time_control_raw`, `opening` (`{eco, name}`), `favourite`, `analysis_depth`, `ply_count` | The rows fill these lazily with one `get_game` (+ `get_analysis`) per visible row. Returning them from `list_games` removes those calls; the UI already prefers them when present. |
| `sync-progress` event (`{platform, username, fetched, inserted}`) | `sync_account` is one long call; the UI shows elapsed time and the final counts, not a live count. |
| Window `dragDropEnabled: false` in `tauri.conf.json` | With the default, WebView2 swallows file drops (the shell gets paths). The Import screen supports DOM file drops and a file picker; the picker always works. |
| `link_host_status() -> LinkHostReport` | Settings shows the state of the Ply Link host only after an install or uninstall in this session. |
| More sorts (accuracy, rating, opponent) in `GameQuery.sort` | The sort control offers newest and oldest first only. |

## Licences

Pieces: cburnett (GPLv2+), see `src/assets/pieces/cburnett/LICENSE.md`. Chessground: GPL-3.0-or-later.
The rest follows the repository (AGPL-3.0).
