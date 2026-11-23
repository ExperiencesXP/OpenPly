# R5 — Native chess.com integration without a sidebar: upsell surfaces, in-page anchoring, policy, and redirect UX

Sources checked: 19. Date: 2026-11-23.

Method note: nothing here comes from a logged-in session. chess.com's own Help Center articles, its legal pages and public route URLs carry the factual load; forum posts are marked `[community]`; OpenSkak's own code is quoted as the current state of the art. Where I describe DOM structure I say so explicitly and mark it `[inferred]`, because **OpenSkak's fixtures are synthetic hand-written models, not recordings of live markup** — `surfaces.json` says it outright: "every file is a SYNTHETIC hand-written regression model — never recorded live-site markup".

---

## 1. Premium surfaces a free user meets

### 1.1 The gate table (chess.com's own published limits)

From the Help Center's membership comparison, dated **July 21, 2026** [1], and the puzzles article, **September 4, 2026** [3].

| # | Surface | Route / page (evidence) | Trigger | Published wording (verbatim) | Tier that removes it |
|---|---|---|---|---|---|
| 1 | Game Review CTA on the post-game modal | `/game/...` post-game; "green 'Game Review' button on the game over pop-up message as well as on the right side of the screen" [2] | Every finished game, both places | "1 full game review analysis per day" [1] | Platinum: "UNLIMITED game review and analysis" [1] |
| 2 | Review quota-exhausted wall | same screen, second visit same day | 2nd review of the day | `"You've used your free Game Review for the day."` [12] `[community]` — quoted identically in four separate threads, 2022–2024 | Platinum |
| 3 | Move / coach explanations | inside Game Review | opening a review as a free user | Diamond: "Unlimited Game Review PLUS get coach explanations on all of your moves!" [1] | Diamond |
| 4 | Insights | Train → Insights menu [4]; app route `/insights` `[inferred]` | first visit, any free account | "This feature is a powerful tool available to Diamond members" [4] | Diamond |
| 5 | Opening Explorer depth | `/analysis/explorer` [17] | 5th move of any line | "look at the first 4 moves of any opening" [1] | Gold: "Unlock full use of opening explorer, look any number of moves deep! Use opening explorer to explore your own games!" [1] |
| 6 | Game Explorer / own-game archive search | `/games/archive` [16], `/games/archive/{user}` | archive filtering by opening/opponent | listed under Gold in [1]; gating of the explorer panel itself `[unverified]` | Gold |
| 7 | Cloud Analysis | inside Self Analysis; "computer chip icon ('Run Cloud Analysis')" [2] | pressing the chip icon | "Cloud Analysis is available with a Diamond membership." [2] | Diamond |
| 8 | Rated puzzles | `/puzzles` — "click 'Puzzles' from the left-side menu" [3] | 4th puzzle of the day | "3 puzzles per day, plus one Puzzle Rush and one Battle each day." [3] | Any premium |
| 9 | Puzzle Rush | same Puzzles page [3] | second Rush of the day | "five times on your first day, then once each per day after that" [1]; FAQ: "Basic members receive one free Puzzle Rush each day." [3] | Any premium |
| 10 | Puzzle Battle | same page [3] | second Battle of the day | "3 puzzles per day, plus one Puzzle Rush and one Battle each day." [3] | Any premium |
| 11 | Lessons | `/lessons` | 2nd lesson of the day | "you get one additional Lesson of your choice per day" [1] | Gold: "UNLIMITED access to all lessons" [1] |
| 12 | Bots roster | `/play/computer` `[inferred]` | scrolling past the free set | "choose from 20+ distinct personalities" [1] vs "Access all 100+ computer personalities" [1] | Gold |
| 13 | Endgames / Drills | `/practice` | opening a locked section | "access the first position in each section under the 'practice' tab" [1]; "All Drills unlocked" / "All Endgames positions unlocked" are Gold [1] | Gold |
| 14 | Videos / Library | ChessTV, video library | any video | "UNLIMITED access to our huge video library" [1] | Gold |
| 15 | Tablebase panel | Analysis, ≤7 pieces [5] | position with 7 or fewer pieces | "The Tablebase is available in Analysis whenever there are seven or fewer pieces" [5]; **premium gating is not stated in that article** | `[unverified]` |
| 16 | Ads | site-wide, free tier | every page load | Gold's selling point is literally "NO ADS" [1] | Gold |
| 17 | Membership page itself | `/membership` [11] | any "Upgrade" click | "Choose a plan for after your 7-day free trial"; "Most Popular"; "All Premium Plans Include: Endgames, Daily Puzzle Explanations, Video Library, Opening Explorer, Custom Flair, Drills, and Time-out Protection for Daily Games." [11] | — |

Two published facts matter more than any popup wording:

- **A previously-generated review is free to reopen.** "Viewing a previously generated Game Review doesn't count against your daily free Game Review limit." [2] Any replacement that charges the user a second time for the same game is worse than the thing it replaces.
- **Free members still see Accuracy, classifications and Self Analysis** — the wall is over *unlimited* review, not over review existing: "Free members can still use Game Review to see key insights like Accuracy, move classifications, and Self Analysis. However, unlimited Game Review and some advanced analysis features require a Premium membership." [2] So the honest replacement sells depth and breadth, not "we give back what they took away".

### 1.2 The gates as mechanisms

The seventeen surfaces cluster into four mechanisms, each needing a different handler:

| Mechanism | Example surfaces | Handler that fits |
|---|---|---|
| Hard daily quota on an action the user initiated | 1, 2, 8, 9, 10, 11 | Replace with a local equivalent that has no quota |
| Tier-locked route (the page *is* the paywall) | 4 Insights, 5 explorer depth | Route-level add: mount our page beside theirs, never blank the route |
| Locked item inside a list | 12 bots, 13 sections, 14 videos, 15 tablebase | Suppress the lock badge only if we can offer ours; otherwise leave it |
| Ambient nag | 16 ads, trial bars, "Upgrade" top-bar chips | Ungated suppress — nothing paid sits behind it |

---

## 2. What OpenSkak covers today, and what is missing

Read once each: `features.md`, `surfaces.json`, `src/content/surfaces.ts`, `src/content/registry.ts`, `src/content/tokens.ts`.

### 2.1 Registry reality: 7 rules, not 21 surfaces

`surfaces.json` ships seven rules. Coverage against the 21-surface inventory in `features.md`:

| features.md # | Surface | Registry rule | Verdict |
|---|---|---|---|
| 1 | Game Review button / post-game CTA | `game-review-entry` (replace → `review.html?gameId=`) | **Covered** |
| 2 | Move Explanations | `move-explanations` | **Covered** |
| 3 | Review quota-exhausted modal | `review-quota-exhausted` | **Covered** |
| 4 | Insights route | `insights-route` (route-level, `viaRoute`) | **Covered** |
| 5 | Opening Explorer depth cap | `opening-explorer-depth` | **Covered (route match only)** — no in-board depth trigger |
| 19 | Ad slots | none | **Missing** |
| 20 | Trial interstitials / nags | `trial-interstitial` (text `"free trial"`) | **Partial** — one string, not a class of nags |
| 7 | Tablebase panel | none | **Missing** |
| 8 | Cloud Analysis | none | **Missing** |
| 9 | Rated puzzles | `puzzle-daily-limit` → **redirects to lichess.org**, does not replace | **Partial / off-brand** |
| 10 | Puzzle Rush | none | **Missing** |
| 11 | Custom Puzzles (themes) | none | **Missing** |
| 12 | Puzzle Battles | none | **Missing** (matchmaking-dependent, out of scope) |
| 13 | Daily puzzle explanation video | none | **Missing** |
| 14 | Bots count gate | none | **Missing** (V2 local engines) |
| 15 | Lessons | none | **Missing** (redirect-only anyway) |
| 16 | Videos / Library | none | **Missing** (not replaceable) |
| 17 | Endgame drills | none | **Missing** (V2) |
| 18 | Board/piece themes | n/a — solved by theme packs | **Covered elsewhere** |
| 6 | Game Explorer / archive search | none | **Missing** |
| 21 | Simuls, variants, classroom | none | Deliberately out |

**5 of 21 covered, 2 partial, 14 missing.** The five covered ones are all review-adjacent, which is where the product's value concentrates — but a free user meets puzzles and the explorer far more often than they meet Game Review.

### 2.2 The scouting hole is structural, not accidental

`registry.ts` whitelists seven extension pages:

```
ALLOWED_EXTENSION_PAGES = ["review.html","insights.html","explorer.html",
                          "archive.html","time.html","scout.html","settings.html"]
```

`scout.html`, `time.html` and `archive.html` are whitelisted destinations with **zero rules in `surfaces.json` pointing at them**. The capability exists inside the extension; no in-page surface ever offers it. That is exactly the sidebar-shaped gap: scouting is reachable only by opening the extension's own page, i.e. through a sidebar/toolbar entry point, which is the thing that must disappear.

### 2.3 What the engine already gets right

- **Four actions, one of them wrong for the new case.** `surfaces.ts` implements `replace`, `suppress`, `redirect`, `augment`, with the comment `redirect — explicit-gesture consent only, never automatic navigation`. There is **no `handoff` action**, so nothing can currently open the OpenPly desktop app.
- **"Never suppress without the alternative" is enforced in code**, not by convention: `// Refuse to leave the user stuck: no alternative, no suppression.` A gated `suppress` with no resolvable target is refused and surfaced in `applied[].refused`.
- **Premium users are never downgraded**: `const effectiveMode = options.premium ? "augment" : options.mode;` — a paying user gets our panel *added*, never their paid surface hidden.
- **Live play is fenced**: `if (live) { if (rule.action !== "suppress" || gateIsPresent(rule)) { … refused: "live-play" } }`, with `LIVE_ROUTE = /^\/(?:play|live)(?:\/|$)/` and `GAME_ROUTE = /^\/game\/(?:live\/|daily\/)?(\d{4,20})(?:\/|$)/`. Only ungated noise suppression may run during a game.
- **Target hygiene**: `resolveTarget` refuses anything that is not a known extension page or an allowlisted `https` host (`DEFAULT_REDIRECT_HOSTS = ["lichess.org","www.lichess.org"]`), and refuses `javascript:`, embedded credentials, and remote targets for `replace`. This is the gate that must be widened deliberately for OpenPly.
- **Bundled-only registry**: no remote update channel, so a rule change is an AMO review rather than a hot patch. Good for trust, slow for breakage — plan a release cadence, because chess.com's DOM does move.

The `puzzle-daily-limit` rule is the one design smell: it *redirects out of chess.com to Lichess* for a feature OpenSkak could host locally. That is a sidebar-era shortcut, and it is the wrong first impression for a product that claims to live inside chess.com.

---

## 3. In-page integration points, replacing the sidebar

**Evidence discipline for this section.** All placement is `[inferred]` on top of routes and screens chess.com documents publicly. I did not log in; I have no live DOM for a logged-in page; OpenSkak's fixtures are synthetic. Documented facts are marked as such; my inference about where a panel could sit is marked `[inferred]`.

### 3.1 Anchors that are documentedly real

| Anchor | Documented evidence | What it is |
|---|---|---|
| Post-game modal | "you'll see a green 'Game Review' button on the game over pop-up message as well as on the right side of the screen" [2] | A modal that already exists and already carries a CTA — the highest-intent moment in the product |
| Right rail beside the board | same sentence [2] | A persistent column; also where post-puzzle stats live: "you may see a stats panel on the right side of the screen" [3] |
| Username hover card | "You can report someone by hovering over their username and clicking the (!) icon" [8] | Every username site-wide already opens a panel on hover — the natural host for opponent scouting |
| Game archive list | `/games/archive`, `/games/archive/{user}?gameType=live` [16] | Rows of past games, one row per game |
| Member profile | `/member/{username}` | Public profile; Insights are "visible to all members by default, anyone can look at your profile and see them" [4] |
| Analysis / Explorer | `/analysis/explorer` [17]; Analysis page [5] | Board + engine + explorer panel |
| Game page | `/game/{id}` [15] `[community]`; OpenSkak's own `GAME_ROUTE` accepts `/game/live/{id}` and `/game/daily/{id}` | Board + move list + clock, during and after the game |

One caveat that shapes all selector work: a third-party fair-play extension author reports that chess.com "moved player taglines into Web Components … and changed live routes to `/game/{id}` and `/play/online`" [15] `[community]`. If player info lives in custom elements, tag-based anchors (`span`, `p`) will miss and `aria-label` / `data-test-*` fallbacks become load-bearing. The registry is already built for this — semantic anchors only, `[class` and `[id` are in `SELECTOR_FORBIDDEN`, "selectors are ordered fallbacks" — so no schema change is needed, but every new rule needs three or four real fallbacks, not one.

### 3.2 Scouting, placed

The four scouting questions (opponent opening tree, time-trouble tendency, record against your repertoire) map onto five placements, ordered by how well they respect the moment:

| # | Placement | Screen state | Content | Why here |
|---|---|---|---|---|
| S1 | **Opponent card, live game** | Board visible, clock running | *Time-trouble only*: average seconds/move over their last 30 games, share of moves under 10s, flag rate | The one scouting fact that is both legal and useful mid-game, and it is about the clock, not the position. Zero chess-content leakage. |
| S2 | **Post-game modal** | Game over | Opening tree, "you are 3–7 in this line", blunder rate | Highest intent, zero fair-play exposure, same modal §1 already targets |
| S3 | **Member profile page** | Visiting an opponent before or after | Full dossier: repertoire, time management, results vs your openings, "prep for next game" | A profile page exists *for* looking at a player; a panel is additive, not intrusive |
| S4 | **Archive list rows** | Browsing your own games | Per-row "review" and "scout this opponent" | Turns a passive list into the main repeat surface |
| S5 | **Pre-game / matchmaking** | `/play/online`, waiting for a pair | Nothing automatic; only a click-to-open card when the opponent is already known | Matchmaking pairs you with a stranger, so a dossier is only possible for challenges and rematches. Do **not** build "scan every opponent on arrival": that behaviour reads as assistance even when it is not. |

Deliberate omission: **no in-game opening tree, no repertoire win-rate, no eval** while a game is live. §4 is why, and it is not a soft reason.

### 3.3 Review entry points

The review entry belongs where chess.com puts its own and nowhere else, so the user never sees two CTAs — an intent the registry already states: "When this rule offers, the legacy content entry stands down so the user sees one CTA, never two."

| Entry point | Placement | Fires when |
|---|---|---|
| Post-game CTA | Replace the green button, same geometry | Game just ended |
| Right-rail button | Beside theirs on the review screen | User is already in review and wants depth |
| Archive row | Per-row action | User browsing history |
| Explorer / analysis panel | "Review the games behind this line" | User is studying an opening |

---

## 4. Policy constraints — quoted, not softened

### 4.1 Fair Play Policy (last updated **March 25, 2026**) [6]

> "Do not use chess engines, software of any kind, bots, plugins, browser extensions, or any tools that analyze positions during play. We can detect if you are using any of these programs."

> "Do not perform any automated analysis or “blunder checking“ of your games in progress."

> "You may use Opening Explorer or other books in Daily chess only (not in Online / Live play)."

> "All of your moves must be your own."

> "Do not use tablebases or any other resources that show the best move (in both Online and Daily chess)."

Enforcement, same page:

> "if we determine or suspect that you have violated our Fair Play Policy in any way, then we may close your account and label it publicly closed for Fair Play violations."

> "We also reserve and maintain the complete right to take any action that we may deem appropriate in response to violations or suspected violations"

The one carve-out, same page:

> "This Fair Play Policy applies to your use of our Services; however, it does not apply to your games that are not against other users, such as in the game mode versus Chess.com computer (i.e., non-human, virtual) “bots“."

### 4.2 User Agreement (last updated **March 25, 2026**) [7], §4(C) User Conduct

> "use automation software (bots), hacks, modifications (mods) or any other unauthorized third-party software designed to modify the Services"

> "use any robot, spider, site search/retrieval application, or other manual or automatic device or process to retrieve, index, “data mine,“ or in any way reproduce or circumvent the navigational structure or presentation of the Services or its contents"

> "duplicate, decompile, reverse engineer, disassemble or decode the Services (including any underlying idea or algorithm), or attempt to do any of the same"

> "access or use the Services in any way not expressly permitted by this Agreement"

§4(D), separately:

> "You may not use automated or artificial intelligence (AI) tools to access, scan, scrape, data mine, copy, or use the materials or content in the Services; for the purpose of developing training, or improving an AI model, machine-learning system, dataset, or competitive product or service."

§2(D) licence limits — note this is about the *game record*, not the UI:

> "does not include any right to: (a) sell, resell or use it commercially; (b) hide, delete, modify or otherwise make any derivative uses of the UGA, or any portion thereof"

### 4.3 What chess.com publishes about detecting extensions

- Trust & Safety page, updated **Aug 25, 2026** [8], repeating the Fair Play list including "We can detect if you are using any of these programs", plus: "The cheat detection system that we've developed and maintained for more than 10 years detects suspicious play based on over 100 gameplay factors, and auto-bans players when a combination of these factors … determines a performance to be extremely improbable", and "about 85%" of closures happen "without the need for a human to review the case".
- Fair Play team blog, **Jul 17, 2025** [9], on extensions specifically:

  > "We're also excited about the progress we continue to make in our continuous battle with malicious browser extension users. We detected a few additional extensions over the past couple months and continue to decrease the amount of malicious extensions that cheaters are able to get their hands on."

- A player-written blog hosted on chess.com [13] `[community]` claims "The site can detect if you are switching tabs, losing focus on the window, or using specific browser extensions." Not official; consistent with the above; treat as unconfirmed.

### 4.4 Mozilla Add-on Policies (last update **Oct 20, 2026**) [10]

Clauses that bite this design:

> "“Unexpected” features are those that are unrelated to the add-on's primary function, and are not clearly indicated by the add-on name or description. This may include features that impact user privacy or security, make unexpected changes to web content…"

> "The features must be “opt-in”, meaning the user has to take non-default action to enact the change. … The permissions prompt shown when installing an add-on does not alleviate the need for an opt-in."

> "Add-ons with the sole purpose of promoting, installing, loading or launching an outside website, application or add-on are not permitted."

> "An add-on injecting advertising into web page content must clearly identify the injected content as originating from the add-on."

> "Modifying web content or facilitating redirects to include affiliate promotion tags is not permitted."

> "Leaking local or user-specific information to websites or other applications (e.g. through native messaging) is prohibited."

> "Add-ons must not load remote code for execution." / "Add-ons must not relax web page security headers, such as the Content Security Policy."

> "Add-ons must only request those permissions that are necessary for them to function."

### 4.5 Plain assessment of the planned during-game background analysis

The plan: optional, off by default, engine analyses the live game, results sealed until the game ends, computation in the separate OpenPly desktop process.

Applied without softening:

1. **The prohibition is on analysing positions during play, not on where the CPU sits.** "Do not use chess engines, software of any kind … or any tools that analyze positions during play" [6] carries no locality qualifier. A separate desktop process is still "software of any kind" and it is still analysing positions "during play". Running it outside the browser does not move the activity outside the sentence; arguing otherwise is arguing about detection, and the policy already answers that — "We can detect if you are using any of these programs."
2. **"Sealed until the end" is a mitigation, not an exemption.** Sealed output cannot influence a move, which is the harm targeted, and "Do not perform any automated analysis or 'blunder checking' of your games in progress" [6] points at the same harm. But the first clause is written unconditionally, and chess.com reserves the right to act on *suspicion*: "if we determine or suspect that you have violated our Fair Play Policy in any way" [6]. A sealed process they cannot observe is, from their side, indistinguishable from an open one.
3. **The detection surface is not zero, and Mozilla squeezes from the other side.** During-game analysis requires the extension to read the live board and ship position data out of the page to another process. Mozilla names that pattern: "Leaking local or user-specific information to websites or other applications (e.g. through native messaging) is prohibited" [10]. Making it opt-in satisfies Mozilla §1.1; it does not satisfy chess.com §1.
4. **Where it is unambiguously fine:** against bots — "it does not apply to your games that are not against other users, such as in the game mode versus Chess.com computer … 'bots'" [6] — and after the game, on any finished game. No clause of the Fair Play Policy reaches post-game analysis, and the entire OpenPly review depends on that being true.
5. **Verdict.** *Live game, human opponent: prohibited by the plain text of the Fair Play Policy, and likely prohibited as a data path by Mozilla policy, regardless of sealing or process separation.* *Live game, bot opponent: permitted by the carve-out.* *After the game: permitted.* Moving the analyser to the instant the result is known costs seconds of latency, not the feature.
6. **Shipping it anyway is shipping an account-ban risk.** Off-by-default reduces exposure; it does not change what the user is doing when they turn it on. If it ships, gate it to bot games by default, and have the UI say — in those words — that chess.com prohibits this in games against people. The alternative that keeps the product promise is "analysis that starts the instant the mate lands and is ready before the user clicks", which the user cannot distinguish from the sealed version.
7. **Modifying the page at all is a live question, but a narrower one.** §4(C) forbids "unauthorized third-party software designed to modify the Services" [7]. That clause plainly reaches engine assistance and game manipulation; whether it also reaches *hiding an upsell modal and adding a button* is not settled by any text chess.com publishes. What is settled is that they do not license it — the licence grant excludes derivative uses of the game record [7 §2(D)]. Practical read: UI-level augmentation is done universally by ad blockers and accessibility extensions, and the enforcement energy in [8] and [9] is aimed at chess-assistance extensions. That distinction has to be visible in the product: OpenSkak's injected UI is labelled, never pitches, and never touches the board.

---

## 5. Redirect UX and visual parity

### 5.1 What exists

`surfaces.ts` mounts a shadow-root panel with a title, one line of detail and one action:

- external target: `"This screen is limited on this site. You can continue elsewhere — nothing opens until you choose."` + anchor "Opens in a new tab after you click."
- local target: `"The same review is available locally, with your own engine and archive."` + button "Open OpenSkak review" / "Open OpenSkak insights" / "Open OpenSkak explorer", status "Opens in a new tab."

Label choice is string-matched on the rule id (`rule.id.includes("insight")` → "Open OpenSkak insights", and so on) — the exact seam where "Open in OpenPly" has to slot in.

### 5.2 The destination setting

Missing today: `resolveTarget` accepts only `*.html` extension pages or `https` on an allowlist. Nothing can express "the desktop app". Minimal, explicit additions:

```
action: "handoff",  target: "openply:review?gameId={gameId}"
```

`resolveTarget` gains `kind: "handoff"` behind a new allowlist (`HANDOFF_SCHEMES = ["openply:"]`), refusing embedded credentials, any parameter other than `gameId`, and refusing handoff on live-gated rules. Resolution happens at click time, not at match time:

| Setting | If OpenPly is present | If OpenPly is absent |
|---|---|---|
| `prefer: "best"` (default) | OpenPly deep link, app focuses that game | OpenSkak `review.html?gameId=` in a tab |
| `prefer: "openply"` | OpenPly; if the handoff is not acknowledged within ~1.5s, fall back to OpenSkak and say so | OpenSkak, with a persistent "install OpenPly for full review" line |
| `prefer: "openskak"` | OpenSkak always; OpenPly offered as a secondary link | OpenSkak |

Presence detection must not be a network probe, and a custom-protocol launch cannot be reliably observed from a content script. Workable versions: the extension records a handoff timestamp and treats "no acknowledgement" as absence, or the desktop app registers once and the extension reads a local flag. Either way, **the user's click is the only thing that navigates** — the existing rule stands (`redirect — explicit-gesture consent only`).

Two policy constraints land squarely on this setting: the panel must be visibly labelled OpenSkak ("must clearly identify the injected content as originating from the add-on" [10]), and the extension must not exist "with the sole purpose of promoting, installing, loading or launching an outside website, application or add-on" [10]. So review, insights and scouting must stay fully usable without OpenPly — they are, by design; keep it that way in the copy.

### 5.3 Visual parity mechanics, as built in `src/content/tokens.ts`

Read once. The approach is sampling, not hand-theming:

- 13 role tokens, each an **ordered candidate list** of the page's own custom properties, projected onto `--os-*`: `--os-bg` ← `--color-bg-default` / `--color-background` / `--bg-color`; `--os-surface` ← `--color-bg-secondary`; `--os-primary` ← `--color-primary`; `--os-board-light` ← `--color-board-light`; `--os-board-dark` ← `--color-board-dark`; plus border, text, muted text, link, highlight, danger, elevated, on-primary.
- Three derived tokens: `--os-theme-color` (from `meta[name="theme-color"]`), `--os-color-scheme` (from the computed `color-scheme`), `--os-font` (from `--font-family-default` / `--font-default` / `--font-family`, falling back to the element's computed `font-family`).
- Every sampled value is sanitised against a whitelist — `url(`, `expression(`, `javascript:`, `@import`, `var(`, `;`, braces and `!important` are rejected; values capped at 120 characters. If every candidate fails, a hardcoded palette takes over: dark `#302e2b` background, `#262522` surface, `#81b64c` primary, board `#eeeed2` / `#769656`. Those are chess.com's dark-theme values, so the fallback is indistinguishable from the real thing.
- Nothing else is read from the page: the file's header states "no text, no URLs, no identifiers."
- Injected UI lives in a shadow root (`createShadowMount`), so page CSS cannot leak in and ours cannot leak out.

The pattern is right and already done. The gap is not the token layer — it is that there is **almost no chrome to apply it to**: a surface today is a two-line card with one button. Parity means matching chess.com's modal anatomy — title bar, wide illustration region, body copy, primary green button, secondary text link — not just the colours. Fonts are inherited from the page through `--os-font`, which is correct and better than hardcoding a webfont name; chess.com's actual typeface is `[unverified]` (no official statement found), and a hardcoded guess ages badly.

---

## Implications for OpenPly / OpenSkak

1. **Add a `handoff` action and an `openply:` scheme allowlist to `registry.ts`.** Without it, "review in OpenPly" is unimplementable and the destination setting has nothing to point at. Refuse handoff on live-gated rules in the same place `refused: "live-play"` already lives.
2. **Ship a destination preference with three states and a real fallback.** `best` / `openply` / `openskak`; silent failure to OpenSkak is worse than a visible "OpenPly didn't answer, opened your review here".
3. **Wire the three orphan pages.** `scout.html`, `time.html`, `archive.html` are whitelisted and unreachable. Every placement in §3.2 becomes a rule pointing at `scout.html` — that single change converts the sidebar into page furniture.
4. **Build the opponent card (S1) as the flagship in-page surface.** Hover-card and profile anchors, clock-only content during live games, full dossier after. Highest repeat use, zero fair-play exposure.
5. **Make the post-game modal the single CTA.** One card, chess.com's geometry, "Review in OpenPly" (or OpenSkak), replacing the green button in place. Never a second button beside theirs; the stand-down logic already exists — keep it.
6. **Replace the `puzzle-daily-limit` Lichess redirect with a local surface**, and do the same for Puzzle Rush once the Lichess CC0 DB lands. Sending a chess.com user to a competitor is the sidebar-era answer.
7. **Keep the live-play fence exactly as it is, and extend it to the analyser.** Today it refuses everything gated during live play; the during-game analyser must be refused by the same fence for human games, with the bot carve-out written as an explicit condition rather than a default someone can flip.
8. **Put the coach feedback beside the board, in the rail.** The brief's requirement matches chess.com's own pattern: [2] documents the coach speech bubble inside the review UI, not a bottom-of-screen strip.
9. **Label every injected surface OpenSkak and keep everything usable without OpenPly.** Both are Mozilla policy requirements and both are cheap.
10. **Do not build during-game analysis for human games.** Build "analysis that starts the instant the result is known" instead — indistinguishable to the user, and their account is not at risk.

## Ranked integration-surface plan for OpenSkak v-next

Ranked by (frequency of encounter × policy safety) ÷ effort. "Policy" = exposure under §4. Effort: S ≈ under a day, M ≈ days, L ≈ a sprint or more.

| Rank | Surface | Anchor | Action | Policy | Effort | Why this rank |
|---|---|---|---|---|---|---|
| 1 | Post-game review CTA, replaced in place | Post-game modal + right rail | replace → `review.html` or `openply:` | None (game over) | S — rule exists, add handoff | Highest-intent moment, half-built already, zero risk |
| 2 | Review-quota wall → "review here, unlimited" | Second-review modal | replace + gated offer | None | S — rule exists | The most resented gate on the site; the copy writes itself |
| 3 | Opponent card: clock dossier after the game, clock-only in-game | Username hover card, profile | augment → `scout.html` | None post-game; low in-game (clock data) | M | Converts the sidebar into furniture; safe in both states |
| 4 | Archive row actions: review + scout | `/games/archive` rows | augment | None | M | Turns a passive list into the main repeat surface |
| 5 | Opening explorer depth, replaced by our own explorer | `/analysis/explorer` | replace (route) | None (study, not play) | M | Large free-tier pain, and the explorer is planned anyway |
| 6 | Puzzle daily-limit → local puzzles (kill the Lichess redirect) | `/puzzles` | replace (was redirect) | None | L — needs the CC0 DB | High frequency; currently the worst UX in the product |
| 7 | Insights route → our insights | Train → Insights | replace (route, already) | None | S — rule exists | Cheap win; the page already exists |
| 8 | Ad slot suppression | site-wide | suppress (ungated) | None (nothing paid hidden) | S | Enormous frequency, trivial effort |
| 9 | Puzzle Rush local mode | `/puzzles/rush` | replace | None | M | Second-most-used gated feature after review |
| 10 | OpenPly handoff for deep review, with fallback | same as 1 and 2 | handoff + setting | None | M — new action, detection | Feature-completing, not feature-creating |
| 11 | Tablebase panel | Analysis, ≤7 pieces | augment | None | S (Lichess API) | Small, visible, cheap |
| 12 | Bots count gate | `/play/computer` | defer to V2 local engines | **Bot games are carved out** [6] | L | The one place during-game help is permitted — and the reason to build bots first |
| 13 | Lessons / videos / drills | `/lessons`, library | redirect only; do not fake a replacement | None | S | Not replaceable; pretending otherwise costs trust |
| 14 | During-game sealed analysis, human games | `/game/{id}` | **do not ship as default; bot-gated only** | **Prohibited** [6] | — | Not an entry so much as a stop sign |

## Gaps and uncertainties

- **No logged-in DOM was observed.** Every placement in §3 is `[inferred]` from documented screens and routes. The selectors for the hover card, the archive row and the post-game modal are unknown, and OpenSkak's fixtures are synthetic by policy so they cannot supply them. Real selector work needs a logged-in capture session, which this lane was forbidden to do.
- **Exact upsell copy is only partly published.** "You've used your free Game Review for the day." is `[community]` (four chess.com forum threads, 2022–2024); chess.com publishes no article containing its own modal copy. Modal titles, button labels and the Diamond-upsell body remain unquoted and may have changed since 2024.
- **Insights route path unconfirmed.** The menu path is documented ("Hover over 'Train' in the left-side menu and click on 'Insights'" [4]); `/insights` is my inference, and `surfaces.json` matching `/insights*` suggests the author made the same one.
- **Tablebase gating unverified.** [5] describes the feature (≤7 pieces, in Analysis) but states no membership requirement. `features.md` lists it as premium; I could not confirm.
- **`/game/{id}` route evidence is third-party.** The only source naming both `/game/{id}` and `/play/online` is a GitHub README [15] `[community]`, plus OpenSkak's own regex. chess.com documents neither path in the articles I read.
- **Web Components.** If player taglines are custom elements [15], tag-based anchors will miss and `aria-label` / `data-test-*` fallbacks become load-bearing. Untested against the live site.
- **OpenPly handoff detection is unsolved here.** I found no evidence on how a Firefox content script can reliably detect that a desktop app handled a custom scheme. §5.2 options are design sketches, not verified behaviour.
- **No legal reading.** §4 is a quotation exercise. Whether "modify the Services" reaches UI augmentation is genuinely unsettled by chess.com's own text, and I have not consulted a lawyer.
- **Mozilla policy is mid-change.** [10] carries the banner "Mozilla is updating Add-on Policies on Dec 1, 2026", with a preview for that date; section numbering may shift within a week of this report.

## Sources

1. https://support.chess.com/en/articles/8562418-what-does-each-level-of-premium-membership-get-me — "What does each level of premium membership get me?" (July 21, 2026)
2. https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?" (September 25, 2026)
3. https://support.chess.com/en/articles/8608686-how-do-puzzles-work-on-chess-com — "How do Puzzles work on Chess.com?" (September 4, 2026)
4. https://support.chess.com/en/articles/8708925-what-is-insights-on-chess-com — "What is Insights on Chess.com?" (January 27, 2026)
5. https://support.chess.com/en/articles/8708949-how-can-i-view-the-tablebase-on-chess-com — "How can I view the tablebase on Chess.com?" (June 24, 2025)
6. https://www.chess.com/legal/fair-play — "Fair Play Policy" (last updated March 25, 2026)
7. https://www.chess.com/legal/user-agreement — "User Agreement" (last updated March 25, 2026)
8. https://www.chess.com/cheating — "Cheating And Fair Play On Chess.com" (updated Aug 25, 2026)
9. https://www.chess.com/blog/FairPlay/fair-play-update-may — "Fair Play Update - May 2025" (updated Jul 17, 2025)
10. https://extensionworkshop.com/documentation/publish/add-on-policies/ — "Add-on Policies", Firefox Extension Workshop (last update Oct 20, 2026; Dec 1, 2026 revision announced)
11. https://www.chess.com/membership — plan comparison page, snippet-level extraction (no visible date)
12. https://www.chess.com/forum/view/help-support/game-review-doesnt-work — thread quoting "You've used your free Game Review for the day" (Jan 21, 2023) `[community]`; corroborated by three further chess.com threads 2022–2024
13. https://www.chess.com/blog/Alexander-PC/how-chess-com-catches-cheaters-a-look-inside-the-worlds-most-advanced-fair-play-system — player-written blog `[community]`
14. https://www.chess.com/article/view/chesscom-features — "The Complete Guide To Chess.com Features" (updated Oct 29, 2026), snippet-level only
15. https://github.com/prob1st/chess-sentinel — README on `/game/{id}` and `/play/online` routes and the Web Components migration `[community]`
16. https://www.chess.com/games/archive — games archive (login wall on the bare URL; `/games/archive/{user}` is public)
17. https://www.chess.com/analysis/explorer — "Chess Opening Explorer & Database"
18. https://support.chess.com/en/articles/8615183-what-is-the-game-explorer — "What is the Game Explorer?" (July 30, 2025), snippet-level
19. C:/Users/Alexander/Workspace/.projects/openskak — `features.md`, `surfaces.json`, `src/content/surfaces.ts`, `src/content/registry.ts`, `src/content/tokens.ts`, `src/content/entry.ts` (read 2026-11-23, current working tree)
