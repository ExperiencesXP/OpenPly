# R6 — Game-review screen layouts in portrait and landscape (chess.com, Lichess, Chessigma)

Sources checked: 13. Date: 2026-11-23.

Scope note: "region order" below means the strict reading/DOM order of the primary review regions (coach, board,
eval bar, graph, move list, controls), not visual z-order. Where a claim comes from a screenshot I inspected
rather than page text, it is marked `[img]` with the image URL. Where I could not verify, it is `[unverified]`
and the reason is given.

## 1. Method and scope

- chess.com: official Help Center articles [2][3], the official design-change announcement [1], and two official
  Help Center screenshots inspected directly [4][5]. chess.com Game Review itself is behind a login/premium wall,
  so I could not measure the live DOM. No login was attempted (brief rule 3).
- Lichess: the authoritative primary source is the open-source layout stylesheet of the analyse page [6], which
  literally enumerates grid-template-areas per breakpoint. lichess.org/analysis returned a Cloudflare bot check
  ("This website uses a security service to protect against malicious bots") in a headless browser session, so
  live pixel measurements were not possible.
- Chessigma: live DOM measurement of the analysis board at 1500×950 and 560×900 [13], plus the official product
  image of the report panel [12].
- Platform/UX guidance: Apple HIG Layout, updated 2026-09-09 [8]; Android/Material window size classes [9];
  two NN/g eyetracking articles [10][11].

## 2. Platform-by-platform region order

### 2.1 chess.com — desktop web, landscape (wide)

| Region | Position | Evidence |
|---|---|---|
| Board | Left column, square, the dominant element | [img][4] |
| Eval bar | Vertical, flush to the **right edge of the board**, between board and side column | [img][4] |
| Coach comment | **Top of the side column** in the summary state; "always at the top of the screen" in the step-through state | [1][img][4] |
| Eval graph | Directly under the coach bubble, full side-column width | [1][img][4] |
| Accuracy | Under the graph, per player | [img][4] |
| Classification counts | Table under accuracy (Brilliant → Blunder, both players) | [img][4] |
| Controls | Bottom of the side column ("Start Review"), plus a collapse chevron | [img][4] |
| Move navigation | "arrows at the bottom of your screen or the arrow keys" | [2] |
| Settings | "gear icon ('Settings') in the top-right corner, just outside the board" | [2] |

Official statement of the redesign intent, which is exactly the author's requirement:

> "Coach is now always at the top of the screen, guiding you through the key moments of the game. Coach's new
> placement makes it easier to read the explanations." — [1], 2024-07-25

> "The new Game Review now brings all this excitement to the top of the screen, along with the evaluation graph
> and performance rating." — [1]

Proportions in the official screenshot (1319×888 source, inspected): board column ≈60–65% of width, side column
≈35–40%, board height ≈ full content height `[img][4]` (measured by eye on the screenshot, not by DOM).

### 2.2 chess.com — narrow desktop web

No official screenshot or help page describes the narrow *web* breakpoint. `[unverified]`. What is verifiable is
that chess.com's own narrow-screen product is the phone app, whose order is documented in §2.3; the reasonable
inference (stated as inference, not fact) is that web collapses to the app order: coach on top, board, move list,
controls.

### 2.3 chess.com — iOS/Android phone app, portrait

Measured from an official app screenshot (1170×2430) [5], top to bottom:

| # | Region | Detail |
|---|---|---|
| 1 | Header | back ◀ · "Game Review" · gear (settings) · magnifier (self-analysis) |
| 2 | Eval bar | thin bar at **top-left**, partially covered by the coach bubble in the default state `[img][5]` |
| 3 | Coach bubble + avatar | **overlays the top rows of the board** — it does not push the board down `[img][5]` |
| 4 | Board | square, full width minus margins, flipped to the reviewing side |
| 5 | Move list | **horizontal strip directly below the board**, with "arrows at either side of the move list below the board" [3] |
| 6 | Action row | Show / Best / Retry, and "the green 'Next' button in the **bottom-right corner**" [3] |

Supporting text confirms the geometry and the failure mode of putting the bubble over content:

> "You can use the arrows at either side of the move list below the board to browse moves one at a time." — [3]

> "If the coach's speech bubble is too large and blocks options like the evaluation bar, settings, or
> self-analysis, simply tap and drag the bubble down to uncover these features." — [3]

> "The top-right corner of the coach's speech bubble displays your positional score" — [3]

Two further facts that matter for parity:

- The eval bar position is a **user setting** on the app: "Eval Bar Location — Choose where the evaluation bar
  appears on the Game Review screen." — [3]. chess.com treats bar placement as preference, not fixed truth.
- Move classification is carried **inside the coach bubble** on mobile ("d4 is excellent" with the icon leading
  the bubble) `[img][5]`, and can also be drawn on the board itself via the "Show Move Classification On Board"
  setting — [2].

### 2.4 chess.com — tablet

Not covered by any official article or screenshot I could reach; the Help Center only distinguishes "Web" and
"app" `[2][3]`. `[unverified]`. The only applicable platform rule is generic: iPad layouts must consider all
size-class combinations (§6.2).

### 2.5 Lichess — web

Primary source: the analyse page stylesheet in lila master [6]. It defines each region as a named grid area and
re-orders them per breakpoint, which makes the region order unambiguous.

Single column (below the `col2` breakpoint) — grid-template-areas, in order:

```
'board'
'controls'
'kb-move'
'tools'
'side'
'round-training'
'under'
'chat'
'uchat'
```

So: **board → replay controls → engine tools → the rest → move list/underboard last**. Note the vertical sizing
rule in the same file: `---main-max-width: calc(100vh - #{$site-header-outer-height} - #{$col1-uniboard-controls})`
— in single column the board is **sized from viewport height** (height minus header minus the controls row), not
from width. That is the mechanism keeping the board square and the controls visible in portrait [6].

Two/three column (col2 and col3):

```
'board gauge tools'      (col2)
'kb-move . controls'
'under . controls'
'under . round-training'
'under . side'

'side . board gauge tools'   (col3, adds a left side column for chat/player info)
```

Meaning: the **eval gauge is its own grid column immediately to the right of the board** (`gauge`), and the
**right-hand `tools` column starts at the board's top edge**; the move list/underboard (`under`) hangs *below the
board*, and `controls` sits below it in the same column — i.e. under the board, not under the move list [6].

Independent corroboration of the same arrangement: "Evaluation bar — A vertical bar beside the board… Engine
panel — … the evaluation… and the best lines… Move list — Every move, with ?! ? ?? … Evaluation graph — One curve
for the whole game" [7]. `[community]` — secondary only.

### 2.6 Lichess — mobile app

The lichess mobile app renders the lila analyse page; I could not confirm that from an official statement today,
so the native-shell claim is `[unverified]`. What *is* sourced is that the single-column order above
(board → controls → tools → move list) is lila's own behaviour below the col2 breakpoint [6], and that the same
stylesheet governs lichess.org in a phone browser.

## 3. Chessigma

Official product image of the report panel [12] (alt: "Chess game analysis report showing move grades and
centipawn loss"), inspected:

| Region | Position |
|---|---|
| Left nav | far-left vertical product nav (outside the review) |
| Player identity + clock | above the board (opponent) and below it (self), clock right-aligned in each bar |
| Eval bar | **left** of the board, vertical |
| Panel tabs | top of the **right** panel: Report · Analysis · Moves · Settings |
| Accuracy | top of the right panel, two figures with a result bar |
| Eval graph | middle of the right panel |
| Grade counts | bottom half of the right panel, split Good / Bad |
| Playback controls | very bottom of the right panel (`<<` `<` `>` `>>` ⋮) |

Live measurement of the analysis board at **1500×950** [13]: left nav aside 252 px; board slot 734×734 px at
x=304,y=158; right panel `nxPanelSlot` 380 px wide at x=1098,y=94 (its top edge above the board's top edge),
containing "BEST MOVE / Best move for White: d4 +0.4" followed by engine lines. Marketing copy sits *below* the
whole workspace.

Live measurement at **560×900** [13]: board 522×542 px at x=16,y=297, and the panel/detail block (`nxDetail`, the
engine line) at y=1026 — i.e. **the panel stacks under the board and below the fold**; nothing from the panel is
visible beside the board at that width.

Chessigma's own description of the report content: "The evaluation graph plots the entire game so you can spot the
turning points at a glance… highlights your best and worst moves" [12].

## 4. Summary/report screen vs step-through screen

| Platform | Summary ("highlights") state | Step-through state |
|---|---|---|
| chess.com web | Board left; right column = coach summary bubble → eval graph → accuracy → classification counts → "Start Review" + collapse chevron [img][4] | Coach bubble pinned to the top of the screen and updated per move; graph and performance rating also live at the top [1]; nav arrows at the bottom of the screen [2] |
| chess.com app | Graph + accuracy sit above the coach text in the graph article's example [2] | Header → coach bubble (overlay over board top) → board → move list → Show/Best/Retry + Next [img][5][3] |
| Lichess | The underboard (`under`) carries the whole-game panels; "Request a computer analysis" fills graph and move-list symbols in place — no separate screen [6][7] | Same grid; `tools` (engine lines) and `gauge` stay adjacent to the board; `controls` under the board [6] |
| Chessigma | Panel tab "Report": accuracy at top, graph in the middle, grade counts at the bottom [12] | Panel tabs "Analysis"/"Moves" for stepping; playback controls at the bottom of the panel [12] |

Cross-platform pattern: **the summary screen concentrates whole-game aggregates in the side column (or a tab) and
keeps the board present but inert; the step-through screen moves the single current-move explanation to the top of
the layout and keeps only navigation near the bottom.** No platform puts the current-move explanation at the bottom
in either state.

## 5. Board size vs remaining space

| Platform | Rule |
|---|---|
| Lichess | In one column the board is bounded by **viewport height**: `calc(100vh - header - controls)` [6]. In two/three columns the board column has fixed tokens (`var(---col2-uniboard-width)`, `var(---col3-uniboard-width)`) and the side column is `minmax(min, max)` — the board gets a reserved width, the text column absorbs the slack [6] |
| chess.com web | Board ≈60–65% of width and full content height; the side column is a fixed-ish rail `[img][4]` (eyeball estimate on the official screenshot) |
| chess.com app | Board is width-bound (full width minus margins); everything else stacks under it `[img][5]` |
| Chessigma | Board 734 px on a 1500 px viewport (≈49%), 522 px on 560 px (≈93%) [13] |

Practical consequence: **width-bound boards waste side slack in a tall window; height-bound boards waste the bottom
in a wide window.** Every platform above therefore switches from "board bounded by height, text to the side" (wide)
to "board bounded by width, text below" (narrow) — the same switch a resizable desktop window needs.

## 6. Responsive breakpoints for a resizable desktop window

### 6.1 Material / Android window size classes [9]

Window size classes classify the **window**, not the device — exactly a resizable desktop app's situation:

> "window size classes are determined by the window size available to your application regardless of the type of
> device the app is running on" — [9]

| Width class | Breakpoint | Height class | Breakpoint |
|---|---|---|---|
| Compact | < 600 dp | Compact | < 480 dp |
| Medium | 600–839 dp | Medium | 480–899 dp |
| Expanded | 840–1199 dp | Expanded | ≥ 900 dp |
| Large | 1200–1599 dp | — | — |
| Extra-large | ≥ 1600 dp | — | — |

Two rules from the same page that matter here:

> "Available width is usually more important than available height due to the ubiquity of vertical scrolling, so
> the width window size class is likely more relevant to your app's UI." — [9]

> "also consider the height window size class for scenarios such as phones or open flippables in landscape
> orientation; the window width is typically medium, but window height is compact, in which case two pane layouts
> are not practical." — [9]

### 6.2 Apple HIG [8] (updated 2026-09-09)

> "Determine layout based on size classes, not device type or orientation. Size classes describe the actual space
> available, regardless of whether an app is in portrait or landscape." — [8]

> "Consider all possible combinations of size classes… A layout solely designed for landscape on iPhone with
> regular width and compact height might not take advantage of the vertical space available on iPad in landscape
> when someone resizes the window to regular height." — [8]

> "Keep functionality the same as size classes change… you can change the amount of functionality that's visible
> onscreen as the amount of space changes." — [8]

> "Note that since windows can be very wide and short or tall and narrow…" — [8]

Apple defines two classes per axis (compact / regular) and warns against orientation-based branching. For a desktop
window this means: **branch on available width (plus a short-window guard), never on "portrait/landscape" as a
concept.**

### 6.3 Lichess' own two thresholds [6]

`mq-at-least-col2` fires at `$medium`, `mq-at-least-col3` at `$x-large`; below `col2` it is the single stacked
column. One 2-pane threshold and one 3-pane threshold — the same shape as 600 and 1200 dp.

### 6.4 Proposed OpenPly thresholds (derived, not copied)

| Window width | Layout |
|---|---|
| < 600 px, or width < 620 with height < 480 (short landscape) | one column: coach → board → graph → move list → controls |
| 600–839 px | one column by default; **if height < 480**, keep two panes with a 240 px rail |
| 840–1199 px | two panes: board + 320 px rail |
| 1200–1599 px | two panes, 360 px rail, board capped by height |
| ≥ 1600 px | centre the pair, cap total at ~1440 px, do not stretch the rail |

## 7. Feedback proximity, reading order and eye tracking

| Claim | Source |
|---|---|
| "People often start by viewing content in reading order — that is, from top to bottom and from the leading to trailing side — so **place the most important items near the top and leading side of the window or display**." | [8] |
| macOS-specific: "**Avoid placing controls or critical information at the bottom of a window.** People often move windows so that the bottom edge is below the bottom of the screen." | [8] |
| "text on the left and towards the top of the page is read more than text on the right or towards the bottom of the page" (F-pattern) | [11] |
| Users spent "about 57% of their page-viewing time above the fold"; "more than 42% of the viewing time fell within the top 20% of the page" | [10] |
| "the closer a piece of information is to the top of the page, the higher the chance that it will be read" | [10] |
| Paragraphs by position: 1st 81%, 2nd 71%, 3rd 63%, 4th **32%** of users looked at it | [10] |

The Apple macOS line is the most directly applicable citation for the author's requirement: an official platform
guideline saying critical information must not live at the bottom of a resizable window, because users place
windows with the bottom edge off-screen.

The NN/g numbers give the magnitude: attention is not slightly better at the top — it roughly halves by the fourth
block. For a review panel where the coach text is read on every move, position 4 (bottom) costs about two-thirds of
its reads by that estimate.

Note on the leading side: on desktop both chess.com and Lichess put the board on the **left** (the leading side)
and the text rail on the right, which puts the coach text in the trailing column. Both compensate by making the
coach the **topmost** item in that column, and chess.com's own announcement gives the rationale ("makes it easier
to read the explanations") [1]. Landscape OpenPly needs the same compensation; portrait has no trade-off at all.

## Implications for OpenPly / OpenSkak

1. **Never place the coach comment in a bottom bar, and never as the last region of the column.** Cite Apple
   ("Avoid placing controls or critical information at the bottom of a window", [8]) and chess.com's own redesign
   rationale [1]. This also rules out a "status bar" pattern for feedback.
2. **Landscape: right rail, coach first.** Board left, eval bar flush to the board's right edge (chess.com [4],
   Lichess `gauge` column [6]), rail order = coach card → move list → controls pinned at rail bottom. That is
   chess.com's order [4] with Lichess' `tools`-at-board-top rule [6].
3. **Portrait: coach above the board, not below it.** Directly under the header, exactly as the chess.com app does
   [3][5]. Satisfies Apple's reading-order rule [8] and NN/g's attention decay [10] with no trade-off.
4. **Classification badge lives inside the coach card header**, leading the sentence ("?? Blunder — 12…Nxe4"), as
   chess.com does on mobile [5] and in its web bubble [4]; optionally mirror it on the board square via a setting
   ("Show Move Classification On Board", [2]) rather than as a separate widget.
5. **Do not overlay the coach card over the board.** chess.com's mobile bubble overlaps the board's top rank and
   its own help page documents the workaround ("tap and drag the bubble down to uncover these features", [3]).
   OpenPly should reserve space: a fixed-height, internally scrolling coach card.
6. **Eval bar is a preference, not a constant.** chess.com ships "Eval Bar Location" as a setting [3]. Default to
   flush-right-of-board in landscape and left-of-board in portrait (chess.com mobile [5], Chessigma [12]); expose
   the toggle.
7. **Two screens, two jobs.** Summary: accuracy + grade counts + graph own the rail (chess.com [4], Chessigma
   [12]). Step-through: only coach card, move list, controls; aggregates collapse to a one-line accuracy chip. That
   keeps the summary from pushing the explanation down the page (progressive disclosure, [8]).
8. **Branch on width, with a short-window override.** Apple says not to branch on orientation [8]; Android says
   width first but check height for "landscape phones" [9]. Implement 600/840/1200/1600 thresholds plus the
   height<480 guard.
9. **Board sizing:** in the stacked layout size the board from **height** (Lichess `100vh - header - controls`,
   [6]) so controls stay visible without scrolling; in the two-pane layout size from **width** and let the rail
   absorb slack. Never derive board height as a percentage of another aspect-ratio box.
10. **Near-square windows:** decide by "does a 320 px rail fit beside a height-capped board", not by aspect ratio.
    Below that, stack — the board must stay square and dominant.

## Appendix A — Proposed OpenPly review wireframes

Legend: `[C]` coach comment, `[B]` classification badge, `[E]` eval bar, `[G]` eval graph, `[M]` move list,
`[L]` best line, `[T]` clocks, `[A]` accuracy summary, `[X]` controls. Bracketed numbers refer to §Sources;
"precedent" means a platform already ships that order.

### A.1 Landscape (≥ 840 px wide, height ≥ 480)

```
┌───────────────────────────────────────────────────────────────────────────────────────┐
│ ◀  OpenPly Review   Caro-Kann · 12+0 blitz · #4821     [A: 86.3 – 89.8]        [⚙]    │ header, 44px
├──────────────────────────────────────────────┬────────────────────────────────────────┤
│  T  Opponent  yuriiliviv 1594    4:16   [T]  │ ┌────────────────────────────────────┐ │
│ ┌──────────────────────────────────────────┐ │ │ [B] ?? Blunder   12…Nxe4      ±0.0 │ │ ← [C] top of
│ │                                          │ │ │ [C] "This loses the knight to the  │ │   rail: first
│ │                                          │E│ │ │  fork on f7. Nh5 was the only way  │ │   thing read
│ │              BOARD (square)              │ │ │  to keep the tension."             │ │   [8][10][1]
│ │      width-bound, capped by height       │ │ │ [L] 12…Nh5 13.Nf5 Bxf5 14.exf5 ±   │ │ ← best line
│ │                                          │ │ └────────────────────────────────────┘ │   inside [C]
│ │                                          │ │  [M] 1.e4 c6 2.d4 d5 3.Nc3 dxe4 …    │
│ │                                          │ │      11…Bd6 12.Nxe4 Nxe4?! ??         │ ← move list
│ └──────────────────────────────────────────┘ │      fills remaining rail height,     │   fills rail
│  T  You  akenosir 1620            2:23   [T] │      scrolls, stays above [X]         │
│ ┌──────────────────────────────────────────┐ │ ┌────────────────────────────────────┐ │
│ │ [G] eval graph, full board width, 72px   │ │ │ [X] ⏮ ◀ ▶ ⏭   ⏪ Retry  ★ Best  ⏭ │ │ ← controls,
│ │     per-move classification dots         │ │ └────────────────────────────────────┘ │   pinned bottom
│ └──────────────────────────────────────────┘ │                                        │   (controls ≠
└──────────────────────────────────────────────┴────────────────────────────────────────┘   feedback [8])
      board column: height-bound                   rail: fixed 320–360 px
```

Why:
- **E flush to the board's right edge** — chess.com `[img][4]`; Lichess puts the gauge in its own grid column
  immediately right of the board, `'board gauge tools'` [6].
- **C at the top of the rail** — chess.com: "Coach is now always at the top of the screen" [1]; Apple: most
  important items near top and leading side [8]; NN/g: position-4 content is seen by ~32% [10].
- **B inside the C header** — chess.com mobile leads the bubble with the classification icon [5]; one thing in one
  place beats a separate badge row.
- **L inside/below C** — chess.com keeps "Show / Best" continuations inside the coach bubble, with the notation in
  the bubble text [3]; Lichess puts engine lines in `tools` at board-top [6]. Keeping the best line with the
  explanation preserves the "claim + evidence" pair.
- **M below C, filling the rail** — chess.com's rail order (graph → accuracy → counts) for the summary state
  [img][4]; `[2]`'s "arrows at the bottom of your screen" for navigation. The list takes the slack because it is
  the only region that benefits from extra height.
- **X pinned at the rail bottom** — chess.com's "Start Review" sits at the rail bottom [img][4]. Acceptable at the
  bottom *because it is a control, not feedback*: Apple forbids critical **information** at the bottom, not
  buttons [8]. Keeping X visible without scrolling is what makes bottom placement safe.
- **G under the board, full board width** — chess.com puts the score/time/best-move-diff charts under the board
  [img][4]; Lichess puts the underboard (graph + summary) under the board [6]. Also keeps G adjacent to board and
  move list, i.e. near the focus point for scrubbing.
- **T above and below the board** — chess.com `[img][4]` and Chessigma `[img][12]` both bracket the board with
  player + clock bars, clock right-aligned in each bar, reading outward from the board.

### A.2 Portrait (< 840 px, or width < 620 with height < 480)

```
┌─────────────────────────────────────────┐
│ ◀  Review         [A 86.3–89.8]    [⚙]  │ header 44px  ← [A] collapses to a chip
├─────────────────────────────────────────┤
│ T yuriiliviv 1594            4:16   [T] │ opponent + clock, 28px
├─────────────────────────────────────────┤
│ ┌─────────────────────────────────────┐ │
│ │ [B] ?? Blunder   12…Nxe4       ±0.0 │ │ ← [B] badge + positional score chip
│ │ [C] "This loses the knight…"        │ │ ← [C] coach comment directly above
│ │     ≤ 26% of window height,         │ │   the board: first in reading order,
│ │     scrolls inside, never overlays  │ │   adjacent to the focus point [8][1]
│ │ [L] 12…Nh5 13.Nf5 Bxf5 14.exf5 ±    │ │ ← best line stays with [C]
│ └─────────────────────────────────────┘ │
│ ┌───────────────────────────────┬─────┐ │
│ │                               │     │ │
│ │                               │     │ │
│ │            BOARD              │  E  │ │ ← [E] left of the board: chess.com
│ │   square = min(100vw − 40px,  │     │ │   app [5], Chessigma [12];
│ │             52vh)             │     │ │   4–6px, full board height
│ │                               │     │ │
│ │                               │     │ │
│ └───────────────────────────────┴─────┘ │
│ T akenosir 1620              2:23   [T] │ self + clock
│ ┌─────────────────────────────────────┐ │
│ │ [G] eval graph, 56px, scrubbable    │ │ ← under the board [4][6]
│ └─────────────────────────────────────┘ │
│  ◀  [M] 1.e4 c6 2.d4 d5 … 12.Nxe4 ??  ▶ │ ← horizontal move strip, arrows on
│                                         │   both sides, per [3]; fixed 56px row
├─────────────────────────────────────────┤
│ [X] ⏮ ◀ ▶ ⏭      Retry   Best   [Next]  │ ← controls pinned; "Next" bottom-right
└─────────────────────────────────────────┘   exactly as [3]
```

Why:
- **C above the board** is non-negotiable in portrait: the only placement that is both top-of-reading-order [8]
  and adjacent to the board. The chess.com app is the precedent [3][5].
- **C reserves space, never overlays.** The app's bubble covers the board's top rank and its own docs tell users to
  drag it away [3]; OpenPly caps C at ~26% of window height with internal scroll so the board never moves and
  nothing is hidden.
- **E left of the board** — chess.com mobile [5] and Chessigma [12] both put it on the left in portrait; a right
  rail would be crushed against the window edge.
- **M as a horizontal strip** — "arrows at either side of the move list below the board" [3]. A vertical list in
  portrait would add a second scroll axis or push [X] off-screen.
- **G thin (56 px) under the board** — here it is a navigation aid, not a data view; the full-height graph belongs
  to the summary screen (chess.com [4], Chessigma [12]).
- **X pinned at the bottom** with "Next" far right — [3] explicitly puts Next bottom-right. Safe because [X] is
  controls; feedback already had its turn at the top.
- **A as a header chip** — satisfies "no accuracy card in the step-through" without deleting the number; the full
  accuracy block lives on the summary screen.

### A.3 Square / near-square window (e.g. 900×900, 1000×950)

Use the landscape arrangement (A.1) while a **320 px rail still fits beside a height-capped board**; otherwise use
A.2. Concretely: `useRail = (width − 320) ≥ 420 && height ≥ 480`.

```
900 × 900  →  board = min(900−320−32, 900−88−72) = min(548, 740) = 548 px   ✓ rail 320 px
860 × 860  →  board = min(860−320−32, 860−160)   = min(508, 700) = 508 px   ✓ still fine
760 × 760  →  board = min(408, 600) = 408 px        → below the 420 px floor ⇒ stack (A.2)
```

Why a width test and not an aspect-ratio test: Apple says to branch on available space, not orientation, and notes
windows "can be very wide and short or tall and narrow" [8]; Android says width first, height only as a guard
against impractical two-pane layouts in short windows [9]. A square window is neither portrait nor landscape — the
only question is whether the rail fits without starving the board. The 420 px floor is OpenPly's own choice
(`design decision`), set so the board never drops below ~55% of a square window's width.

Consequence for the near-square case: the coach card stays top-of-rail (A.1), the graph stays under the board, and
nothing about where feedback lives depends on the window being wide or tall — which is the point.

## Gaps and uncertainties

1. **chess.com narrow desktop web** — no official artefact. Inferred from the app order. `[unverified]`
2. **chess.com tablet app** — no official screenshot; Help Center only splits "Web" vs "app". Whether the iPad app
   keeps the portrait stack or adopts a rail is unknown. `[unverified]`
3. **Live chess.com DOM** — Game Review is behind login/premium, so no real board:rail pixel ratios. The 60/65 vs
   35/40 split is an eyeball estimate on the official screenshot [4].
4. **lichess.org live** — Cloudflare bot check blocked headless browsing; region order is taken from lila's own
   stylesheet [6] rather than a rendered page. The SCSS is authoritative for *order*, not for exact pixel widths at
   a given window size (those come from `$col2-uniboard-*` tokens I did not resolve).
5. **Lichess mobile app native shell** — whether the official app is a WebView over the same analyse page was not
   confirmed by an official statement. `[unverified]`
6. **Chessigma report screen** — `/report` returns "This page doesn't exist"; the report panel was read from the
   official product image [12] and the analysis board's measured DOM [13]. The step-by-step review screen (as
   opposed to the report tab) was not captured.
7. **chess.com video walkthroughs** — not reviewed. The Help Center articles plus the design announcement covered
   the same claims more precisely, and video frames are not citable line-by-line.
8. **NN/g percentages** are web-page reading measurements, not in-app panel measurements. Treat them as directional
   evidence for "top beats bottom", not as a predictor for a 320 px rail.

## Sources

[1] https://www.chess.com/news/view/game-review-design-update — "Game Review And Analysis Now Even More Fun And Helpful With Updated Design And New Features", chess.com news, 2024-07-25.
[2] https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?", Chess.com Help Center, page dated 2026-09-25.
[3] https://support.chess.com/en/articles/10328363-how-do-i-use-game-review-on-the-app — "How do I use Game Review on the app?", Chess.com Help Center, page dated 2026-09-25.
[4] https://downloads.intercomcdn.com/i/o/qzot1t7g/1511537582/d1d5f936a68c35b400fe99742fe7/image.png — official chess.com Help Center screenshot, 1337×936, alt "An image showing the Game Review screen on Chess.com with an arrow pointing to the Settings icon". Shows board left with vertical eval bar flush right; rail with coach bubble → eval graph → accuracy → classification table → "Start Review" at rail bottom. (Served with a signed expiry; if it 403s, open the article in [2] and read the image in place.)
[5] https://downloads.intercomcdn.com/i/o/qzot1t7g/1319570576/9d9d7c62eae4dc4f78ee49d5c77f/image.png — official chess.com app screenshot, 1170×2430, from [3]. Shows portrait order: header → coach bubble overlaying the board top (eval bar top-left) → board → horizontal move strip with side arrows → Hide/Best/Retry + green Next bottom-right. Companion full-screen shot in the same article: https://downloads.intercomcdn.com/i/o/qzot1t7g/1319550612/87da1d0b552c28467234bc3fe882/image.png (alt "Game review screen on the Chess.com mobile app").
[6] https://raw.githubusercontent.com/lichess-org/lila/master/ui/analyse/css/_layout.scss — lila `ui/analyse/css/_layout.scss`, master branch as fetched 2026-11-23. Defines the `board/gauge/tools/controls/under` grid areas per breakpoint and `---main-max-width: calc(100vh - header - controls)` for the single-column case.
[7] https://thechesscoach.netlify.app/guides/lichess-analysis-board-explained/ — "Lichess analysis board explained: every panel and button" (updated 2026-11-08). `[community]` secondary corroboration of the gauge / engine / move-list / graph arrangement.
[8] https://developer.apple.com/design/human-interface-guidelines/layout — Apple Human Interface Guidelines, "Layout", updated 2026-09-09. Size classes, reading order, macOS bottom-of-window warning.
[9] https://developer.android.com/develop/ui/compose/layouts/adaptive/window-size-classes — "Use window size classes", Android Developers. Breakpoint table (600/840/1200/1600 dp width; 480/900 dp height) and window-not-device framing.
[10] https://www.nngroup.com/articles/scrolling-and-attention/ — "Scrolling and Attention", Nielsen Norman Group, 2018-04-15. 57% above the fold, 42% in the top 20%, paragraph-position table.
[11] https://www.nngroup.com/articles/text-scanning-patterns-eyetracking/ — "Text Scanning Patterns: Eyetracking Evidence", Nielsen Norman Group, 2019-08-25.
[12] https://cdn.chessigma.dev/products/analysis/hero.webp — official Chessigma product image, alt "Chess game analysis report showing move grades and centipawn loss"; page https://www.chessigma.com/products/analysis. Shows the right panel: Report/Analysis/Moves/Settings tabs, accuracy at top, eval graph mid, grade counts bottom, playback controls at panel bottom; eval bar left of board; clocks above/below board.
[13] https://www.chessigma.com/tools/analysis — measured live 2026-11-23 at 1500×950 and 560×900 (headless Chromium, DOM bounding boxes). Board 734×734 at x=304 with a 380 px right panel at x=1098 on the wide viewport; board 522×542 at x=16 with the panel detail block at y=1026 on the narrow viewport.
