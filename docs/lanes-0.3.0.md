# Build lanes for 0.3.0

How the remaining 0.3.0 work is split between parallel agents. Read the shared rules, then your
lane. The orchestrator merges the lanes and cuts the candidate, `0.3.0-1`.

## Already on `main`

Grading 17 (Great and checkmate rules), the key-moments guide, named blunder causes and training by
cause, the UI audit fixes, screenshot privacy (archive schema 17), an automatic archive copy before
a schema upgrade, and the Insights chart fixes.

## Shared rules

1. Start from the latest `main`. Use one branch and one pull request per lane, with small
   Conventional Commits. Push often. Do not merge, tag or change the version.
2. Edit only the files your lane owns. If you need something elsewhere, keep the change minimal and
   list it in the pull request.
3. Do not edit `CHANGELOG.md`. Put the entries in the pull request body, and the orchestrator adds
   them.
4. The archive schema is 18 (lane T, merged). No other lane may change it.
5. New text goes through `t()` / `tn()` in `en.ts`, `es.ts` and `de.ts`, grouped under your lane's own
   key prefix.
6. Use the tokens in `apps/openply/ui/src/styles/tokens.css` and existing components. Add no new
   colours, font sizes or button styles. Support both themes, keyboard use, reduced motion and
   widths from 360px.
7. Everything works offline by default. Anything that contacts a service is opt-in. Positions from
   screenshots never leave the computer (`docs/review-spec.md`, pull request 156).
8. External data, sounds, art or code needs a licence compatible with AGPL-3.0-or-later, an entry in
   `THIRD_PARTY_NOTICES.md` and a pinned checksum if it is downloaded.
9. Before you finish: UI typecheck, tests, build and `npm run a11y`. For Rust changes also run
   `cargo fmt`, Clippy with `-D warnings` and the workspace tests. For UI lanes, attach before and
   after screenshots at 1280x860 and 390x750. State what you did not run.

## Lane A: move grading (merged)

**Owns:** `crates/openply-analysis`, `tools/openply-parity`, `spec/grading`, `docs/grading-*`.

Grading 17 so far only changed Great and Best. Brilliant, Mistake, Blunder and Miss are the main goal
of this release. Great and Best come second. Grading 17 is unreleased, so keep its name.

Current results on the 191 benchmark games (`docs/grading-parity.md`):

| Class | Precision | Recall | Largest confusions |
| --- | ---: | ---: | --- |
| Brilliant | 84.5% | 79.9% | 19 graded Best, 14 graded Excellent, 17 Best graded Brilliant |
| Mistake | 59.8% | 65.1% | 137 graded Inaccuracy, 170 Inaccuracy and 126 Excellent graded Mistake |
| Miss | 64.9% | 70.4% | 74 graded Mistake, 59 Mistake and 55 Inaccuracy graded Miss |
| Blunder | 67.4% | 73.9% | 40 graded Mistake, 30 graded Miss, 76 Mistake graded Blunder |

- First land the sole-king-escape fix for Great, with its fixtures, if it is not on `main` yet.
- Sort the errors above by cause: engine difference, threshold, or a missing chess fact. Fix the
  missing facts before moving thresholds.
- The benchmark games have informed rules already. Choose rules on development games, freeze them,
  and then check them on games not used before. Report results below 1500 separately.
- Keep a rule only if it improves F1 for its class on both sets and lowers no other class by more than
  0.5 points. Record the ideas that failed.
- Stored games must regrade from saved evaluations, without a new engine search.

**Done when** the four classes improve on fresh games, or the pull request shows with evidence what
limits them.

## Lane B: the coach's voice (merged)

**Owns:** `crates/openply-coach` except `grounding*`, `ui/src/ui/coach.ts`, `ui/src/logic/puzzleCoach.ts`,
`ui/src/i18n/coach.ts`, and the coach part of the Review settings (including its keys in
`src-tauri/src/settings.rs`).

The built-in coach is accurate but flat ("there was something stronger available; this move does
not use it") and always sounds the same.

- Add a choice of coach personalities, at least four, that differ in what they notice and how they
  speak, not only in adjectives. Put a `CoachPersona` enum in `openply-coach` and store the choice as
  `coach.persona`. The default stays close to today's tone. Give each one a name, a short
  description and a preview line in Settings.
- Add a setting for how much the coach says: brief, normal or detailed.
- Write more dialogue: openings, turning points, streaks, comebacks, time trouble, repeated mistakes
  within a game, and the end-of-game summary. Let the coach refer back to earlier moves.
- Let the reader answer. Offer two or three replies that fit the move, such as "Why?", "What should I
  look for?" and "Show me the plan", answered from stored analysis.
- Keep the promises in `crates/openply-coach/src/lib.rs`: deterministic, specific, true for the
  position, and never critical of a good move. Test every personality against them.
- `copy.rs` bans exclamation marks. A personality may relax that. None may insult the player.

**Done when** the same game reads clearly differently under each personality, and every claim still
comes from the analysis.

## Lane C: the AI coach everywhere (merged)

**Owns:** `src-tauri/src/coach_ai.rs`, `crates/openply-coach/src/grounding*`, `ui/src/ui/coachChat.ts`,
`ui/src/logic/coachChat.ts`, `ui/src/ui/coachAiSettings.ts`, and the places where these are mounted.

Ask Coach is a separate drawer in Review, Analysis and Insights. When a model is configured, it
should feel like the same coach across the app.

- Add it to Train (after an attempt, never giving away an unsolved exercise), to the game summary, and
  to the key-moments guide.
- Offer starting questions that fit the screen, and actions in answers: show the line, retry, train
  this position, open the game. Actions run only when the user clicks them.
- Optionally let the model rewrite the built-in note in a richer way. The built-in note shows first
  and stays if the model is slow, fails or names a move that does not check out.
- Keep the conversation when moving between moves of one game, and say which position an answer is
  about.
- Make setup easy: detect a local Ollama, test the connection, and explain errors plainly.
- Keep grounding and move validation, the off-by-default setting, the key handling and the local-only
  checks. Mount Train through one small component so lane E can move it.
- Lane B adds the personalities. Keep the tone instruction in one function so the orchestrator can
  connect them.

**Done when** every main screen offers the coach with a model configured, and nothing changes or
contacts a server without one.

## Lane D: Insights (merged)

**Owns:** `ui/src/ui/insights*`, `ui/src/logic/insightsModel.ts`, `ui/src/styles/insights.css`,
`ui/src/data/previewInsights.ts`.

Insights is one page about 12,000px tall with 15 sections in a side list. The same finding appears in
the brief, in Focus next and in All findings.

- Open on a short answer to "What should I work on, and is it getting better?": at most three
  priorities, each with its evidence, example games and one action (train or open the games).
- Group the rest into a few views, such as Overview, Openings, Tactics and mistakes, Time and
  conversion, and Progress. Each needs its own address, and Back must work.
- Show each finding once. Put method details and sample-size notes behind a disclosure, but keep the
  difference between established and emerging findings visible.
- Make charts lead to the games behind them. Design the states for no games, few games, unfinished
  analysis and errors.
- Use plain words in place of "5-Axis Skill Profile", "Chess DNA" and "bottleneck".
- Keep every statistic, filter and link that exists today, and do not change how claims are computed.

**Done when** the first screen at 1280x860 answers the question without scrolling, and no existing
information is lost.

## Lane E: puzzles and training (merged)

**Owns:** `ui/src/ui/train/index.ts`, `registry.ts`, `today`, `puzzles`, `woodpecker`,
`ui/src/logic/puzzle*.ts`, `ui/src/logic/trainingToday.ts`, `ui/src/styles/puzzles.css` and `train.css`,
`crates/openply-puzzles`, `src-tauri/src/puzzles.rs`. Results of Clock, Calculation and Blunder
Shield are in the archive (`trainingTotals`, `ui/src/data/trainingResults.ts`); keep saving through that.

Today is nearly empty, with unstyled links, and the puzzle panel leaves most of its space unused.
Seven sections and seven puzzle modes compete without guidance.

- Make Today the place to start: a varied session of 5 to 15 minutes from the user's own mistakes, due
  reviews, weak themes and something fun, with the reason for each exercise. Show progress during
  the session, and a recap at the end of what was learned and what comes back.
- Make solving feel good: clear feedback on the board, combos, personal bests, optional sounds, and a
  graceful wrong answer that explains the refutation and allows another try.
- Reward learning, not only time spent. Bring missed puzzles back on a spaced schedule and show
  improvement by theme. A streak must survive a missed day. No loot, guilt or pressure to return.
- Look for resources: Lichess puzzle themes, openings and popularity (CC0) first, then studies, sounds
  and endgame sets. Record each candidate with its licence, size and use in `docs/resources.md`,
  including the rejected ones. Bundle only small, clearly licensed items.
- Replace the capped puzzle search used by Review's Open exercise with a lookup by ID.
- Ask Coach in Train (`ui/trainCoach.ts`) opens over the lower half of the board at 1280x860. Place it
  beside the board, so the position stays in view while the user asks about it.

**Done when** a new user and a returning user can each press one button and get a sensible session,
and results change what comes next.

## Lane F: Ply Link without OpenSkak (merged)

**Owns:** `crates/openply-link`, `spec/link`, a new `extension/`, `ui/src/ui/linkSettings.ts`,
`ui/src/logic/linkBrowsers.ts`.

Ply Link is built around the OpenSkak extension, and Settings has it disabled, so nobody can use it.

- Add a small first-party extension for Firefox and Chromium (Manifest V3) with its own IDs. It sends
  finished Chess.com and Lichess games to OpenPly, shows whether a game is archived or reviewed, and
  opens it.
- Never read, evaluate or show anything about a game in progress. Ask for the fewest permissions and
  sites. No remote code and no analytics.
- Allow the first-party IDs in the host. Keep OpenSkak working as an optional client. Keep the
  `openskak.games.v1` format readable, and use neutral names for anything new.
- Turn on Install, Repair and Remove in Settings, with a connection check that explains each failure.
  Remove the OpenSkak wording from what users see.
- Write down what store publishing and Firefox signing need from the maintainer. Do not submit
  anything.

**Done when** the unpacked extension sends a finished game to OpenPly in Firefox and Chromium, tested
end to end with a fake page, with OpenSkak not installed.

## Lane T: saved training results (merged)

Archive schema 18, and results from Clock, Calculation and Blunder
Shield. The copy before a schema upgrade is on `main` (`back_up_before_upgrade`), so do not add another.

## Lane H: more to say (merged)

**Owns:** `crates/openply-coach` except `grounding*`, `ui/src/i18n/coach.ts`, and the coach fields in
`src-tauri/src/bundle.rs` and `ui/src/data/types.ts`.

The coach answers three fixed questions per move, and there the talk ends. Make it a conversation the
reader steers, still built in, offline and drawn only from the stored analysis.

- Let answers lead on. After "Why?" the reader might ask "What if I had played Nf3?", "What was my
  opponent threatening?", "How do I see this next time?" or "Did I do this before in this game?".
  Offer only questions that have a real answer, two or three at a time, up to three steps deep.
- Give good moves something to talk about too: what made a Brilliant or Great work, what the
  alternatives were, and what to do next.
- Add a talk about the whole game: where it turned, what went well, the one thing to work on, and the
  moment most worth replaying. Each answer names its moves so the reader can jump there.
- Let the five personalities steer differently: which question comes first, what they follow up on, and
  how they react to a comeback, a streak or time trouble. Add enough lines that a 40-move game does not
  repeat itself.
- Keep the promises in `crates/openply-coach/src/lib.rs`, and test every question under every
  personality. The bundle must stay quick to build and not grow by more than half.

**Contract with lane I.** Both lanes build to this, and neither changes it alone:

- `CoachReply` gains `next: Vec<CoachReply>` (serde default, empty), the questions that follow it.
- `CoachQuestion` gains variants in snake case. Lane H adds the visible wording for each to
  `ui/src/i18n/coach.ts`. The UI skips a question it has no wording for.
- `CoachReply` gains `about: Option<CoachAbout>` for the move a question names
  (`{ san, uci, ply }`), so the wording can say "What if I had played {san}?".
- The game bundle gains `talk: Vec<CoachReply>` (serde default, empty) for the whole game.

**Done when** a reader can spend a few minutes on one key move and on the summary without a model, and
no answer repeats or contradicts another.

## Lane I: one coach (merged)

**Owns:** `ui/src/ui/coach.ts`, `coachChat.ts`, `trainCoach.ts`, `coachAiSettings.ts`, `coachVoice.css`,
`ui/src/logic/coachChat.ts`, `src-tauri/src/coach_ai.rs` and `crates/openply-coach/src/grounding*`.

The coach card and Ask Coach are two things in two places. Make them one coach: the same name,
personality and conversation, which works without a model and gets better with one.

- Put the coach's note, its questions and the answers in one conversation. Tapping a question adds
  the question and its built-in answer to it, with the follow-ups from `next` below. Use `talk` in the
  summary. Work with today's `replies` until lane H is merged.
- Without a model, the reader still gets the whole conversation, only not free questions. Say so once,
  in plain words, with a link to the setup. Never pretend to understand a typed question.
- With a model, typed questions continue the same conversation. Send it the built-in answers already
  shown, so it builds on them and does not contradict them.
- Mark who said what: built in, or the model by name. If the model is slow, fails or names a move that
  does not check out, the built-in answer stays and the reader can go on.
- Add a setting to keep the two apart, as today. Leave the model off by default. Keep the key handling,
  the local-only checks, move validation and the rule that screenshot positions never leave the computer.
- Leave the text room at 1280x860 and 390x750. The conversation must not cover the board.

**Done when** a reader who never configures a model does not notice anything missing, and one who does
never has to choose which coach to ask.

## Lane J: the coach in training (merged)

**Owns:** `ui/src/ui/train/today`, `ui/src/logic/trainingToday.ts` and `puzzleCoach.ts`.

Today picks good exercises, but nobody talks the player through them, and it is the only part of
Train without Ask Coach.

- Open with a word from the coach on why this session looks as it does, from due reviews, recent
  mistakes and weak themes. React to how it goes, and close with what improved and what comes back.
- Connect Ask Coach through `ui/trainCoach.ts`, as the other sections do, only once nothing is left to
  give away. Do not edit that file, which lane I owns.
- Use the chosen personality and length. With the coach turned off, Today stays quiet.
- Lay out the recap in cards, and leave out themes that teach nothing, such as "Short", "One Move" and
  "Master".
- Never scold for a miss or a day off. Do not change how leaving or skipping an exercise works, which
  is separate work.

**Done when** a session has a beginning, a middle and an end in the coach's own words, in all three
languages.

## Lane K: upgrading from 0.2.0

**Owns:** `tools/release` and new upgrade tests.

Nobody has upgraded a real 0.2.0 archive yet. Prove that nothing is lost.

- Build archives with the code of tag `v0.2.0`: empty, small, and large (thousands of analysed games,
  puzzles, repertoires, training results, settings, tags and notes). Commit the generator, and only a
  small fixture.
- Open each with the current code. Compare every table before and after, check that the automatic copy
  is made and can be restored, and that a full disk, a read-only folder or a stop halfway through loses
  nothing.
- Regrade the stored games under grading 17 and record how long the upgrade and the first start take.
- Check on Linux that a package built from `main` installs over 0.2.0 and starts, as far as the container allows.
- Fix what breaks in a small, separate commit, and say so at the top of the pull request.

**Done when** the upgrade is covered by a test in CI and the report says plainly what was not tried.

## Lane L: a safe first start

**Owns:** `src-tauri/src/archive_backup.rs`, `crates/openply-core/src/backup.rs`, `ui/src/ui/backupSettings.ts`,
`.github/workflows/release*` and `tools/release`. Starts from lane K (pull request 182).

Lane K proved that the upgrade loses nothing and left three things open.

- When the copy before the upgrade cannot be made, only the log says so. Do not upgrade silently: tell
  the reader why it failed and how much space is missing, and let them try again, continue without a
  copy, or quit. Nothing is written to the archive before they choose. The Ply Link host cannot ask, so
  it must not upgrade without a copy; it says so and leaves the archive to the app.
- After an upgrade, say once in the app that a copy was kept and where, with the steps for going back.
  Offer to delete it in Settings, never on its own.
- Remove `.partial` files that an interrupted copy left behind, and only those.
- On Debian and Ubuntu `0.3.0-1` counts as newer than `0.3.0`, so the final version is refused after a
  candidate. Give the candidate's package a version that sorts below the final one (`0.3.0~1`) without
  changing the app's own version, its tag or the updater. Test the order with `dpkg --compare-versions`,
  and check the RPM and Windows packages for the same problem.

**Done when** nobody can lose the way back without having chosen it, and a candidate updates to the final
version on every packaged system, or the pull request says where that could not be tested.

## Lane M: the coach outside Review

**Owns:** the built-in answers for Analysis and Insights: new files, `ui/src/state/coachContext.ts`,
`ui/src/logic/coachChat.ts`, and the places in `analysisView.ts` and `insightsView.ts` where the coach is
mounted.

Without a model the coach talks in Review, its summary and Train, and is missing in Analysis and Insights.

- **Insights:** talk about the findings on the screen: what to work on first and why, how sure it is, which
  games show it, whether it is getting better, and what to train. Every number comes from the report. A
  weak finding is called weak. Answers link to the example games and start the matching training.
- **Analysis:** talk about the position on the board once the local engine has looked at it: who is better
  and why, what the threat is, what the best move does, what a move the reader tried changes. Reuse the
  explanations in `openply-coach`; add a command for one position if there is none. Answers belong to
  their position and go stale when the engine changes its mind.
- Use the same conversation, follow-ups (`next`), personalities and length as in Review. With a model the
  typed questions continue the same conversation.
- Say nothing where there is nothing true to say. Nothing contacts a service, and positions from
  screenshots stay on this computer.

**Done when** the coach answers on every main screen without a model, and a reader can go from a finding
to an example game to a training session by talking to it.

## Lane G: consistent design (after H, I and J are merged)

**Owns:** `ui/src/styles` and shared components.

- Compare every screen in both themes at 1280, 1024, 768 and 390px. List the differences in headings,
  spacing, buttons, tabs, cards, empty states, links and wording, then fix them in shared styles.
- Known: Review's tool chips are cut to "Com…" and "Thr…" at 1280px, tabs differ
  between Train and Puzzles, and some text is English only. That includes the finding titles and texts
  in Insights, which come from Rust.
- The coach card in Review is crowded at 1280x860: with an answer open, the questions and the action
  buttons leave little room for text. Give the text more space.
- With an AI model, a failed question leaves the text box below the fold of the card at 1280x860. Keep it
  in view.
- On the summary the coach speaks in two cards, the conversation and the line about the game. Make them
  one, with the line first.
- After a missed exercise in Today, "Try again" and "Continue" look equally important.
- `todayCoach.theme.*` holds translated puzzle theme names. Use them in Puzzles too, and translate the
  lesson titles that come from Rust, such as "Mate in one".
- Rename the `laneE.*` texts in `ui/src/i18n` to `training.*` names and sort them in.
- Lane M is adding the coach to Analysis and Insights at the same time. Leave the coach's place on those
  two screens to it.
- Remove one-off styles that shared ones replace. Change no features.

## Order

A to F, H, I, J and T are merged. The orchestrator merges K. G, L and M run in parallel. The candidate
follows after a full check and a trial install.
