# Research wave 1: shared brief (read this first, once)

## Product context

Two separate, separable apps by one author (Alexander):

- **OpenPly**: a desktop app (Tauri 2: Rust core + TypeScript UI with the chessground board). It is
  the main product. It owns the game archive, runs all heavy engine analysis natively (Stockfish,
  LC0), and has the most advanced game review. It must stand completely on its own and must
  natively support **both portrait and landscape** window layouts.
- **OpenSkak**: a Firefox extension (repo at C:/Users/Alexander/Workspace/.projects/openskak, read-only
  for you). It is becoming the live bridge into chess.com: it integrates natively into chess.com's own
  pages (no sidebar), can replace chess.com premium upsell popups with "review in OpenPly" (or in
  OpenSkak when OpenPly is absent), and does scouting/opponent prep in-page. It ships a smaller
  review for users without OpenPly.
- Optional, off-by-default **during-game background analysis**: the engine analyses the live game
  while it is played so the post-game review is deeper and instant. Results are **never** shown
  until the game is over.

The author wants the review to have strong **visual parity with chess.com's Game Review** but to
be more advanced, absorbing everything **Chessigma's** review has that chess.com lacks ("I want it
all"). He considers the current OpenSkak review half-done. Explicit requirement: the coach
comment/feedback on the current move must NOT sit at the bottom of the screen.

## Rules for every research child

1. **Evidence or it did not happen.** Every factual claim carries a source: URL, plus a short
   verbatim quote copied from the page. If you cannot source a claim, mark it `[unverified]` and
   say why you believe it. Prefer official sources (support.chess.com, chess.com blog/news,
   lichess.org source code/docs, chessigma.com itself) over Reddit/forums. Forums are allowed as
   corroboration and must be labelled `[community]`.
2. Note the date of each source when it is visible. Features change; say when something may be stale.
3. Tools: web_search, web_extract, read_file, search_files, write_file, and a browser if you have
   one. Never log into anything, never submit forms, never create accounts. Do NOT use execute_code
   or any approval-gated tool (no human is present to approve, and a pending approval hangs ~5 min).
4. Write ONLY your own report file at the absolute path in your task. Create it early with the
   section skeleton and append/rewrite after each section, so the work survives if you are cut off.
   Do not create any other files, and never edit anything in the OpenSkak repo.
5. Do not paraphrase this brief back. Do not pad. Tables over prose where the data is tabular.
6. Image references: when a page shows a UI screenshot or icon that matters for visual parity,
   record the image URL and what it shows. Do not download images.
7. Finish within about 25 minutes of work. If a source is blocked (403, paywall, JS-only), try one
   alternative (another URL, search snippet, archive.org) and then move on, marking the gap.

## Report format (markdown)

```
# <Lane title>
Sources checked: <count>. Date: 2026-11-23.

## Findings
(lane-specific sections, tables preferred)

## Implications for OpenPly / OpenSkak
(concrete, numbered; what to build, where it goes in the UI)

## Gaps and uncertainties
(what you could not verify and why)

## Sources
[n] URL: title (date if known)
```
