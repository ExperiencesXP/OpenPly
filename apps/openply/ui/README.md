# OpenPly UI

The desktop frontend: TypeScript (strict), Vite, `@lichess-org/chessground` 10.5, `chess.js` 1.4. No UI
framework: each screen is a small class that renders into a stable DOM region.

The navigation rail opens **Library**, **Insights**, **Train**, **Analysis**, **Review**, **Import**,
and **Settings**. Train contains seven sections: Today, Puzzles, Woodpecker, Blunder Shield,
Practice, Calculation, and Clock. The desktop app uses `TauriSource` to call the Rust shell. In a browser,
`PreviewSource` uses real analysed fixtures and an in-memory archive for UI development.

```
npm ci
npm run dev          # http://localhost:5173  (?games=5000 sizes the preview archive)
npm run typecheck
npm test             # vitest: logic, data layer, models
npm run build        # tsc --noEmit && vite build -> dist/
```

Desktop build (embeds `dist/`): `cd apps/openply/src-tauri && ../ui/node_modules/.bin/tauri build --debug --no-bundle`.
Set `OPENPLY_DATA_DIR` to point the app at a scratch archive.

## Import a board from a screenshot

On Analysis, in the Board Editor or on Import, choose **From screenshot / paste image**,
drop a PNG or JPEG, or paste a clipboard image with Ctrl+V. Use a straight screenshot with
the whole 8×8 board visible. Recognition works best with flat boards and cburnett or Merida pieces.
Unusual themes, arrows, highlights and small boards can confuse it.

Review the pieces in the editor. Click an amber label to substitute the suggested piece
(uppercase for White, lowercase for Black) or × to clear that square. Drag a palette piece
to make any other correction. **Switch sides** changes which colour is at the bottom of the
source image. Check the turn and castling rights, which default to White and none. Choose
**Analyse locally** once the position is valid. Saved studies retain that local-only setting.
On the analysis board, such a study also skips cloud evaluation, tablebase and explorer lookups, and
Ask Coach answers it only with a model on this computer (a localhost server, not an Ollama cloud
model). This covers the position read from the image as well as the image itself.

### What stays on this computer

The desktop app records screenshot positions in the archive when you save the study, practise
from the board or add its line to a repertoire. Games practised from them are marked too, and
exported PGN carries `[OpenPlyLocalOnly "1"]`. The record is kept when you delete the game or
study, and is included in backups. Cloud evaluation (including the analysis queue), the
tablebase, the opening explorer, a remote Ask Coach model and the browser extension's analysis
request are checked against it. If the record cannot be read, nothing is sent.

A game keeps its own answer: a public game that reaches the same position can still look it up.
A position with no saved game behind it cannot be told apart from the screenshot, so it is refused
when the pieces and side to move match a recorded one, whatever castling rights or move number it
has. This includes a new analysis board, a FEN typed into Practice, and a side line of a public
game that was never played. The standard starting position is never recorded. A board opened on a
recorded position stays local for the moves you then play on it.

Not covered:

- Spoken coach comments go to the voice chosen in Settings. Some system voices are online
  services.
- Text you copy or export yourself. Removing the PGN header and importing into a different archive
  loses the mark.
- Screenshot games practised with 0.2 and never saved as a study cannot be identified.
- Older copies of OpenPly and its link host. A backup from before the upgrade has no record, and a
  0.2 link host that is still running keeps reading the archive until the browser closes it.

Image pixels stay in memory. The UI fetches `src/assets/board.onnx` from its own assets on
first use, checks its SHA-256, and runs a single batch in ONNX Runtime Web. The desktop
package includes the model and WASM for offline use. If either is unavailable, the editor
reports that it used local piece templates. See `tools/train-board.py` to rebuild the model.

To measure recognition after `npm ci`, run `python tools/benchmark-board.py` from this
directory with Pillow and CairoSVG installed. It generates 96 temporary screenshots from
two positions, two piece sets, four palettes and six sizes per position. Half pass through
JPEG compression. The score counts an exact board only when detection, all 64 labels and
orientation agree. These synthetic cases exercise the ONNX path. Run
`node tools/board-recap-smoke.mjs` after building to check browser import and fallback.

## Share an Insights recap

Select a period, speed and colour in Insights, then choose **Share recap card**. The preview,
clipboard image and 2400 × 1600 PNG use the same local report. No account names are included.
The menu offers rolling periods, the last twelve calendar months and ten calendar years,
including the current month and year.

Ratings are the highest and most recent recorded owner ratings in the selection. Filter by
speed to isolate a time control. The opening uses the highest lower confidence bound on
score among opening families. Strongest and weakest compare phase accuracy or, when phase
data is scarce, the share of moves following established principles. Most improved compares
the positive changes in accuracy and principle adherence from Insights. A brilliant mate
takes priority over check, then higher game accuracy breaks ties. Missing metrics show a dash.

Run `node tools/board-recap-smoke.mjs` after building to exercise the importer and PNG export
in Playwright Chromium. Set `CHROMIUM_PATH` to use an installed Chromium binary.

## Solving puzzles

Play on the board or enter a move in SAN (`Nf3`) or coordinates (`g1f3`). Outside Puzzle Rush,
press **H** for a tactical clue, again to highlight the piece, and once more to see the move.
**R** restarts the puzzle, **S** reveals the solution and **N** advances. After a miss later
in a line, **Retry this move** keeps the moves you already found. Only the first outcome
counts toward your rating. Revealing the solution before solving counts as a miss.

Use the left and right arrows or select a move to review a finished line. Standard puzzles
show Best for a solution move or checkmate, Good for an accepted alternative and Miss for
an incorrect move. **Your mistakes** uses the move grade from game analysis. The review
setting **Show class on board** also controls puzzle badges.

After building, run `node tools/puzzles-smoke.mjs` with Playwright Chromium installed to
exercise all seven puzzle modes, including narrow windows and board interaction.

## Practising a reviewed game

- The summary shows up to three unsolved retries, ranked by expected loss. Mark a player
  to narrow the list to that side. The count follows the current review's adjusted accuracy
  session. Revealing an answer leaves it unsolved.
- Choose **Retry** to start from the position before the move. The coach gives a search
  prompt, then **Hint** highlights the origin square. After a try, a stored continuation
  can explain the reply. Attempts outside the saved lines are identified as such.
- **Study played and best lines** opens a separate diagram. Played begins with the game
  move and follows engine suggestions. A distinct retry can also appear as **Your try**.
  Material changes count captures and promotions since the diagram's start, independently
  of the evaluation. Switch lines to compare at the same step, or use Left/Right and Home/End.
- On **Analysis**, **Preview lines** compares up to three candidates, up to 24 half-moves
  each. Escape closes without changing the tree. **Add through** plays the selected prefix,
  reusing existing moves. Clicking notation directly on the engine card still plays it immediately.

After building, run `node tools/study-smoke.mjs` with Playwright Chromium installed to
exercise practice, line switching and insertion in the browser preview.

### Key-moments guide

- **Take the tour** in the game summary, or **More → Key moments** at any move, opens the guide.
  ↑ and ↓, its arrows and **Next key move** step through the same stops.
- **You / Opponent / Both** (White / Black when the game has no owner) changes the list without
  moving the board. Closing the guide returns to the side chosen in Settings.
- In a short window the panels scroll under the move controls, which stay in place.

After building, run `node tools/guide-smoke.mjs` with Playwright Chromium installed (or
`CHROMIUM_PATH` set to a Chromium binary) to exercise the keyboard flow, focus and reachable
controls from the smallest desktop window to a tall one.

Run `node tools/responsiveness-smoke.mjs` after building to measure move navigation, engine
progress updates and Library scrolling with 20,000 synthetic games selected. To compare two
builds, pass the path to the earlier build's `dist` directory as an argument. The script reports
median and p95 times for JavaScript and layout, excluding paint and the wait for the next frame.

### Ask Coach (optional)

On `main`, the built-in offline coach conversation works without a model in Review, the game
summary, Train, Analysis and Insights. Configuring a model in **Settings → Coach AI** (off by
default) adds free-form questions to the same conversation; until a model is configured, no server
is contacted. **Find Ollama on this computer** looks at `localhost:11434` when clicked, and
**Test connection** sends no chess data.

- It is in Review, the game summary, the key-moments guide, Analysis, Insights and Train. In Train
  it appears once an exercise is solved or its solution is shown, and in Review it is hidden while
  you retry or guess a move.
- Every answer says what it is about, and the conversation stays while you move through a game.
- Buttons under an answer (show the line, retry, train, open the game) come from moves OpenPly
  checked and from the open game. Nothing runs until you click.
- **Reword the coach's notes** (off by default) sends the note of the move you stop at to your
  model. The built-in note shows first and stays if the model is slow, fails or names a move that
  does not check out. Only the moves can be checked, not the wording.

After building, run `node tools/coach-smoke.mjs` with Playwright Chromium installed (or
`CHROMIUM_PATH` set) to check every screen with a stand-in model at three window sizes.

Run `node tools/train-boards-smoke.mjs` after building to check that every Train section with a board
uses the same board size and fits common 16:9 windows without scrolling.

Run `node tools/board-look-smoke.mjs` after building to check that board colours, pieces and move
sounds from Settings reach the open boards and shared images.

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

- **Routes** live in the hash. `#/library`, `#/insights`, `#/insights/openings` (also `tactics`, `time`, `progress`), `#/train/puzzles`, `#/train/practice`,
  `#/analysis?fen=…`, `#/review/<game id>?ply=…`, `#/review/<game id>?spoiler-free=1`, `#/import?source=…&user=…`, and `#/settings?section=…`
  can be opened directly. Deep links can navigate to the corresponding screen or pre-fill Import.
  `player/…` opens the Library with the player filter applied.
- **Library** reads paginated summaries through `list_games` and renders a fixed-height window of rows
  for large archives. Search, platform, speed, result, spoiler-free and sort stay on the toolbar; the other filters wait
  behind **More filters** (under 760px, the three selects do too). Sort by date, accuracy, or rating, and use the star to save favourites.
  Keyboard: one tab stop, arrows / Home / End / PageUp / PageDown move, `Enter` opens, `F` toggles the favourite.
  The row body is one link that opens the game; player and opening names link to their own pages,
  and the checkbox gutter only selects.
  **Spoiler-free** hides results and accuracy in the rows and opens games as a replay without spoilers;
  the choice is kept in browser storage (`openply.library.spoilerFree`).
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
- **Drill results** (Clock, Calculation, Blunder Shield) live in the archive (`record_training_result` /
  `training_totals`, schema v18). `data/trainingResults.ts` puts each result in localStorage first and removes it once
  the archive has it; the result's id keeps a second send from counting twice. The totals these drills used to keep in
  localStorage are copied once per section as an undated baseline (`import_training_baseline`) and left where they are,
  so an archive restored from an older backup can take them again. Without the commands, results stay in localStorage.
- **Read-aloud voices** (`src/tts/`, `ui/voice.ts`, `ui/voiceSettings.ts`): the coach is read by the system voice
  or by a neural voice model the user downloads once from Settings → Voice. Three engines offer 63 voices in 33 downloads across ten languages.
  - Kokoro 82M: 28 English voices; full precision (340 MB) or 8-bit (107 MB).
  - Kitten TTS 0.8: 8 English voices; nano (8-bit or full precision), micro and mini, 28 to 82 MB.
  - 27 Piper voices, 63 to 121 MB each. Ten are English, one is Ukrainian, and two each are Spanish, German,
    French, Italian, Portuguese, Dutch, Polish and Russian.

  `tts/catalog.json` is generated by `tools/gen_voice_catalog.py` and pins every file's URL, size and sha256. It is
  also the shell's allow-list: `voice_models.rs` downloads only catalogue files from huggingface.co, discards a file
  whose hash differs, resumes partial files, and serves them to the webview on the `openply-voice` scheme. The browser
  preview fetches and checks the same files itself and keeps them in Cache Storage.

  Synthesis runs in a Web Worker (`tts/worker.ts`) on onnxruntime-web, whose WebAssembly ships with the app. The plain
  CPU build is the default; the 30 MB WebGPU-capable build loads only when a GPU adapter exists, because
  JavaScriptCore needs minutes to compile it. Multi-threaded when the page is cross-origin isolated: the shell sends
  COOP and `COEP: credentialless`, which WebView2 honours.

  English text becomes eSpeak NG phonemes through `phonemizer`. The first voice in another language loads
  `@echogarden/espeak-ng-emscripten` and its language data. Each engine's tokenizer and inputs are in
  `tts/engines.ts`. Speech is synthesised sentence by sentence and queued on Web Audio, so it starts after the first
  sentence. If a neural voice fails (including NaN or silent output), the system voice reads the card and Settings
  shows why.

  `npx tsx tools/tts-smoke.ts <voices dir> <out dir>` writes a WAV per installed model. The English Piper voices
  were selected using Whisper transcriptions of those recordings. fp16 Kokoro is left out because it
  overflows to NaN on the CPU.

## Accessibility and localization

- **Audit.** `npm run build && npm run a11y` serves `dist/` (the browser preview), opens every screen, a game
  review (the summary, the step-through on a selected move and the spoiler-free replay) and an opening profile in both
  themes and runs axe-core's WCAG 2.2 A/AA rules, then tabs through each screen checking that focus always lands on
  something visible with a focus style, and that nothing animates under `prefers-reduced-motion`. It exits non-zero on
  any finding or when a screen does not open; `--report` prints without failing. CI runs it on Linux.
- **Contrast.** `src/styles/contrast.test.ts` checks the token pairs in `tokens.css` for both themes: every text
  token (`--text*`, `--primary-text`, `--book-text`, the outcome colours) at 4.5:1 on every surface, ink on the
  filled primary and danger controls at 4.5:1, and the focus ring at 3:1. Use `--primary` for fills and borders and
  `--primary-text` for green text; ink on a primary fill is `--on-primary` (dark: white on `#81b64c` is 2.4:1).
- **Type and icons.** No text is under 12px (`src/styles/typeScale.test.ts`; board coordinates on tiny
  boards are the one exception). An icon-only button needs only `aria-label` or `title`:
  `ui/iconTooltips.ts` shows it on hover and keyboard focus.
- **Reduced motion.** CSS handles transitions in `@media (prefers-reduced-motion: reduce)` blocks. Movement started
  from script goes through `src/ui/motion.ts`: `scrollBehavior()` for scrolls and `boardAnimation(ms)` for
  Chessground, so pieces jump instead of gliding.
- **Strings.** Use `t(key, params)` or `tn(key, count)` from `src/i18n`. The English catalog defines the
  keys. Settings → Appearance selects the UI language independently of regional formatting.
  See the [translation and Coach guide](../../../docs/localization.md) for catalog registration and checks.
- **Numbers and dates** follow the system locale (`navigator.languages`), not the interface language: use
  `formatNumber`, `formatPercent`, `formatShortDate`, `formatMediumDate` and friends from `src/i18n`, never
  `toLocaleString('en-US')`. The preview takes `?locale=de-DE` to try another locale. Tests run in `en-GB`
  (`src/test-setup.ts`). Machine formats (PGN dates, file names) stay fixed.

## Licences

Pieces: cburnett and Merida (GPLv2+), Chessnut (Apache-2.0) and Celtic (MIT), see the `LICENSE.md` in each folder of `src/assets/pieces/`. Chessground: GPL-3.0-or-later.
The rest follows the repository (AGPL-3.0).
