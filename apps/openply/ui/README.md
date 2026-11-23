# OpenPly review UI

The game-review frontend: TypeScript (strict), Vite, `@lichess-org/chessground` 10.5, `chess.js` 1.4.
No UI framework: the interface is a handful of small classes that render into stable DOM regions.
It runs in a normal browser against real analysed fixtures (`fixtures/game-1..3.json`) and is wired to
the Rust backend later by swapping one object.

```
npm install
npm run dev          # http://localhost:5173  (?game=game-2 picks a fixture)
npm run typecheck
npm test             # vitest, pure logic + data layer
npm run build        # tsc --noEmit && vite build -> dist/
npm run preview      # serve dist/ on :4173
```

## Layout

| Path | Role |
| --- | --- |
| `src/styles/tokens.css` | Design tokens: type scale, spacing, radius, motion, class colours, light/dark themes. Nothing else holds raw values. |
| `src/data/types.ts` | Wire types mirroring the Rust serde JSON (`openply-core` model/analysis/class, `openply-coach` CoachNote). Field names are snake_case on purpose. |
| `src/data/source.ts` | `ReviewSource`: `listGames`, `getGame`, `getAnalysis`, `getCoachNotes`, `getSummaryLine`, `getBundle`, `getSettings`, `setSettings`. |
| `src/data/fixtureSource.ts` | Browser implementation: fixtures -> `Game` + `GameAnalysis` (`derive.ts`), stand-in coach (`coachGen.ts`), settings in `localStorage`. The Tauri source returns the same shapes from commands. |
| `src/logic/` | Pure, unit-tested logic: eval/ARIA model, layout rule, retry comparison, keyboard map, clocks and pace, accuracy maths, summary insights, navigation. |
| `src/state/` | `Store`, `Controller` (every user intent), `boardModel` (what the board shows for a state). |
| `src/ui/` | Rendering: shell, board (Chessground), eval bar, player bars, charts, move list/strip, coach card, summary, settings, controls. |

## Behaviour worth knowing

- **Layout rule** (`logic/layout.ts`): rail when `(width - 320) >= 420 && height >= 480`, else stack. The
  board size is computed in JS from the window only, so coach text length can never resize it. The coach
  card has a fixed height (rail) or at most ~26 % of the window (stack) and scrolls inside.
- **Coach text** uses the `CoachNote` span shape. Class names in headlines are tokens
  (`{class}` / `{a:class}`) that the UI resolves with the user's labels (`classLabel`), so "Sigma" and
  "Clown" only change display text.
- **Retry** compares the full UCI string (promotion piece included) against the engine's best move, or an
  engine alternative within 0.02 expected points. A retried move feeds an adjusted accuracy shown next to
  the original.
- **Eval bar**: `role="meter"`, `aria-valuemin=0`, `aria-valuemax=100`, clamped `aria-valuenow`, and a
  spoken `aria-valuetext` ("White is better, +2.5", "White mates in 9").
- **Keys**: arrows step / jump to key moves (up, down), Home/End, `F` flip, `B` best, `R` retry, `Space`
  show/hide continuation, `E` explore, `Esc` backs out. Nothing is captured while a text field has focus.
- **Accuracy**: Lichess formula by default; the chess.com-style figure is a documented approximation on
  expected points (chess.com does not publish its formula).

## Fixture caveats

`FixtureSource` is a stand-in: classes come from the fixture's approximate grading, the coach is a small
template set, the game rating is a placeholder estimate, and the analysis depth is not known. None of
that is product grading.

## Licences

Pieces: cburnett (GPLv2+), see `src/assets/pieces/cburnett/LICENSE.md`. Chessground: GPL-3.0-or-later.
The rest follows the repository (AGPL-3.0).
