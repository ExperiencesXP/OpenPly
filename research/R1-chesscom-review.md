# R1 — chess.com Game Review: complete sourced inventory

Sources checked: 22. Date: 2026-11-23. All chess.com help-center pages cited were last updated 2025–2026 (dates noted per source); feature behaviour changes fast, and several 2026 items are web-only.

## Findings

### 1. Entry points and the review flow

| Step | What happens | Source |
|---|---|---|
| After the game ends | "you’ll see a green 'Game Review' button on the game over pop-up message as well as on the right side of the screen" | [1] |
| Alternate entry | From archive/history: "you can still find the Game Review button by scrolling down on the move list"; "Just click the Review link" on the Archive page. Also works on other people's games | [12] |
| Entry from events | "Added a Game Review button to the game-over screen in events. (Web · March 19, 2026)" | [14] |
| Screen 1 | "Game Review Highlights screen, showing various statistics and analyses about the game" — the summary/report card; on mobile there is no board yet | [1][2] |
| Screen 2 | "If you click the Start Review button, Game Review's virtual coach will take you through the game's key moments" | [12] |
| Quick analysis vs full review | The game-over modal "runs a quick version of Game Review on your device"; the full review "is processed on our servers" and can reclassify moves | [4] |

Parity consequence: the summary ("Highlights") and the stepper are **two distinct states**, and chess.com re-analyzes between them. Free users get one *full* (server) review per day; re-opening an existing review is free ("Viewing a previously generated Game Review doesn't count against your daily free Game Review limit") [1].

### 2. Summary / Highlights screen anatomy

| Element | Detail | Source |
|---|---|---|
| Coach one-liner | "The Coach provides a brief, one-line summary of how the game unfolded" — e.g. *"White had a nice tactical find that game."* / *"Black kept their eye out for endgame tactics and was rewarded with a victory."* | [1], screenshot |
| Game Graph (eval graph) | "This graph indicates who had the advantage at each stage of the game. After each move, the engine evaluates the position and updates the graph"; key moves are colored dots on the line; "You can click any point of the graph to go to that specific point in the game" | [1][12] |
| Accuracy | "This score, ranging from 0 to 100, represents how accurately you played according to the engine’s evaluations"; per player, e.g. 96.9 vs 86.1 | [1], screenshot |
| Classification counts | All ten classes listed, icon in the middle column, one count column per player | [1], screenshot |
| Game Rating | "you'll see the game rating at the bottom. This section indicates the level at which each player performed, translated into a fictional Elo rating" | [12] |
| Phase grades | "grades for each phase of the game based on your opening, middlegame, and endgame play. Grades are displayed as move classification icons… Hovering over the icon, you can see your accuracy for that specific part of the game" | [16] |
| Skills teaser | "The Highlights screen also shows how many Skill points are up for grabs in that game (for example, \"+2\")" | [6] |
| Start Review CTA | Full-width green button at the bottom of the panel | screenshot |
| Takeaways / Report Card | 2026 addition: "recapping strengths and weaknesses across openings, tactics, strategy, and endgames (full set for Diamond members)" | [14] |

**Observed desktop layout** (official screenshot, 2-column): board on the left (~60% width) with a thin vertical eval bar on its right edge; on the right a panel containing, top→bottom: "Game Review" header (star icon left; speaker/mute + gear icons right) → **coach avatar + speech bubble** → eval graph → `Players` row (both avatars) → `Accuracy` row → ten classification rows → chevron (expand) → `Game Rating` row → `Opening` / `Middlegame` grades → `Start Review` button. A bar under the board carried `Score` / `Time` / `Best Move Diff` / `Themes` toggles (observed only; undocumented — I could not confirm whether these are review-scope or analysis-scope).

**Observed mobile summary layout**: single column, same order — header (`X` left, "Game Review" centred, search right) → coach avatar + bubble → eval graph → Players → Accuracy → classification rows → `Start Review` full-width green button at the bottom.

Phase-grade icons observed: green **tick** where a phase was good, blue **"!"** (Great icon) where a phase was the weak one — consistent with "Grades are displayed as move classification icons" [16]. The grade vocabulary is the ten move glyphs, not letter grades.

### 3. Step-through review: layout and coach placement

| Platform | Coach bubble placement | Evidence |
|---|---|---|
| **Desktop web** | Coach avatar + bubble at the **top of the right-hand panel**, above the eval graph and move list — **not** over the board, **not** at the bottom: "With the new Game Review, you'll also find it much easier to review your game. Coach is now always at the top of the screen, guiding you through the key moments of the game." | [15], screenshot |
| **Mobile app** | Coach avatar + bubble in a block **above the board**, and collapsible: "If the coach's speech bubble is too large and blocks options like the evaluation bar, settings, or self-analysis, simply tap and drag the bubble down to uncover these features." | [2], screenshot |
| **Narrow web** | `[unverified]` — no breakpoint documentation. Inference: the responsive web keeps the same order, i.e. the rail becomes the full-width column with coach still above graph/move list | — |
| **Tablet** | `[unverified]` — no doc or screenshot. Only tablet datum: "Added iPad Split View - keep a full chessboard open alongside other apps (iOS · Jan 2, 2026)" | [14] |

Eval bar: desktop vertical at the board's right edge; on mobile it is user-positionable — "Eval Bar Location — Choose where the evaluation bar appears on the Game Review screen" [2] — and in the phone screenshot it renders as a full-width horizontal bar under the header showing `-0.47`.

Move list: **desktop** = two-column move-pair list in the right panel, each move carrying its classification icon; **mobile** = single horizontal scrolling strip under the board (`cxb4` with green star, `6. d4` boxed, `Nf6`, `7. Bd3`…) with chevrons either side, and "you can swipe left or right on the move list" [2], screenshots.

Navigation: "You can navigate through your game by using the arrows at the bottom of your screen or the arrow keys on your keyboard. The coach's feedback will be updated with each move. Alternatively, click 'Next' to review the key moves in the game" [1]. Mobile: "arrow keys at either side of the move list below the board" + green "Next" bottom-right [2].

### 4. Board signals

| Signal | Behaviour | Source |
|---|---|---|
| Classification icon on square | "Show Move Classification On Board — Show or hide move classification icons, such as Mistake or Blunder, directly on the board"; observed: `?!` glyph on the played square, square tinted yellow | [1], screenshot |
| Coach arrows / highlighted squares | "your Coach may display colored arrows and highlighted squares on the board to help illustrate the feedback shown in the speech bubble. These visuals are generated automatically by Game Review" | [3] |
| Arrow colour semantics | Green = "A stronger move you could have played or another good option your Coach wants to highlight"; Red = "A threat, tactical danger, or problem in the position"; Orange = "The main idea your Coach is explaining for that move, including opening theory or forced lines"; Blue = "Your opponent's plans or possible responses". "Highlighted squares follow the same color system as arrows" | [3] |
| Best-move arrow | "If your 'Show Arrows' setting is set to Best Move or Coach's Arrows + Best Move, you may also see a separate green arrow indicating the engine's best move when your played move wasn't the best." Options: `Coach's Arrows` / `Best Move` / `Coach's Arrows + Best Move` / `Off` | [3] |
| Arrow trigger | 2023: "You can do this by hovering over or clicking on the highlighted words in Coach's explanation" | [16] |
| Eval delta in bubble | Top-right of the bubble shows the move eval: `+0.25`, `-0.47`, `-1.30` | screenshots |

### 5. Action surface per move

| Action | Label | Behaviour | Source |
|---|---|---|---|
| Next key move | `Next` (green, key icon) | jumps to the next **key move**, not the next move | [1][2] |
| Continuation | `Show` → `Hide` | "Tap 'Show' to see the computer's predicted moves after yours, helping you understand why a move was a mistake or blunder"; plays the line on the board with notation in the bubble; `Hide` replaces it | [2] |
| Best move | `Best` | "Shows the best possible move and explains why it’s optimal. The top-right corner of the coach's speech bubble displays your positional score if you had played the suggested move" | [2] |
| Named visualisations | `Show Fork`, `Show Lost Piece`, `Show Checkmate`, `Show Idea`, … plus `Best` when several exist | "Click the button inside the Coach's speech bubble to see the computer's move predictions. You'll find options like 'Show Fork', 'Show Lost Piece', 'Show Checkmate', 'Show Idea', and more. If multiple options are available, you can click 'Best'" | [1] |
| Retry | `Retry` | "Click 'Retry' to replay the position and try to find the best move. If you find the correct move, you'll see what your positional score would have been"; mobile adds a hint button after Retry | [1][2] |
| Retry scoring | adjusted accuracy | 2022: "you'll then get a new adjusted accuracy score based on your improvements" | [20] |
| Skills | `Skills` (next to `Share`) | 2026 addition; opens a categorised menu | [6] |
| Share | `Share` | bottom of the right panel on web | [6] |
| Free analysis | magnifier / `Go to Self Analysis` | "click the magnifying glass icon ('Go to Self Analysis') at the upper right corner of the Game Review page" | [5] |
| Explore tab | `Explore` | "You'll then see three tabs appear on the side menu: Analysis, Review, and Explore"; Explore shows master games in the same opening | [12] |
| Course deviation | `See Best Moves` / `Study` | 2026: coach flags leaving your course's lines; "Click See Best Moves to view it on the board, or hit Study to jump straight to that line in your course" | [17] |

Key-move model (drives "Next"): "A key move… a critical move during a game that significantly influences the outcome or course of the match. The first key move is usually the last book move" [1]. Scrolling inside the bubble at that point shows the opening name (link to Openings page), "The number of times you have played that opening and the results achieved", and "A suggested course to help you improve on the opening played" [1].

### 6. What the coach text actually says

Bubble structure (screenshots + docs): **[classification icon] + "`<SAN>` is a `<class>`"**, eval number right-aligned, 1–3 sentences of explanation, then action button(s).

Verbatim examples captured:

| Class | Bubble text | Source |
|---|---|---|
| Book | `e4 is a book move` `+0.25` → *"Opening with the King's pawn controls the center and opens up the light-squared bishop and queen, often leading to sharp games."* | screenshot [1] |
| Inaccuracy | `c5 is an inaccuracy` `-0.47` → *"This isn't a mistake, but there was something better for you."* | screenshot [2] |
| Mistake | `Bd3 is a mistake` `-1.30` → *"Only one move worked there - and this wasn't it."* + `Show Miss` | screenshot [1] |
| Game summary | *"Some positional missteps let your opponent seize the advantage in the middlegame."* / *"Black kept their eye out for endgame tactics and was rewarded with a victory."* | screenshots |

Stated design rules for explanations:
- "your virtual coach explain WHY moves are good and bad, telling you when a move perfectly capitalizes on forced checkmate, loses material, misses a chance to damage your opponent's pawn structure, and much more" [20].
- "Coach now helps you to see all the threats behind each move and whether those threats are prevented or allowed. He will also mention specific pieces, so you'll know if he's talking about a knight, a bishop, a rook, or any other piece" [16].
- "Shows the best possible move and explains why it’s optimal" [2].
- Templated and terse by class: header + one *why* clause + one *what was better* clause; one line on the summary screen.
- LLM-assisted then human-reviewed: "The team reviews what the LLM produces for accuracy" (Chess.com PM Gabe Jacobs) [21].

### 7. Coach identity, voice, selection

| Fact | Source |
|---|---|
| "All members have Coach David selected by default" | [18] |
| Roster: "GMs Magnus Carlsen, Hikaru Nakamura, IMs Levy Rozman, Danny Rensch, WFM Anna Cramling, and sisters WFM Alexandra and Andrea Botez" | [18] |
| Switch: "clicking the coach avatar anywhere on Chess.com… You can also change your coach on the Coach Settings page" | [18] |
| Voice: "If you have sound enabled for your coach, you'll notice that they'll speak with you… each coach has their own unique way of communicating with you"; cloning via ElevenLabs, dialogue-tree driven | [18][21] |
| Read-aloud in review: "you can have the Coach read the game review aloud… If you prefer not to listen, simply click the speaker icon in the top right corner to mute the Coach" | [1] |
| Mobile voice toggle: "Voice — Turn Coach voice on or off during Game Review. When turned off, Coach feedback will still appear as text" | [2] |
| Avatar hideable: "Show Coach Avatar — Show or hide your Coach avatar during Game Review. Feedback and analysis remain available when the avatar is hidden" | [1][2] |
| Animated coach | Puzzles/lessons only so far: "Began rolling out Animated Coach in Puzzles and Lessons, so the coach reacts as puzzles and lessons are solved (iOS, Android · July 7, 2026)" | [14] |

### 8. Settings inventory

Web — gear outside the board → `Interface` → `Review` sub-tab [1]:

| Setting | Values / effect |
|---|---|
| Show Arrows | Best Move / Coach's Arrows / both / Off [1][3] |
| Highlight Key Moves For | you / opponent / both |
| Show Move Classification On Board | on/off |
| Autoplay Show Moves | on/off ("Turn this off to move through the line manually") |
| Delay Between Moves | pause length when autoplaying a line |
| Show Coach Avatar | on/off |
| Show Course Recommendations | on/off |
| Skills | on/off ("you won't earn new Skill points, but your existing progress is saved") |
| Show Time Spent On Move | on/off, timed games |
| Pause on move type | 2026: "the option for Game Review to pause on chosen move types, like every blunder or brilliant move (Web · May 25, 2026)" [14] |

Mobile — cog top-right of the review screen [2]: `Voice`, `Skills`, `Show Coach Avatar`, `Show Best Moves`, `Eval Bar Location`, `Chess Engine`, `Strength` (their page spells it "Strenght").

Hotkeys: Analysis settings offer "choose if you want to use hotkeys and the move strength coloring" [5], but **no Game Review shortcut list is published**; only "the arrow keys on your keyboard" [1]. The only published chess.com shortcut table is for Courses: "Enter, N or Space Bar — Triggers the 'Next' button"; "Arrows, or (A-D) — Move between the previous and next move in View Mode" [23].

### 9. Free vs paid (as currently published)

| Feature | Basic/Free | Gold | Platinum | Diamond | Source |
|---|---|---|---|---|---|
| Full Game Review | 1 per day | 1 per day | Unlimited | Unlimited | [10][13] |
| Coach explanations on *all* moves | — | — | — | yes: "Unlimited Game Review PLUS get coach explanations on all of your moves" | [10] |
| "Move Explanations" row in features table | 1 per day | 1 per day | 1 per day | (blank = unlimited) | [13] |
| Engine strength | standard | standard | standard | + "Deep and Maximum" | [1][4] |
| Cloud Analysis | x | x | x | yes | [10][13] |
| Re-opening an old review | free | free | free | free | [1] |
| Takeaways / Report Card | partial | partial | partial | "full set" | [14] |

- Free-tier quote: "Free members can still use Game Review to see key insights like Accuracy, move classifications, and Self Analysis. However, unlimited Game Review and some advanced analysis features require a Premium membership" [1].
- Caveat: [13]'s four tier columns extract without headers (icons only). The `1 per day | 1 per day | (blank) | (blank)` pattern matches [10] where blank = unlimited; read the Platinum `1 per day` on the Move Explanations row as a rendering artefact, since [10] says all-move explanations start at Diamond.
- History: Gold lost unlimited reviews on 1 Sep 2022 — "On September 1 we changed our membership plans. Gold members no longer have unlimited access to game reviews" [20]. In 2019 the split was different: "Basic: 1 Game Report + Retry Mistakes per day / Gold: Unlimited Game Reports + 1 Retry Mistakes per day / Platinum: … / Diamond: Unlimited Reports, Analysis and Retry Mistakes" [19] — i.e. **Retry Mistakes was once a separately metered product**.
- [community] Practical corroboration: "For basic and gold it's still one full review a day" (Nov 2024); free reviews reset at local midnight [22].

### 10. Engine / depth facts published

| Fact | Quote | Source |
|---|---|---|
| Engine name | "Chess engines that Chess.com runs server side are always modern engines (at the moment Stockfish 18) with the full NNUE. This includes Game Review and Cloud Analysis in Events" | [8] (2026-08-03) |
| Where it runs | "Game Review and Cloud Analysis run on Chess.com's servers (the 'Cloud')… Self-Analysis… runs on your own device" | [9] |
| Depth readout | "This number describes how many moves ahead the engine is looking"; shown "in the upper right corner" of the Analysis tab; adjustable via `Maximum Time` | [9] |
| Depth, historical | "In about 10 seconds, every move is analyzed to a depth of 20 or more" (2019, server cluster) | [19] |
| Depth guidance | "Our research has found diminishing returns in engine quality as depth gets past the low 20’s" | [8] |
| Browser engine | "chess.com/analysis… Stockfish 18. The default is a 'Lite' version that only uses the handcrafted evaluation (HCE) and no NNUE… Members can turn on the full NNUE… and increase the 'maximum depth' to 99 (unlimited)" | [8] |
| Strength tiers | mobile `Strength` dropdown; "Only Diamond members have access to Deep and Maximum engine strength" | [2][4] |
| Device-dependent classifications | "Game Review can use different analysis settings depending on the device or engine strength selected" | [1] |
| Default review depth | `[unverified]` — never published in a 2025-2026 source. "18 is the default" is 2021 community folklore only | — |

### 11. Recent additions, 2023–2026 (dated)

| Date | Change | Source |
|---|---|---|
| Mar 17 2023 | Report card + performance rating + phase grades as move icons; coach arrows/highlighted squares; Miss/Blunder recalibration; threats in explanations | [16] |
| Jul 25 2024 | Full redesign: "The new Game Review now brings all this excitement to the top of the screen, along with the evaluation graph and performance rating"; "Coach is now always at the top of the screen" | [15] |
| Nov 4 2025 | Star coaches (Carlsen, Nakamura, Rozman, Rensch, Cramling, Botez ×2) with cloned voices, usable in Game Review | [18][21] |
| Mar 19 2026 | Game Review button on the game-over screen in events (Web) | [14] |
| Apr 24 2026 | "step-back navigation to Game Review after exploring a different line" (iOS) | [14] |
| May 24 2026 | "a setting to turn off the Coach on the game-over screen" (Web) | [14] |
| May 25 2026 | "pause on chosen move types, like every blunder or brilliant move" (Web) | [14] |
| Jul 2 2026 | "Added Takeaways and an updated Report Card to Game Review, recapping strengths and weaknesses across openings, tactics, strategy, and endgames (full set for Diamond members)" (Web) | [14] |
| Sep 8 2026 | Course-deviation coaching with `See Best Moves` / `Study` | [17] |
| Sep 25 2026 | Help-center rewrite documenting the current settings set (incl. Show Time Spent On Move, Show Course Recommendations) | [1][2] |
| Oct 16 2026 | "Added Skills to Game Review and Play Coach — earn points across five skill categories"; also "Improved how brilliant moves are verified on the game-over screen" | [6][14] |

Skills detail (2026 — turns the review into a reward loop): five categories (Fundamentals, Openings, Tactics, Strategy, Endgame); "any moves that demonstrate a Skill are marked in the move list"; "you'll see a short animation play and your point get added"; menu on web sits "next to 'Share' at the bottom of the right panel"; on mobile "tap 'Skills' in the row of actions below the board… If Skills is off, or the move can’t earn a point, you'll see Retry, Show, and Best instead" [6].

### 12. Official screenshots (image URLs)

Intercom `signature`/`expires` params rotate; strip the query string and the asset usually still resolves.

| # | URL | Shows |
|---|---|---|
| 1 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1511537582/d1d5f936a68c35b400fe99742fe7/image.png` (alt: "…the Game Review screen on Chess.com with an arrow pointing to the Settings icon") | **Full desktop Highlights screen**: board left + vertical eval bar; right panel with header, coach bubble, eval graph, Players/Accuracy, 10 class rows, Game Rating, Opening/Middlegame grades, green `Start Review` |
| 2 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1358973513/c2579591c2fff53d2d676c169590/image.png` (alt: "…the Overview screen in Game Review on Chess.com") | Desktop Highlights crop: accuracy 96.9 / 86.1, counts 0/0/17/13…, Game Rating 3550 / 2850, phase ticks |
| 3 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1212217263/688db7e4ed5ff9ca8da92c9f6a25/image.png` (alt: "…Coach feedback during Game Review… highlighting the Coach Audio feature") | Coach bubble mid-review: avatar bottom-left of bubble, `e4 is a book move` `+0.25`, explanation, green `Next` with key icon inside the bubble; speaker icon top-right |
| 4 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1368755538/24a0ffd5251f1db29b34c72e04b5/image.png` (alt: "…Coach's speech bubble highlighting a Mistake move…") | Mistake bubble: `Bd3 is a mistake` `-1.30`, "Only one move worked there - and this wasn't it.", `Show Miss`; bottom row `Best` / `Retry` / `Next` |
| 5 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1319550612/87da1d0b552c28467234bc3fe882/image.png` (alt: "Game review screen on the Chess.com mobile app") | Mobile Highlights: coach bubble, graph, 93.9/77.8, class rows, `Start Review` |
| 6 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1319574581/08914df01f6fda8ff878e45c7e7a/image.png` (alt: "Using the Retry option on Game Review in the Chess.com mobile app") | Mobile review state: horizontal eval bar under header (`-0.47`), coach bubble above board, `?!` on the played square, horizontal move strip, bottom row `Show` / `Best` / `Next` / `Retry` |
| 7 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1319570576/9d9d7c62eae4dc4f78ee49d5c77f/image.png` (alt: "Using the Show option on Game Review…") | Show-continuation state (mobile) |
| 8 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1319575515/50758331fb7958a53f1dd11b844b/image.png` (alt: "Using the Best option on Game Review…") | Best-move state (mobile) |
| 9 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1511529359/245016f22c3bba564f2f904f6317/image.png` (alt: "…Choose Your Coach pop-up window in Game Review…") | Coach picker modal |
| 10 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/2693366946/5fc0e06e152eed548010953011a0/image.png` (alt: "Game Review settings on the Chess.com iOS mobile app") | Mobile review settings sheet |
| 11 | `https://downloads.intercomcdn.com/i/o/qzot1t7g/1358971960/132a213b9ca2d907a10ecb12135a/image.png` (alt: "…the end game screen… highlighting the 'Game Review' button") | Game-over modal with green Game Review button |
| 12 | class glyph assets: `…/1353982662/…/brilliant.png`, `…/1353982810/…/great.png`, `…/1353982963/…/best.png`, `…/1353983112/…/excellent.png`, `…/1353984937/…/good.png`, `…/1353985210/…/book.png`, `…/1353985327/…/innacuracy.png` (sic), `…/1353985470/…/mistake.png`, `…/1353985584/…/miss.png`, `…/1353985741/…/blunder.png` (all under `https://downloads.intercomcdn.com/i/o/qzot1t7g/`) | The ten official class icons |

---

## Implications for OpenPly / OpenSkak

1. **Two-screen model, not one.** Build (a) a *Summary/Highlights* state — coach one-liner → eval graph with key-move dots → Players/Accuracy → ten class counts → Game Rating → three phase grades → primary "Start review" CTA — then (b) the stepper. chess.com's own redesign put "all the fun up front" [15]; the way to beat it is to make that summary instant (background analysis) rather than a wait.
2. **Coach block goes top of the right rail, never the bottom.** That is exactly chess.com's 2024 layout, and it satisfies the brief's hard rule. Desktop: right column, above graph/move list. Portrait/narrow: a block directly above the board, with action buttons *inside* the bubble, scrollable and collapsible so it can never cover the eval bar or nav.
3. **Portrait = chess.com's phone layout transplanted**: horizontal eval bar under the header, coach block, board, horizontal move strip with chevrons, bottom action row `Show | Best | Next | Retry` (+ Skills-analogue). Landscape = board left, rail right. That maps 1:1 onto OpenPly's portrait/landscape requirement.
4. **Per-move action set (parity minimum)**: `Next` (key moves only), `Show`/`Hide` continuation with autoplay + configurable delay, `Best` ("your score would have been X" in the bubble corner), named visualisations (`Show Fork` / `Show Lost Piece` / `Show Checkmate` / `Show Idea`), `Retry` with hint and score-adjusted feedback, jump to free analysis. Implement the named-visualisation list generically (fork, pin, skewer, hanging piece, mate, back-rank) — it is chess.com's most concrete differentiator and cheap to exceed with motif detection.
5. **Arrow colour contract, copied verbatim**: green = better/good option, red = threat or material loss, orange = the main idea/forced line, blue = opponent's plans; best-move arrow is a separate green arrow gated by its own setting. Users already read this vocabulary.
6. **Bubble text grammar**: `"<SAN> is a <class>"` + eval number + one *why* + one *what was better*, with the best-move rationale ("explains why it's optimal") [2]. Exceed chess.com by always naming the concrete motif and threat — chess.com only does this for threats/checkmate/material [16][20].
7. **Phase grades reuse the move-class glyphs**, hover reveals that phase's accuracy [16]. Do not invent letter grades.
8. **Retry must feed the number**: chess.com recalculates an adjusted accuracy after retries [20]. Show "accuracy now / after fixes" as a delta.
9. **Gating model to beat**: free = 1 full review/day with free re-open; paid = unlimited; Diamond-only = all-move explanations, Deep/Maximum strength, cloud [1][10]. OpenSkak's "review in OpenPly" upsell should map onto exactly those three paywalled things.
10. **Local engine is the wedge**: chess.com's review is server-side (Stockfish 18 NNUE), and its browser engine is NNUE-less "Lite" by default [8]. Native Stockfish/LC0 at unlimited depth is a defensible "more than parity" claim; surface depth/nodes in the review rail the way chess.com surfaces a depth readout [9].
11. **Settings surface to replicate** (one Review pane): arrows mode, key-move scope (me/opponent/both), class icons on board, autoplay + delay, coach avatar, course/opening recommendations, skills, time-per-move, pause-on-class. Then add what chess.com lacks: coach position, per-class filtering, "explain every move" toggle.
12. **Cheap 2026 wins to absorb**: pause-on-class [14], step-back after exploring a line [14], a skills/reward layer [6], takeaways across openings/tactics/strategy/endgame [14], repertoire-deviation detection with "study this line" [17]. The last is trivial for OpenPly (it owns the repertoire) and beats chess.com's course-locked version.
13. **Coach voice**: the roster + cloned voices is chess.com's hype feature and its cost centre. OpenPly should ship TTS over the explanation text with persona styles and a mute toggle in the review header, after the text model is right.

## Gaps and uncertainties

- **Narrow-web breakpoints**: no documentation, no sub-900px screenshot; the stacking claim is inference.
- **Tablet coach placement**: no source. Only tablet datum is iPad Split View (Jan 2026) [14].
- **Mobile bubble anchor contradiction**: the app article says the bubble can be dragged *down* to uncover the eval bar/settings, yet every official mobile screenshot shows it *above* the board. Most likely a top block that can be collapsed; unresolved.
- **Default review depth**: unpublished; "18" is 2021 community folklore.
- **Sounds inside Game Review**: undocumented. Site-wide board sounds and "Autoplay Show Moves" imply move sounds, but no page states review-specific sounds; `[unverified]`.
- **Review keyboard shortcuts**: only arrow keys documented [1]; Analysis has an opt-in hotkeys toggle [5] with unpublished bindings. The `[community]` "X flips the board" report is from 2018 and may be stale.
- **Default "Show Arrows" value** and whether free users get Coach arrows: not stated.
- **Whether Skills is gated**: [6] mentions no membership requirement and [13] does not list it; assume free to all, `[unverified]`.
- **Takeaways visuals**: only a product-update line and one user-blog screenshot exist; I did not verify the 2026 Report Card/Takeaways module layout.
- [13]'s tier columns lose their headers on extraction (icons only), so tier attribution from that table alone is unreliable; [10] was treated as authority.
- Intercom image URLs carry expiring signatures — if one 403s, re-scrape the article page for a fresh URL.

## Sources

1. https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?" (updated 2026-09-25)
2. https://support.chess.com/en/articles/10328363-how-do-i-use-game-review-on-the-app — "How do I use Game Review on the app?" (2026-09-25)
3. https://support.chess.com/en/articles/17665907-what-do-the-colored-arrows-in-game-review-mean — "What do the colored arrows in Game Review mean?"
4. https://support.chess.com/en/articles/11845102-why-did-my-move-classification-change-in-game-review — "Why did my move classification change in Game Review?"
5. https://support.chess.com/en/articles/8583757-how-do-i-use-game-analysis — "How do I use Game Analysis?"
6. https://support.chess.com/en/articles/16243840-what-are-skills-on-chess-com — "What are Skills on Chess.com?" (2026-09-25)
7. https://support.chess.com/en/articles/10773754-how-is-game-rating-calculated-in-game-review — "How is Game Rating calculated in Game Review?" (2026-02-10)
8. https://support.chess.com/en/articles/9462780-how-do-the-chess-engines-on-chess-com-work — "How do the chess engines on Chess.com work?" (2026-08-03)
9. https://support.chess.com/en/articles/8708936-what-is-analysis-depth-what-does-it-mean — "What is analysis depth?" (2025-03-15)
10. https://support.chess.com/en/articles/8562418-what-does-each-level-of-premium-membership-get-me — "What does each level of premium membership get me?" (2026-07-21)
11. https://support.chess.com/en/collections/13175943-analysis-game-review — "Analysis & Game Review" collection index
12. https://www.chess.com/terms/game-review — "Game Review — Chess Terms"
13. https://www.chess.com/article/view/chesscom-features — "The Complete Guide To Chess.com Features" (updated 2026-10-29)
14. https://www.chess.com/blog/Product/whats-new-on-chess-com — "What's New on Chess.com: Product Updates" (updated 2026-11-20)
15. https://www.chess.com/news/view/game-review-design-update — "Game Review And Analysis Now Even More Fun And Helpful With Updated Design" (2024-07-25)
16. https://www.chess.com/news/view/chesscom-launches-game-review-v2 — "Announcing New Game Review Features: Visual Explanations, New Move Classifications" (2023-03-17)
17. https://www.chess.com/news/view/announcing-game-review-course-check — "Master Your Openings With Game Review's New Feature" (2026-09-08)
18. https://www.chess.com/news/view/choose-your-coach-on-chesscom — "Get Coached By Your Favorite Chess Stars" (2025-11-04)
19. https://www.chess.com/blog/News/meet-the-new-analysis-game-report-retry-mistakes-more — "Meet The New Analysis: Game Report, Retry Mistakes And More!" (2019-03-20)
20. https://www.chess.com/news/view/chesscom-releases-new-game-review — "Game Review Now Available For All Chess.com Members" (2022-11-09)
21. https://gamesbeat.com/chess-com-will-let-you-choose-your-ai-coach-based-on-celebrity-voices/ — GamesBeat, ElevenLabs cloning + LLM review pipeline (2025-11-04)
22. https://www.chess.com/forum/view/general/game-review-feature-now-free-for-all-users — `[community]` "For basic and gold it's still one full review a day" (2024-11-01); also https://www.chess.com/forum/view/game-analysis/game-review-75 (2025-12-03)
23. https://support.chess.com/en/articles/10319340-what-keyboard-shortcuts-can-i-use — "What keyboard shortcuts can I use?" (2025-01-15; Courses only)
