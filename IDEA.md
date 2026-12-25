# OpenPly
### Open-source chess intelligence. Understand your game. Own your progress.

> **Product vision (partially historical):** This document captures OpenPly's original product
> vision. The standalone desktop direction remains current, while sections describing **OpenSkak**
> as the browser extension (§3 and references in §4–§5) are historical: on `main`, OpenPly ships its
> own first-party browser extension (`extension/`) for Firefox and Chromium and keeps OpenSkak
> working as an optional client. See [README.md](README.md) and [docs/](docs/) for current behaviour.

## 1. Overview

**OpenPly** is a completely open-source desktop app for chess game review, analysis, performance
tracking and player intelligence.

Its purpose is to give chess players one place to import, review, analyze and understand every game
they play, whichever chess platform they use. It runs locally, keeps its data locally, and stands
completely on its own.

Traditional chess analysis tools mostly evaluate individual moves. OpenPly also builds a
comprehensive understanding of the player behind those moves.

It should answer questions such as:

- Why do I keep losing games?
- What are my biggest recurring mistakes?
- Which openings do I perform best and worst in?
- Am I better at attacking or defending?
- How well do I convert winning positions?
- Do I struggle with particular types of endgames?
- How do I handle the clock, and where does time pressure cost me?
- How does my performance change over time?
- What should I focus on to improve?
- What kind of chess player am I?

The ultimate goal is to turn a player's entire chess history into actionable insights that help them
become a better player.

**Core philosophy: Don't just review your games. Understand your chess.**

---

## 2. Core Principles

### Open source first

OpenPly is completely open source.

- Publicly available source code (AGPL-3.0-or-later, matching OpenSkak).
- Runs entirely on the user's own machine; no account, server or cloud is required.
- No mandatory subscriptions.
- No artificial restrictions on game imports, reviews or analysis depth.
- Transparent analysis methodology: every grade, accuracy figure and insight traces back to its
  inputs and a documented formula.
- User ownership and portability of data (PGN and open JSON exports).
- Community-driven development.

The project should be usable by individuals who want a personal chess analytics platform, as well as
by developers who want to contribute or build on top of it.

### Local and standalone

OpenPly is a desktop app, not a web service. Analysis runs with native engines on the user's
machine. It needs nothing else to work, including its browser extension.

### Platform agnostic

Players should not have to care where their games originate.

OpenPly supports multiple chess platforms and formats through a unified import system.

### Insights over raw statistics

Displaying a win rate or an accuracy figure is useful, but explaining what those numbers mean, and
what to do about them, is considerably more valuable.

OpenPly prioritizes meaningful, contextual insights over overwhelming users with statistics.

### Long-term improvement

Analysis becomes more valuable as more games are collected.

OpenPly continuously identifies patterns, recurring mistakes, improvements and weaknesses across a
player's entire chess history, and gives credit for progress, not only blame.

### Fair play

OpenPly never assists a player during a game. Anything computed while a game is in progress stays
sealed until the game is over (see §5).

---

## 3. OpenPly and OpenSkak

> **Historical note:** OpenPly now ships its own first-party browser extension (`extension/`) on
> `main` for Firefox and Chromium; OpenSkak remains an optional client rather than the sole browser
> extension.

OpenPly has a companion: **OpenSkak**, a Firefox extension. They are separate apps in separate
repositories. Each builds, ships and works without the other; together they work better.

| | OpenPly (desktop) | OpenSkak (browser extension) |
| --- | --- | --- |
| Role | The full product | The live bridge into chess.com, and a smaller version for people without OpenPly |
| Review | The most advanced review | A lighter review, used when OpenPly is absent or when the user prefers it |
| Analysis | All of it whenever reachable: deep, GPU, batch, during-game | Bundled WASM engine, only when OpenPly is absent |
| Archive | The archive of record | A recent cache when linked, a full archive when alone |
| Strength | Review, history, insights | Scouting and prep inside chess.com, game capture, entry points |

Analysis lives in OpenPly whenever possible. Keeping the heavy work out of the browser deepens the
analysis and lowers the risk of being flagged by a chess site.

### How OpenSkak fits into chess.com

- **No sidebar.** OpenSkak integrates into chess.com's own pages so it feels like part of the site:
  scouting beside the opponent, review entry points where chess.com places its own, and native
  styling throughout.
- **Premium popups.** An option removes chess.com's premium upsells and offers a review in their
  place. It opens in OpenPly when OpenPly is installed, otherwise in OpenSkak, or in OpenSkak when
  the user prefers that in options.
- **The bridge.** Finished games flow from OpenSkak into OpenPly's archive automatically, and an
  "Open in OpenPly" link (`openply://`) opens any game straight in the desktop review. The technical
  design is in [PLAN.md](PLAN.md).

---

## 4. Game Importing and Synchronization

A central feature is automatically collecting games from all supported chess platforms.

### Supported sources

Initial integrations:

- Chess.com
- Lichess
- OpenSkak (games pushed automatically by the extension)
- Custom PGN imports
- Direct PGN text input
- PGN file uploads
- OpenSkak archive exports (`openskak.games.v1`)

Potential future integrations:

- Other online chess platforms.
- Local chess applications.
- Chess databases.
- Additional sources through community-developed integrations.

### Automatic synchronization

Users can link their chess accounts and let OpenPly automatically import newly played games.

Expected functionality:

- Connect multiple accounts.
- Import historical games.
- Automatically detect and import new games.
- Periodically synchronize account activity.
- Prevent duplicate games. The same game arriving from an API, a PGN file and OpenSkak is stored once.
- Preserve original game metadata.
- Track the source of every imported game.
- Support multiple accounts belonging to the same player.

### Unified game database

Regardless of origin, every game is normalized into a consistent internal representation.

Store relevant information including:

- PGN and move history, with per-move clock times where the source provides them.
- Players and ratings.
- Result.
- Time control and its category.
- Opening and ECO classification.
- Date and time.
- Platform of origin.
- Game URL, where available.
- Color played.
- Game termination information.

Users can also manually edit metadata and organize their games with tags, collections and
favourites.

---

## 5. Game Review

The review is OpenPly's centrepiece. It is not a half measure: it must be complete, polished, and
better than what players pay for elsewhere.

### Parity and beyond

- **Visual parity with chess.com's Game Review.** It should feel immediately familiar to a
  chess.com user: a coach giving per-move feedback, classification icons on the board and in the
  move list, an eval bar, an evaluation graph, accuracy, an estimated game rating, key moments,
  best-move display and retrying mistakes.
- **More advanced.** It absorbs everything Chessigma's review has that chess.com's lacks, and
  anything else worth having from other reviewers.
- **Clean.** More features must not mean more clutter. The UI has to make sense at a glance.

### Move classification

The full classification set, researched thoroughly rather than just named: Brilliant, Great, Best,
Excellent, Good, Book, Inaccuracy, Mistake, Miss, Blunder, Forced, and any others the research finds
worthwhile. Each class is defined completely:

- its exact criterion and thresholds,
- its symbol, icon and colour,
- the coach feedback it produces,
- whether the better alternative is shown,
- whether the move can be retried,
- how it counts in the game summary.

Classification is deterministic and documented, and the same game gets the same grades in OpenPly
and OpenSkak.

### Time and the clock

Time control is first-class in the review. That covers correct time-control categories, time spent
per move, the clock over the course of the game, time trouble, and how time pressure relates to
mistakes. All of it appears both in the review and in long-term statistics, normalized per time
control category and increment.

### Layout

- **Portrait and landscape are both native layouts**, not one squeezed into the other. The window
  can be resized freely and the review adapts.
- **The coach's comment and feedback on the current move sit beside the board, where the eye
  already is.** They are never placed at the bottom of the screen.

### During-game analysis (optional)

To deepen reviews and remove waiting, OpenPly can analyse a game while it is being played, from the
moves OpenSkak relays. This feature is:

- **off by default**: an explicit opt-in toggle with a clear fair-play warning;
- **never shown during the game**: results stay sealed in OpenPly and become available only after
  the game has ended;
- run in the OpenPly desktop process, never inside the browser.

When the game ends, its review opens already analysed at full depth.

---

## 6. Analysis Engine

- Native UCI engines (Stockfish, and LC0 on GPU) with configurable profiles.
- Every result is stamped with the engine profile that produced it, so analyses from different
  engines or depths are never silently mixed.
- A two-pass backlog: a fast pass over the whole history, then a deeper refinement pass ordered by
  interest (recent games, losses, favourites, games behind an emerging insight).
- A durable job queue that survives restarts; the game currently open always takes priority.
- Background and overnight batch analysis.

---

## 7. Player Intelligence

Built on the whole archive, so it improves as games accumulate:

- Recurring mistakes and the kinds of positions they come from.
- Opening performance by colour, line and time control.
- Attacking vs defending, converting winning positions, and recovering from bad ones.
- Endgame types and results.
- Time management: where the clock goes, and what time pressure costs.
- Trends over time, with progress noticed and celebrated.
- A clear "what to work on next".

Every insight carries the games it is based on and can always answer "show me the games". A claim
needs a minimum sample size before it is presented as established.

---

## 8. Research and open questions

The review's details (classification criteria, the time-control model, review components, layouts
and chess.com integration points) are grounded in sourced research in [research/](research/) before
any UI is designed. Open architecture questions are listed in [PLAN.md](PLAN.md) §7.
