# Changelog

All notable changes to OpenPly are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and OpenPly adheres
to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Time-per-position analysis with a minimum depth:** Under Settings → Analysis, you can now choose whether game
  analysis limits each position by fixed depth (the default) or by time per position (defaulting to 0.5 s / 2 s / 8 s
  with a minimum depth of 12). Slow positions stop cleanly once both the time budget and minimum depth are reached,
  and Deepen menus in the Library and Review adapt to the active mode.
- **Keep deepening the open game:** An optional background setting (off by default, with a toggle beside the depth
  chip in Game Review) keeps running deeper passes on the game you currently have open whenever the engine is idle.
  It yields immediately to queued analysis, live board search or practice, stops when you leave Review, and refreshes
  grades and accuracy in place without moving the layout or scroll position.
- **Step through a variation:** When you try your own moves in a Game Review, the arrow keys now step back and forward
  through them instead of leaving for the game. The moves are listed under the coach: click one to jump to it, or play
  another move from there. Exploring from a line the board is showing goes on from that line.
- **Two engine lines while exploring:** A button in the coach card shows the engine's two best lines for the position.
  Click a move in a line to play up to it. It starts off, and OpenPly remembers your choice.
- **Full coach notes in variations:** The coach now shows the whole note for moves you try, as it does for the game's.
- **Play the best move with Space:** On the Analysis board, Space plays the engine's top move. Pressed while the
  engine is still working, it plays the move as soon as there is one.
- **Choose what happens to an account's games:** Removing a linked account now asks whether its games should leave
  the library too: keep them all, remove only the games none of your other linked accounts played, or remove every
  game it appears in. Linking the account again can download the games only it played.
- **About OpenPly:** Settings has a new About section with the website, openply.app, the Discord community, and the
  places to report a problem and read the source code. They open in your browser, and only when you click.
- **Full coach and grade badges on the Analysis board:** Review mode now has the same coach as Game Review, with its
  whole note in your language and the same grades, Brilliant moves included. The grade shows on the moved piece, and a
  star button above the board hides or shows it.

### Changed
- **Evaluation bar on the left:** The bar now starts on the left of the board at every window size. If you already
  saved settings, your choice stays; change it under Eval bar location in Settings.
- **New app icon:** OpenPly's icon is now a white king on a dark green chessboard, in the app, the installers,
  the taskbar and the browser extension.
- **Move sequence, arrows, and graded playback in Calculation drills:** The optional board-entry switch in
  Calculation is now called Move sequence and starts off on a fresh setup (any choice you already saved carries
  over). Right-click and right-drag now draw and remove circles and arrows as on the other boards instead of
  clearing the sequence, and your drawings stay while you add moves, take them back, or peek at the starting
  position. After you score a line, the board plays your line back move by move on its own with each move's
  result and grade badge on the piece, with a Move grades switch beside the playback controls (on by default).
- **In-app updates:** Updates will keep working when OpenPly moves to its own GitHub organization,
  alongside the current repository address.
- **A steadier Game Review:** In the Wide layout the panels beside the board keep their place and size from move
  to move. The coach card shows all its details without a More button, and a smaller "Why this grade?" stays at the
  bottom of the card. A broken principle now follows the coach's main sentences. The Classic layout is unchanged.

### Fixed
- **Truer coach notes:** The coach no longer calls a recaptured piece left hanging, calls a promoted queen a pawn,
  shows Black's score with the wrong sign, or says "level" and "opens lines" where that is not so.
- **No guessed grades:** A move you try shows no grade until OpenPly has worked out the real one, instead of a quick
  estimate that could change.
- **One even pace:** Review, the Summary clock line, Insights and the clock trainer now mean the same by even pace: a
  steady spend that leaves a minute, or half the clock in bullet, at move 40.
- **Ratings from two sites in Insights:** chess.com and Lichess ratings in the same time control now get a line each,
  instead of one line that jumps between them.
- **Games with only a date in Insights:** They now count in the right month and year, and no longer count as night
  games.
- **Fair comparisons in Insights:** "The 20 before" now needs 20 games, and fewer than five games are no longer
  compared with other players.
- **Principle notes about the centre:** They now count the centre squares each side covers, never more than four.
- **Custom grade names:** A grade name with HTML in it now shows as plain text on the Retry card.
- **German and Spanish wording:** Fixed many grammar mistakes, missing articles and wrong terms in the interface and coach notes, including
  the line study, principle explanations and the promotion hints.
- **Documentation:** Corrected the notes on review links, Stockfish 16 on Apple silicon, the voice list, CI and file names, and added the
  board recognition model to the third-party notices.
- **Positions stay on your computer until you ask:** The Analysis board no longer looks positions up in Lichess's
  opening database by itself. A button in the opening explorer turns that on, and OpenPly remembers your choice.
- **Removing an account during a sync:** OpenPly now asks you to wait until the sync has finished, so the games you
  remove no longer come back.
- **Restoring a backup:** A backup can no longer turn on analysis during games. That still needs the Fair Play warning.
- **Updating a .deb installation:** The update now says that you install the downloaded package yourself.
- **Accuracy in the library:** A game's accuracy now appears as soon as its analysis is done, and updates when you
  deepen it, instead of after the next restart.
- **Engine light:** The light in the sidebar and in Settings stayed orange and said "analysing" after the last game
  was done. It now turns green as soon as the engine has nothing left to analyse.
- **Capital letters in coach notes:** Sentences in the coach card, such as "The engine continues...", now start with
  a capital letter. Exported notes and read-aloud text use the same wording.
- **Move list starts at the top:** Starting a review could show the move list still scrolled down from the last
  game or visit. It now starts at the first move, and going back to the start position scrolls it up too.
- **Spoiler-free trial moves:** Trying a move during a spoiler-free replay no longer reveals its grade badge,
  best-move arrow, or the game's opening.
- **Game-ending moves on the Analysis board:** Checkmate, stalemate, and draws by insufficient material now get
  grades and notes in Review mode and in explored variations instead of staying ungraded.
- **Fast moves while exploring:** Playing moves faster than the engine can evaluate each position no longer
  leaves the last move ungraded, and the fallback notice now appears in German and Spanish too.
- **Steadier coach card and opening header:** On moves with a principle lesson in smaller landscape windows,
  the coach card now keeps its height and scrolls its content instead of running under the controls. While
  exploring a variation, the opening header shows the explored position's opening rather than the game's.
- **Keyboard focus while exploring:** Pressing Enter on Undo in the coach card keeps the focus there instead of
  losing it.

## [0.3.0-6] - 2027-01-01

### Added
- **Move grades while you train:** The grade of your move now shows as a badge on the piece in Today,
  Puzzles, the Woodpecker Method and Practice, as it does in Game Review. Turn it on or off with Move grades.
- **Strong moves are no longer mistakes:** In Today, Puzzles and the Woodpecker Method, a best, brilliant,
  great or excellent move that is not the answer is named as such and taken back, and you can try again.
  It does not count as a miss, and the Woodpecker clock waits while the move is checked.
- **A single hint:** Today and the Woodpecker Method have a Hint button. For a puzzle or an opening move it
  points at the piece to move without giving the move away.

### Changed
- **Why the mistakes happened:** The game summary now explains every blunder, mistake and miss, where it used to
  cover blunders only and often said "No serious errors". Each cause lists its moves, and a click opens the move.
  A miss says what the best move would have won, such as a mate, a fork or a free piece, and errors that lose no
  material can be named too: an exposed king, a passed pawn, a winning position thrown away. Games you have
  already analysed gain this without a new engine run, and no grade, accuracy or rating changes. Where
  no single cause stands out, the better move is shown.
- **Choose how far to deepen a game:** The Deepen buttons in the review and the Library now offer every
  deeper setting above the current depth. A quick depth-12 analysis can go to 18 or 24, for example, or
  to your own depths. With only one deeper setting left, the button goes straight there.
- **Faster with large collections:** Importing games, opening a Library with many accounts, tagging many games at
  once, creating Woodpecker sets, Insights and opening reviews all take less time. Results stay the same.

### Fixed
- **Blunder causes:** A piece given up for mate or for a pawn with check is no longer called hung, and pins,
  discovered attacks, forks and lost defenders are only named when the board really shows them.
- **Promotion picker in training:** Promoting a pawn in Today, Practice, the Woodpecker Method or the
  Clock trainer showed an almost invisible picker, so no piece could be chosen. It has its full size again.

## [0.3.0-5] - 2026-12-31

### Added
- **Search your library for a position:** Both the Analysis board and Game Review can now find every
  Library game that reached the position on the board (matching pieces, side to move, castling rights
  and legally possible en passant, ignoring move counters) and open any match at that move. Backed by
  a compact sidecar position index built in resumable background steps without blocking startup or
  changing the archive schema.
- **Local Syzygy tablebases and extra UCI options:** Under Settings → Engine (in a collapsible section),
  you can point supported engines to a local Syzygy folder (checked and reported when missing or empty) and
  tune a small set of safe extra UCI options offered by your engine, validated against its limits with a
  one-click reset to defaults. Analysis caches stay isolated whenever evaluation-affecting options change.
- **Optional Lichess token for account sync:** Under Settings → Accounts, you can save a personal Lichess API
  token (with no permissions enabled) in your system keychain for faster downloads and games the public export
  leaves out. Syncing without a token keeps working as before, and the token is only ever sent to
  `https://lichess.org`.
- **First-start checklist:** New setups now show a short, dismissible checklist in Library — find the
  engine, link an account or import a game, and open a first review. Steps tick themselves from the
  real state, existing setups with those steps done do not see it, and turning first-time tips off or
  on in Settings controls it too.

### Changed
- **Premoves in calculation drills:** With Premove on, the pieces now stay where they are while you queue moves for
  both sides, like premoves on chess.com. The squares are marked and numbered in order. Right-click or Escape
  cancels them all, Backspace or Z takes back the last one, and holding V shows the starting position again.
- **Puzzle solution playback:** "Show solution" in Puzzles, Today and Woodpecker now plays the solution
  on the board move by move from the starting position, highlights each move as it plays, stops immediately
  on any step or navigation action, and skips automatic playback under reduced motion.
- **Game Review layout:** On wide windows the move list now has its own full-height column on the far
  right, so many more moves show at once and the coach, explorer and compare panels get the room it used
  to take. The board keeps its size. Smaller windows, portrait monitors and a pinned board keep the
  previous layout, and a narrow list no longer lets times run into the next move. With the extra room,
  “Why this grade?” starts open. Prefer the old look? Set Review layout to Classic in Settings.
- **Analysis board layout:** Wide windows show the moves in their own full-height column here too, beside the
  evaluation and Coach. Analysis board layout in Settings brings the single panel back.
- **Library speed:** Opening the Library and running broad rating or opening searches on large archives now load
  the first page from indexes in order, without scanning or sorting every game first, and fetch the total count
  after the page appears.
- **Large selections:** Queueing thousands of games for analysis, or stopping or deleting them while they wait,
  no longer stalls. Exporting games without coach notes is about ten times faster, and checking a downloaded
  update needs far less memory.
- **UI responsiveness and startup size:** Stepping through large analysis trees, live engine updates, spoiler-free
  replay, long coach conversations, and Library selections now update incrementally instead of rebuilding the whole
  panel, and unused interface languages load only when selected.
- **Faster start with many games and puzzles:** The app starts much sooner when it holds puzzles from your own games,
  and due puzzles and Insights load faster on large archives.

### Fixed
- **Small windows and large text:** Dialogs, buttons, the bottom bar and the Review board now stay readable and
  within reach in the smallest window and with text at 200 %.
- **Puzzles in medium windows:** The board was missing in windows about 700 to 860 pixels wide. It is back.
- **Many small display fixes:** German and Spanish now show accuracy and percentages in their own notation,
  messages stay readable above dialogs, Escape closes the paste panel on the Analysis board, a paused queue
  no longer says it is analysing, and several cramped or repeated labels and buttons are tidied up.
- **Chess.com daily and live games with the same number:** Chess.com numbers daily and live games
  separately, and OpenPly now stores daily games under their own id so both are kept when a daily
  game and a live game share a number. Existing saved games, analyses, deletions, links and older
  browser extension ids continue to work.
- **Missing Chess.com games:** Chess.com changed the links in its games in December, and OpenPly took some games
  for copies of others or for games you had deleted. They stay apart now. The first sync after this update reads
  all your Chess.com games again and brings the missing ones back.
- **Failed account sync:** When Chess.com or Lichess cannot be reached, OpenPly now tries again up to two times and then
  says what went wrong and what to try, in one readable line instead of a raw web address.
- **Analysis count in the sidebar:** The number on Library stays on one line inside its badge, also at "99+".

## [0.3.0-4] - 2026-12-30

### Added
- **Search the Library** by opening name or ECO code, by date and by opponent rating, under More filters.
- **Save a game from the analysis board:** The Moves card has a "Save to library" button that asks for the players,
  result, date and your side. Side lines, notes and a set-up starting position are kept.
- **Practice from a recent game:** Pick one of your games, step to a position and play on from there. After a
  practice game you can open it in Review, also straight at one of your mistakes.
- **Export many games at once:** Export PGN for selected Library games now offers grades, evaluations, clocks and
  coach notes, and shows its progress.
- **Preferences in backups:** A backup can include your preferences, and restoring asks whether to use them. Keys,
  tokens, engine programs, folders and server addresses are never included.
- **Rename and delete** opening repertoires and Woodpecker sets. Renaming keeps your progress.
- **Board look and sounds:** Five board colours, four piece sets and move sounds with a volume. Sounds are off by
  default.
- **Keyboard shortcuts:** Press ? to see the ones for the current screen. Ctrl+K or / jumps to the search in the
  Library and in the Insights openings list.
- **Browse buttons** in Settings for the engine, the watched folder and the update build folder.
- **Tour and first-time tips:** A short tour shows new users around, and one-line tips above a screen point out
  what may be new. Turn them off or on again, or repeat the tour, under Settings → Tips and tour.
- **Faster analysis:** When analysis takes a while, a tip offers three switches: use more of the computer, a
  quicker analysis, and looking up known positions on Lichess. They stay off until you turn them on.
- **Premove in calculation drills:** An optional switch above the board. Play the whole line on the board, your
  moves and the replies you expect, and score it when you are done. Off by default, so the pieces stay locked.
- **Downloads of `openply-mcp`:** The optional program that lets an AI agent annotate your finished games is now
  ready-made for Windows, Linux and Mac on the release page. No Rust needed.

### Changed
- **Puzzles:** "Next puzzle" after the Daily puzzle goes back to the mode you came from, or to Themes. It no
  longer starts a rated puzzle you did not ask for.
- **Coach AI:** In answers about a whole game, a numbered move is checked against the move played at that point.
  When it is unclear which moment is meant, the move is shown as not checked.

### Fixed
- **Dates:** A game with a date but no time shows that date in every time zone, and is found by it.
- **Think times:** Times that versions before 0.3.0-3 made up for correspondence games and games without a time
  control are removed once. Recorded times stay.
- **Practice games** that start with Black to move are saved with the right move numbers.
- **Translations:** The puzzle setting "Accept moves rated" and the results of conversion challenges are now in
  German and Spanish too.
- **Mac:** Opening Settings no longer asks you to install Apple's command line developer tools. Only building
  OpenPly from a branch needs them.
- **File dialogs** belong to the OpenPly window, so they no longer open behind it.
- **Old backups:** An engine program named in a backup is left out unless this computer already uses it.

## [0.3.0-3] - 2026-12-28

### Added
- **Annotated games for AI agents:** `openply-mcp` is a separate, optional program that lets an agent such as
  Claude or Codex have a finished game graded by your Stockfish and commented by the coach. It is not in the
  installers and the app does not use it. See `crates/openply-mcp/README.md` to build it and set it up.
- **Go through a pasted game on the analysis board:** Copy a game, for example from Chess.com, and press Ctrl+V
  on the analysis board, or use the new Paste PGN button. The game opens at its first position, turned to your
  side if you linked your account, and is not saved. A line above the board shows whose game it is and has a
  Save to library button. The board asks before a paste replaces moves you have not saved.
- **Arrow style:** Settings → Review now offers Lichess-style arrows: slim and straight, also for knight moves,
  with circles around marked squares. The choice applies to every board and to shared move images. OpenPly's own
  arrows stay the default.
- **Stockfish at your strength:** Practice → Play from position has an adjustable Stockfish. Set its Elo, or under
  Advanced its Skill Level and how long it thinks. Your choice is remembered.
- **Claim a draw:** In practice games you can claim a draw after the same position three times or 50 moves without
  a capture or pawn move, and in a drawn endgame lesson once you have held it for 10 moves.
- **When missed puzzles come back:** Settings → Puzzles sets after how many days, with an optional range so that
  the day is a surprise. The default is one day. Missing a puzzle again no longer pushes it further away.
- **Rated switch for puzzles:** Puzzle Rush, Themes, Daily, Your mistakes and Today each have one, off by default.

### Changed
- **Import:** After importing a single game, "Open game" opens it, also when it was already in the archive.
- **Grading:** Checkmate is always at least Best, more real sacrifices earn Brilliant, and a blunder that starts
  with an even trade names what was really lost. Opening principles are judged more fairly, and a rating of 0
  counts as unrated. Analysing a game again after a grading update refreshes its grades without a new search.
- **Clock and Calculation training** judge your moves by the same grades as Review.
- **Puzzle rating:** Only rated puzzles change it now. The others still count for history, streaks and repeats.
- **Puzzle Rush** starts easy, gets harder and varies more. Rated and theme puzzles stay near your rating.
- **Practice opponents** without Maia play closer to their rating from about 1300 Elo upwards.
- **Insights:** Conversion compares your win rate, blunder patterns need at least 20 games, and the openings
  baseline includes games without an opening name. Charts over more than 1,200 games keep the oldest and newest.
- **Small windows:** The review tools sit below the player bar and the move strip stays visible above the
  buttons. The pinned comparison board fits its card.
- **Settings:** "Highlight key moves for" appears only once and says that Tour and autoplay use it too.

### Fixed
- **Games that seemed to be missing from the Library:** A PGN copied from Chess.com has no start time and was
  sorted below every other game of its day. It now takes its place by the time it ended. Import the PGN again,
  or sync it, to correct a game you already have.
- **Interrupted sync:** The Library now shows the games that were saved before a sync stopped with an error.
- **Two games with the same moves:** Two games against the same opponent with the same moves and result, such as
  quick resignations, are no longer stored as one. Import the PGN of a game lost this way to get it back.
- **Library:** Games saved by the browser extension now appear when you return to the Library or the window.
- **Saved reviews that cannot be read:** OpenPly now says so instead of analysing the game again and replacing
  them. The coach and the annotated PGN export no longer act as if there were no review either.
- **Closing OpenPly:** The engine stops properly, a finished analysis is kept and an unfinished one continues at
  the next start.
- **Hung engine:** Cancelling takes about two seconds instead of up to ten minutes. The analysis board no longer
  freezes while changed engine settings wait, and a game you cancel and request again is analysed.
- **Speed:** OpenPly starts faster with many games and stays responsive while it syncs, saves, grades or asks the
  coach. Cancelling an update works at once, even when the download has stalled.
- **Online evaluations:** A service that is offline is skipped for 15 seconds at a time instead of slowing down
  every position. A "busy" answer from chessdb.cn is no longer remembered for 30 days.
- **Settings changed at the same moment** are both saved, and your coach personality stays selected when you
  change something else.
- **Import:** A quick analysis no longer replaces a deeper one in games that end in mate or stalemate. Set-up
  positions can be exported and imported again. A game without moves no longer passes its players on to the next.
- **Think times** are no longer invented for correspondence games or unknown time controls. Importing a copy that
  has the time control adds it to the game you already have.
- **Sync:** Lichess games you deleted stay deleted, and a Chess.com account without games can be linked.
- **Screenshot positions** stay private when the PGN headers are in another order.
- **Practice:** Endgames cope with the 50-move rule and choose the best defence more often, and your move is kept
  if the engine fails. A White and a Black repertoire with the same name no longer replace each other. The mini
  review shows the better move in normal notation, names grades in your language and says where your game was saved.
- **Puzzles:** Solving after the move hint no longer counts as solved. Puzzles from your own games accept another
  forced mate. A damaged best streak repairs itself, and Woodpecker no longer reports a false save error.
- **Practice games** from the normal start are no longer linked to an unrelated game.
- **Insights:** Daily games no longer distort the time-loss and Clock numbers, games with an unknown result no
  longer count as thrown away, and the colour, speed, hour and platform rows open their own example games.
- **Coach:** An ordinary recapture is no longer called winning material, nor an even trade a failed sacrifice.
  Skewers and trapped pieces are named only when they win something, and the buttons no longer give away a
  better move that is still hidden.
- **Coach AI** no longer presents a move from another moment as possible now, checks a claimed check or mate, and
  understands German and Spanish piece letters. The model list also works with a key from the environment.
- **Reviews and journal notes** are no longer lost when saving fails. Accuracy by phase and after retries is
  calculated like the main accuracy. A newer note written while the archive was not available is kept.
- **Keyboard:** Focus stays in place when lists and engine lines update, and shortcuts no longer act behind an
  open dialog.
- **Late answers** no longer show up in another game.
- **Error messages:** OpenPly now says when it cannot read the analysis queue, move a game to the front or open
  a link.
- **Opening descriptions** that Wikibooks could not deliver properly are tried again instead of staying hidden for
  a week.
- **Browser link:** Installing or removing it no longer flashes a console window, and Settings recognises an
  outdated link program. Links into OpenPly are checked more strictly.
- **Translations:** More of the app is in Spanish and German.

## [0.3.0-2] - 2026-12-27

### Changed
- **Coach AI and `OPENAI_API_KEY`:** This environment variable is now only used with OpenAI's own servers.
  For another server, save its key in Settings → Coach AI or set `OPENPLY_COACH_AI_API_KEY`.
- **Clock exercises** accept typed moves, so they can be done with the keyboard alone.
- **Release notes:** The GitHub release page now shows the changelog of the version.
- **Review coach card:** The buttons below the coach take one row that keeps its height, which leaves more room
  for the text. Retry, Best and Show stay one click away, the coach's questions are in the Ask menu, and Train
  this position, Explore and the rest are in the menu beside it.

### Fixed
- **Read aloud:** A coach note rewritten by your model is now read in its rewritten words. If the rewrite is
  still on its way, the voice starts with the headline and continues when it arrives.
- **Analysis board:** The panel beside the board stays still when a piece moves. Each card keeps its size and
  its last result until the new one is there, and the panel no longer scrolls by itself.
- **PGN import:** A comment over several lines after a result, or an extremely long line, no longer makes
  the import skip the next game.
- **Saved Coach AI key:** The key is stored together with its server, so restoring a backup made for another
  server no longer sends it there. Settings says when a key was left out for this reason. Going back to an
  earlier version means entering the key again.
- **Keys and tokens** are no longer lost when moving them into the system keychain fails. Settings now also
  says that copies made before an upgrade can contain them.
- **Restoring the wrong file:** A database that OpenPly cannot open is refused before anything is replaced.
- **Ratings that arrive during an analysis:** The game is now graded with them.
- **Insights by time of day** uses the clock that applied when each game was played, summer or winter time.
- **Ply Link** accepts only finished games for the archive and for review after a live game.
- **Stockfish releases** found by a check can still be installed when the list has been open for over an hour.
- **Updates:** An interrupted download no longer leaves a partial installer behind.
- **PGN links** may contain apostrophes.
- **Small windows:** The coach's explanation, the player names and the buttons after an import are no longer
  cut off or covered.
- **Train tabs** keep keyboard focus when you move between them with the arrow keys.
- **Voice settings:** The descriptions of engines and voices are now translated into Spanish and German.

## [0.3.0-1] - 2026-12-26

### Added
- **Opening panel on the Analysis board:** A collapsible panel below the moves shows the name, ECO code
  and a short description of the opening on the board. It follows every step and variation, and keeps the
  line's last opening once play leaves the book. OpenPly's own descriptions cover many more openings and
  work offline. Settings → Cloud has a new switch, off by default, that shows English text from Wikibooks
  ("Chess Opening Theory", CC BY-SA 4.0) instead. It sends Wikibooks the opening moves on the board and
  nothing else, and never sends boards set up from a FEN or a screenshot.
- **A coach with more to say:** What the coach notices on the board, such as a developing move, a capture,
  a check or a new weakness, is now put in at least four different ways, and every personality has about
  twice as many phrases. Notes repeat themselves far less within a game, and two games with the same
  opening no longer begin with the same comments.
- **The coach looks at the board first:** Notes now point out concrete things a move changed, such as a battery,
  a first defender, a blockade, connected rooks, an escape square for the king, a weakened square or the
  loss of the bishop pair. Generic lines about the engine's rating are now rare on good moves.
- **Eleven more tactical patterns:** Double and discovered checks, removed defenders, deflections, decoys,
  interference, in-between moves, desperados, X-rays, batteries and zugzwang are recognized in the coach's
  notes, Insights and Why not, and used as puzzle themes where one matches. A skewer is now named only when
  it wins something.
- **Your daily mix:** Today in Train starts a session of about 5 to 15 minutes from due repertoire moves,
  your own mistakes, puzzles you missed, weaker themes, an endgame lesson and a short surprise. Each
  exercise says why it is there, and the recap shows accuracy by theme and what comes back when.
- **One coach:** The coach's note, its questions and the answers from your own AI model are now one
  conversation in the coach's card. Each answer says whether it is built in or which model wrote it.
  Without a model everything but typed questions works. To keep the two apart, use Settings → Coach AI →
  Keep Ask Coach apart.
- **A coach you can talk to:** Answers lead on to further questions, such as "What if I had played
  Nf3?" or "Did my opponent see it?", on good moves as well as mistakes. On the summary the coach talks
  about the whole game: where it turned, what went well, what to work on and which moment to replay.
- **The coach in Today:** The coach opens, comments on and closes each daily session, in your chosen
  personality and length. Turn it off with "Coach comments". Ask Coach is there too once an exercise is
  finished.
- **The coach in Insights and Analysis:** The coach now answers there without a model. In Insights it says
  what to work on first, how sure that is, which games show it and what to train, and it opens those games
  or starts the training. On the Analysis board it says who is better, what the threat is, what the
  engine's move does and what the move you tried changed.
- **Puzzle feedback:** A wrong move now shows a check, capture, mate or stalemate it allows. You also see
  your best run of solved puzzles, which survives days off, and can turn on short sounds.
- **Analysis queue settings:** Choose what pausing does to a running game, what Prioritise does while the
  queue is paused, whether opening a waiting game moves it up, and how the queue starts with OpenPly
  (Settings → Analysis).
- **Coach personalities:** Choose Classic, Mentor, Tactician, Strategist or Competitor in Settings →
  Review. They differ in what they notice first and how they talk; the analysis behind them is the
  same. Ask Coach and reworded notes use the chosen one too.
- **How much the coach says:** Brief, normal or detailed.
- **The coach remembers the game:** Notes and the summary refer back to turning points, comebacks, runs
  of strong moves, repeated errors and time trouble.
- **Ask the coach back:** "Why?", "What should I look for?" and "Show me the plan" on a reviewed move.
  The answers come from the stored analysis, without a search or an online service.
- **Key-moments guide:** "Take the tour" now opens a panel that shows where you are among the game's
  key moments, which ones you have seen, and what the current move cost, from the stored analysis.
  Switch between your moves, your opponent's or both, jump to any moment, and at the end return to
  the ones you skipped or retry the unsolved ones. It says so when the analysis is unfinished, still
  running or covers only part of the game. More → Key moments opens it at any move. When the review
  stops at both sides, the summary also offers a tour of your own moves.
- **Ask Coach progress:** While an answer is on its way, the coach shows which skills it loaded
  (opening theory, middlegame plans, endgame technique, tactics, whole-game review or archive
  patterns) and, for models that share their reasoning, its latest two lines.
- **Saved training results:** Clock, Calculation and Blunder Shield results are now stored in your
  library, so backups include them. Blunder Shield shows how many traps you have avoided. Clock and
  Calculation totals from before are kept and marked as undated. Deleting a game deletes its results.
- **Expand the coach:** A button on the Ask Coach header gives the conversation the room of the
  panels around it, in Review, Analysis and Insights.
- **Ask Coach in more places:** It is now in Train once an exercise is finished, in the game summary and
  in the key-moments guide. It suggests questions, says which move or game an answer is about, and
  offers to show the line, retry, train the position or open the game.
- **Notes in your model's words:** An opt-in setting lets your model reword the coach's notes. The
  built-in note stays if the model is slow, fails or names a move that does not check out.
- **Coach AI setup:** Settings can find Ollama on this computer and test the connection.
- **Browser extension:** A small OpenPly extension for Firefox, Chrome, Edge, Brave and Chromium sends
  a finished Chess.com or Lichess game to OpenPly, shows whether it is reviewed, and opens it. It works
  only when you click it and stops at games still being played. It is not in the browser stores yet.
- **Ply Link in Settings:** Install, repair or remove the browser connection, and check it. Each
  problem comes with its cause and what to do.
- **Log files and Diagnostics:** OpenPly now writes redacted log files in the `logs` folder inside the data folder: `openply.log`
  for the app and `openply-link.log` for the browser connection, each three files of at most 1 MiB. Panics
  on any thread are recorded with their place and message, and the old `link.log` is removed at the next
  start. Settings → Diagnostics opens the log folder and shows the diagnostics text, with the version,
  system details, recent warnings and errors, before you copy it for a bug report. The startup error
  dialog names the folder too. Nothing is sent.
- **A choice before the upgrade:** If OpenPly cannot copy your archive before upgrading it, it says why
  and how much room is missing. You can try again, continue without a copy or quit.
- **The copy from before an upgrade:** OpenPly says once where it kept the copy and how to go back. You can
  delete the copy in Settings → Backup and restore after you confirm.
- **Games behind the charts:** The phase, blunder cause, clock, colour, speed and hour charts in
  Insights now open games. Where the report does not say which games a chart counted, it offers your
  least accurate games and says so.
- **Openings in your language:** The Wikibooks text in the opening panel can be translated into any language
  with your own Ask Coach model. It is off by default, and only the Translate button sends the text.
- **Read selected text aloud:** Select text on any screen, right-click and choose Read aloud. It uses the
  voice for that language from Settings → Voice, says chess moves in words, and has a Stop button.
- **Voices for nine more languages:** Settings → Voice offers downloadable voices for Spanish, German, French,
  Italian, Brazilian Portuguese, Dutch, Polish, Russian and Ukrainian. Each language keeps its own voice.
- **Reasoning level for the coach model:** Settings → Coach AI has a Reasoning setting for how long your
  model may think before it answers.

### Changed
- **One design:** Tabs, buttons, links, headings and page widths look the same on every screen, in both
  themes. The coach has more room beside the board in Review and speaks in one card on the summary, with
  its line about the game first.
- **After a missed exercise** in Today, "Try again" is the main button.
- **Faster review and Library:** Stepping through moves, engine progress updates and scrolling a large
  Library respond faster, and the Stop button keeps keyboard focus while progress updates.
- **Review opens with what is known:** Opening a game that is still being analysed shows the grades already
  available at once and adds more as the first pass runs. That pass starts near the move you are viewing.
- **Coach personalities** now ask different questions first and repeat themselves less over a long game.
- **Exercises from your games:** In Train, an exercise from a reviewed game starts with what the coach
  said about that move.
- **Session recap:** The recap in Today is laid out in cards and leaves out themes such as "Short" and
  "Master", which Today no longer picks to practise either.
- **Missed puzzles come back:** Starter and downloaded puzzles you miss return after 1, 3, 7 and 21 days,
  until you solve them. Trying again in the same exercise keeps the first result.
- **Tricky badge:** The purple !? is now a round badge like the other move labels, on the board, in the
  move list, in the coach's note and in the summary.
- **Train this position:** A reviewed inaccuracy, mistake, miss or blunder now offers this on the
  coach card, including after a retry, in place of "Add to training" in the More menu. The card says
  whether it was added or already there, and Open exercise goes to it in Train → Puzzles.
- **Easier reading:** text is at least 12px (board coordinates stay at 10px on very small boards), follows
  the system's larger text setting up to 200%, and secondary labels in the dark theme are brighter.
- **Library filters:** Search, Platform, Speed, Result, Spoiler-free and Sort stay on the toolbar. The other filters
  and saved filters open with **More filters**, which shows how many of them are active.
- **Icon buttons** show their name on hover and on keyboard focus. Escape dismisses it.
- **Why the blunders happen:** Insights and the game summary now name nine more causes, so few blunders
  are left as "Other": a miscounted exchange, a fork, a pin or skewer, a discovered attack, a trapped
  piece, a removed defender, another tactical sequence, a dropped pawn and a promotion. "Hung a piece"
  also counts a defended piece lost to a cheaper one. On 156 rated amateur games "Other" falls from 73%
  of blunders to none. Games already analysed are updated without running the engine again, and no
  grade changes.
- **Move grading (`openply-grading-17`)** — A critical reply to check can now earn Great
  when another legal king move exists and the engine's next choice costs more than 0.20
  expected points. Delivering checkmate no longer earns Great, and
  neither does moving the king out of check to its only legal square.
  A near-best move can now earn Brilliant for leaving a newly attacked piece hanging. In a lost
  position, losing material is no longer graded a Mistake for that alone when the best line loses at
  least as much, or when the score hardly falls. Losses close to the edge between two grades are
  measured again from the neighbouring searches, which corrects some Inaccuracies and Mistakes.
  See the [report](docs/grading-17-errors.md).
  Existing games can be regraded from saved evaluations.
- **Move grading (`openply-grading-18`)** — Moving an attacked piece to the only square where it is
  safe no longer earns Great. In a won position, a king step out of check can now earn Great when the
  king had another square and the engine's next choice costs more than 0.20 expected points. A bad move
  that costs a single pawn, and only later in a quiet line, is a Mistake or a Miss instead of a Blunder.
  See the [report](docs/grading-18.md). Existing games can be regraded from saved evaluations.
- **Chess.com-style accuracy (`openply-grading-19`)** — It now follows the accuracies Chess.com shows for
  reviewed games. It used to read about 15 points too high, so most numbers drop, weaker games the most.
  Move grades and Lichess accuracy, the default, stay the same. It remains an approximation. See the
  [report](docs/accuracy-chesscom.md). Existing games can be regraded from saved evaluations.
- **Archive format (schema 18):** The archive is upgraded the first time this version opens it, to
  record which games and positions came from screenshots and to store training results. 0.2.0 and earlier refuse to open an
  upgraded archive. OpenPly first saves a copy next to it, named like
  `openply-before-upgrade-v16-20261222-180000.sqlite`; to go back, close OpenPly and your
  browser, move `openply.sqlite`, `openply.sqlite-wal` and `openply.sqlite-shm` (the last two may be
  missing) to another folder, then copy (do not move) the saved copy to `openply.sqlite`. With a large archive the first start takes longer. Close your
  browser and OpenPly before upgrading: a 0.2 link host or app that is already running keeps the
  archive open. Older copies are not changed by this and do not have the protection described under
  Fixed.
- **Ask Coach guidance:** The coach now loads only the guidance that fits the position: opening
  theory in the opening, middlegame plans until the endgame, endgame technique after that.
- **Ask Coach requests** ask the model to stream. Endpoints that refuse are asked again without it.
- **Ask Coach in Spanish and German:** Ask Coach and its settings are translated, and its errors say what
  to do. It is hidden while you retry or guess a move in Review.
- **The coach speaks Spanish and German:** Move notes, their questions and answers, the game summary, the
  Analysis talk, the threat and Why not panels, practice notes, Blunder Shield drills and the
  difficulty, thinking-time and pattern lines under a note follow the language of the app, also in a
  game that is already open. No native speaker has reviewed the wording.
- **Read aloud in your language:** Spanish and German notes are read with a voice of that language, from
  your system or downloaded. If there is none, OpenPly says so instead of using an English voice.
- **More Spanish and German:** The remaining screens and dialogs are translated, including Saved positions
  and variation trees, annotated PGN export, the Stockfish installer, line study, the pinned board, the
  promotion chooser, share and recap cards, date periods and review notices. Insights findings, review
  tools, step buttons, pause settings, key moments, theme and lesson names, the eight principles and
  common error messages are translated too; error messages keep paths, codes and other technical details.
  No native speaker has reviewed the wording.
- **Training a blunder cause:** "Train this" on a blunder-cause claim in Insights now serves only your
  positions with that cause. When none can be drilled it says so and substitutes no other mistakes.
- **Insights:** It now opens on up to three things to work on and whether you are improving. Openings,
  Tactics and mistakes, Time and conversion, and Progress have their own views and addresses. Each
  finding appears once, and the details of how it was measured and tested open on request.
- **Faster Insights:** Insights keeps a cache of per-game facts in a disposable `openply.sqlite.insights-cache` file
  beside the archive, so later visits and unchanged reports open much faster, including after a restart.
  It shows how many games it has read while it works. Deleted games are dropped from the cache, and an
  old or damaged cache is rebuilt from scratch.

### Fixed
- **Train without scrolling:** Every exercise in Train now fits a 16:9 window, with the board at the same
  size in every section. Headings, filters and controls sit in one column beside it.
- **Messages on every screen:** Short messages, such as why an action failed, now also show outside Review
  and inside dialogs.
- **Voice downloads:** The HFC male and Alan voices can be downloaded again.
- **Board editor alignment:** The amber markers on uncertain squares after a screenshot import now sit exactly
  on their squares, the pale strip around the board is gone, and the coordinates have the right size.
- **Going back after an upgrade:** Closing OpenPly now empties the archive's write-ahead log. Before, a
  log left behind could damage the saved copy when it was put in place of the archive.
- **Upgrade through Ply Link:** The archive is now also copied before the upgrade when the browser starts
  the link host before OpenPly has been opened. If it cannot be copied, the link host leaves the archive
  closed and OpenPly offers the choice.
- **Unfinished copies** of the archive are removed at a later start, once they are a day old. The app and
  the link host can copy the archive at the same time without disturbing each other.
- **Restoring a backup:** A restore is tried once. If it fails or OpenPly stops halfway, Settings says so,
  and it never runs again by itself over newer work.
- **Conversion challenges:** The engine's thinking time no longer runs on either clock, so the opponent
  cannot lose on time because the computer is slow. A finished challenge is saved only once.
- **Training results:** A late result in Calculation or Clock no longer replaces the exercise you moved on
  to, and leaving a practice game while the engine thinks no longer causes errors. Failed puzzle downloads
  and removals say what went wrong.
- **Live evaluation:** Moving quickly between positions on the Analysis board no longer stops the
  evaluation of the last one.
- **Cancelling an analysis:** A cancelled game stays cancelled instead of starting or showing as complete.
- **Editing clocks or ratings:** The game keeps the analysis profile it was graded with.
- **chessdb.cn evaluations** follow their own setting and are no longer labelled as Lichess cloud. A hidden
  cloud evaluation no longer replaces a visible local one.
- **Local-only games and Ask Coach:** Questions about your archive no longer send a remote model anything
  from games marked as local-only, such as the opponent or the result. Insights still counts them.
- **API keys:** Part of a Coach AI key can no longer remain in a shortened error message, and keys set
  through environment variables are kept out of the logs.
- **Coach accuracy:** The coach no longer says the queens are off when the recapture can promote to a queen,
  and a game that starts from a winning position gets no false turning point on its first move. Ask Coach
  drops earlier built-in answers that a new analysis has changed.
- **Insights figures:** A report no longer mixes old and new data when games change while it is made, the
  time-trouble rate cannot exceed 100%, a damaged cache is rebuilt, over-the-board and other PGN games
  appear as examples in the platform split, and charts no longer repeat a date when the clocks go back.
- **Ply Link on Windows:** Settings no longer says "Needs repair" when the user folder has letters such as
  "ö" in its name. Links with unexpected or malformed parts are refused.
- **Insights after a restore:** Restoring a backup clears the Insights cache of the archive it replaces.
- **Debian and Ubuntu:** A release candidate can be updated to the final version.
- **Game summary:** The summary of a balanced game starts with a capital letter.
- **Open exercise:** Review now finds the exercise in large puzzle collections too.
- **Ask Coach in Train:** On wide screens the conversation opens beside the board instead of over it.
- **Prioritise while paused:** Prioritising a game while the analysis queue is paused now analyses it, and
  the rest stays paused. It also works when another game was stopped halfway.
- **Flickering move label:** The label on the board no longer flickers while the AI coach is thinking.
- **Ply Link host:** Installed copies of OpenPly can now answer the browser extension themselves. The
  separate program this needed was never part of the installers.
- **Ask Coach answers:** An answer that arrives after you opened another game no longer appears in that
  game.
- **Questions your model did not answer** stay in view with the reason in Review and on the summary,
  on narrow screens too.
- **Review while analysing:** When a game is still being analysed, moves graded from a cloud evaluation,
  such as the opening, now show the coach's expanded explanation, grade breakdown, played and best lines,
  continuations, difficulty and Retry controls before the engine finishes the rest of the game. On the
  Analysis board, moves in the opening book show the opening name and why they are Book.
- **Coach quotes in your language:** The coach on Insights quotes findings in the reader's language, and
  its answers no longer look out of date after a language change.
- **Reduced motion:** The boards in Calculation and Clock respect the setting.
- **Settings section highlight:** Choosing a section near the end, such as Backup and restore, now keeps
  it highlighted instead of Updates, including after the window is resized.
- **Library keyboard order:** only the current row's tag button is a tab stop, like its other actions.
- **Narrow windows:** Insights filters no longer cut off their values, and Library names have more room.
- **Opening a game from the Library:** Clicking a row opens the game, while player and opening names lead
  to their own pages. Clicking beside the checkbox no longer opens the game.
- **Saved Coach AI key:** A saved key is only sent to the server it was saved for. To change servers, clear
  or replace the key first.
- **No request to GitHub at start:** OpenPly looks for newer Stockfish releases only when you press
  **Check for new releases** in Settings → Engine.
- **Outside links:** The links to the Lichess explorer and to the voice models now open in your browser.
- **Clock exercise:** Any move that gives checkmate earns full marks, and one built-in exercise with a wrong
  solution is corrected.
- **Importing another copy of a game:** A result that was missing is filled in even when the new copy has no
  extra moves, a longer copy no longer loses the clocks already stored, and a game that went differently no
  longer passes on its clock times.
- **Stopping an analysis** takes effect at once, also while it waits for cloud evaluations.
- **Replay without spoilers starts before the spoilers:** Spoiler-free in the Library hides results
  and accuracy, and opens games straight into the replay instead of the summary. Until you choose
  Reveal game, the clock graph, read-aloud and the shortcuts for the last, best and key moves no
  longer give the game away, and Back returns to the Library.
- **Key moments in custom starts:** The summary numbers key moments from the game's own starting
  position, so games that begin mid-way or with Black to move show the right move numbers.
- **Reviewed games:** A finished review counts as in progress again when a deeper analysis finds a
  key moment you have not seen.
- **Screenshot positions stay on this computer:** Ask Coach could send a position read from a
  screenshot to a remote model. Practising from it, or adding its line to a repertoire, also lost
  where it came from, so the saved game could later reach cloud evaluation, the tablebase, the
  opening explorer or Ask Coach. OpenPly now records the origin in the archive and refuses those
  lookups, and the browser extension is not sent the positions of such games. A game practised from
  a screenshot with an earlier version is recognised only if that screenshot was saved as a study.
  Exported PGN carries the restriction, so it still holds after the file is imported again.
- **Long coach answers:** In game review, a long answer pushed the question box and the move
  controls off the window with no way to scroll. The panel now scrolls, the controls stay in place,
  and a new answer opens at its first line.
- **Opening card at move zero:** Review and spoiler-free replay no longer say the starting position
  is outside the opening book. Until a line is named, the card reads "Opening not identified yet".
- **Inline reasoning:** `<think>` blocks some models write into the answer are no longer shown as
  part of it.
- **Insights coach:** Ask Coach now appears in Insights when Coach AI is configured.
- **Evaluation bar and screen readers:** While there is no score to show, as in a spoiler-free replay,
  screen readers now skip the bar instead of meeting a meter without a value.
- **Insights progress charts:** Clicking the highlighted time control again now clears the
  highlight and shows every time control equally. The Rating chart's time controls sit under its
  text, like the Accuracy chart's. The dashed cursor line no longer stays on the charts when you
  are not inspecting a game.
- **Review accessibility:** The accuracy chip and the moves in the move list are now announced with the
  text they show, including think times, so voice control can target them. The pace figures next to the
  think times are readable in both themes, also on the current move.
- **Insights refresh:** When a refresh fails, Insights says that the report on screen is the earlier one.
- **Insights accessibility:** Example games are announced by the text they show, and the "Weakness" tag
  is readable in the light theme.
- **Dialogs and keyboard focus:** Dialogs and promotion pickers now start with focus inside, keep Tab and
  Shift+Tab inside, close with Escape and return focus to the control that opened them. Review's More
  menus announce toggle items correctly, and the portrait move strip has valid list roles.
- **Small screens and large text:** The page has one main landmark; the German Review "More" button
  includes its visible text in its name; Spanish and German bottom navigation labels no longer break
  inside words; the compact 360x560 layout keeps the move arrows clear of the controls; small controls
  stay at least 24px with larger text; and Library rows keep readable text in the light theme.

## [0.2.0] - 2026-12-22

The first stable 0.2 release. It also includes everything in 0.2.0-1 below.

### Added
- **Stockfish versions:** Install any supported Stockfish release (19, 18, 17.1, 17, 16.1, 16)
  in one click from Settings → Engine, or switch between installed releases without downloading
  again. Automatic setup now installs Stockfish 19, using its universal builds, which add arm64
  Windows and Linux. Releases published after an OpenPly build (Stockfish 20 and later) are found
  through GitHub. Each is verified against GitHub's published SHA-256, and its executable digest
  is recorded at install.
- **Delete games:** Tick games in the library and choose Delete to remove them from the archive,
  with their analysis, tags, review progress, saved positions and decision-journal entries. A
  confirmation comes first; running or queued analysis of those games is stopped.
- **My games filter:** The library's ownership filter now offers "My games" (you played White,
  Black or both sides), the counterpart of "Not my games".
- **Backup and restore:** Settings → Backup and restore saves a copy of the archive and restores
  one. A restore is checked first, applied when OpenPly restarts, and keeps a copy of the archive
  it replaces.
- **Signed release checksums:** Release builds can sign `SHA256SUMS.txt` with minisign. When
  OpenPly is built with release signing keys listed, the in-app updater installs only releases
  whose checksums carry a valid signature for that release's tag.
- **Pre-release channel:** Settings → Updates → Include pre-releases offers release candidates.
  Stable stays the default and says when a newer candidate is hidden.

### Changed
- **Move grading (`openply-grading-16`):** On 191 held-out games agreement with Chess.com rises from
  63.7% to 68.4%, with 74% of its Blunders found instead of 63%. Moves are graded on Chess.com's own
  curve and scale, both measured from its reviews. Moves the engine rates as good as its first choice
  are Best, and Book covers 21,535 more positions from tournament games. A move that transposes back
  into theory is graded on its merits, and the next one is Book again. Games between players below
  1500 do not clearly gain. See the [report](docs/grading-16.md).
- **Faster large libraries:** The library list, the accuracy sort, the startup checks, the opening
  explorer and "find this position in my games" read far less of the archive. Importing games is
  faster too.
- **Faster puzzles:** Choosing the next puzzles, finding the daily puzzle and bulk imports are much
  faster on large databases. The first start after updating builds new indexes, which adds a moment.
- **Credentials in the OS keychain:** The Coach AI API key, the updater's GitHub token and the
  Lichess explorer token are kept in the system credential store (Keychain on macOS, Credential
  Manager on Windows, the Secret Service on Linux) instead of the archive. Saved values move there
  at the next start. Where no credential store answers, they stay in the archive as before.
- **Branch updates:** The updater's Branch mode builds `main` and branches GitHub marks as
  protected. Other branches need "Allow unprotected branches" in Settings → Updates.
- **Confirmations:** Deleting games, collections, studies and downloaded puzzles, and leaving a
  study with unsaved changes, ask in OpenPly's own dialog instead of the system one.
- **Smaller desktop bundle:** The browser-preview sample data is no longer part of the desktop
  app's main script.
- **Translations:** Library, Import, the Train sections, the Analysis Board, board editor, Review
  panels, opponent preparation and the opening explorer are now available in Spanish and German.

### Fixed
- **Startup errors:** When OpenPly cannot start, for example because the archive cannot be
  opened, it shows a native error dialog with the reason instead of closing silently.
- **Resumed analysis queue:** Games still queued when OpenPly closed are analysed after a restart.
  They used to start before the engine scan had finished, fail for want of an engine and be dropped.
- **Games that change during analysis:** When an account sync or watched PGN adds moves to a game
  that is being analysed, the analysis starts over instead of storing grades for the old moves. A
  pass that cannot be stored now ends as failed, never as complete.
- **Switching engines:** The analysis board, coach and practice use a newly chosen engine or thread
  count right away (or once running games finish), and one engine's cached evaluations no longer
  seed another's analysis after a switch.
- **Why Not** now grades alternatives with Review's rating-adjusted curve while
  keeping the displayed win probabilities. **Your Mistakes** uses the same loss
  bands and still checks whether a retry actually improves the stored loss.
- **Deleted games** are no longer brought back by the watched folder, account sync or Ply Link.
  Importing one by hand restores it.
- **Repeated imports** of an unchanged game count as duplicates instead of updates.
- **Watched PGN files** with games that failed to store are retried.
- **Linked accounts** that differ only in capitalisation are merged, keeping their sync progress.
- **Configured engine:** A failed startup probe no longer replaces your chosen engine. OpenPly
  uses a fallback for the session and tells you.
- **Evaluation cache:** Only positions searched by the selected engine are cached under it.
  Earlier cached results are not reused.
- **Review** shows the first analysis of a game opened while another was still refreshing.
- **Puzzle writes** wait for other database writers instead of failing at once.
- **Library** analysis badges no longer overflow their column.

## [0.2.0-1] - 2026-12-20

### Added
- **Grading update notice:** After an update that changes the grading rules, a one-time dialog
  explains what changed and offers "Update N games now" (regrades from stored engine results, no
  re-analysis) or "Later", which leaves an Insights banner. New users never see it.

### Changed
- **Mating sacrifices (`openply-grading-15`)** — A qualifying sacrifice that finds the
  fastest mate can earn Brilliant when another move also forces mate. Two additional
  Chess.com Brilliants matched in 191 games.
- **Mistake, Miss, Blunder, Great and Book (`openply-grading-15`):** Grades now consider the
  material a move loses, not only the evaluation. Forced mates follow a fixed table, Great
  recognises moves that punish a mistake, and Book follows transpositions. On 191 held-out games
  agreement with Chess.com rises from 59.0% to 63.7%, and F1 by 11 to 16 points in each of
  the five classes. Fewer moves are called Blunders: precision rises from 41.5% to 73.1%, while recall
  falls from 70.1% to 62.5%. Players below 2300 are graded more strictly
  ([report](docs/grading-15-weak-classes.md)).
- **Brilliant detection (`openply-grading-14`):** Held-out Brilliant precision 54.9% to 84.1%,
  recall 16.3% to 79.5%, F1 25.2% to 81.7%; overall agreement 58.0% to 59.0%. Chess.com parity is
  preserved for `8.Bxf7+` (Best, not Brilliant).

## [0.1.0] - 2026-12-20

### Added
- **Desktop shell and archive:** Local-first Tauri 2 and TypeScript desktop app (`apps/openply`)
  backed by a SQLite archive (`openply.sqlite`) with virtualized Library browsing, PGN import and
  editing, watched PGN folders, Chess.com and Lichess public account sync, tags, collections,
  favourites, and saved filters.
- **Game Review and grading:** Progressive multi-pass UCI engine analysis (default depths
  12 / 18 / 24), parallel Stockfish rechecks for major swings, expected-point move grading (Lichess
  and chess.com-style accuracy), deterministic coaching notes (`openply-coach`), 8 practical chess
  principles (`openply-principles`), opening theory and repertoire deviations, resumable review
  sessions, tricky review stops, decision journal calibration, saved bookmarks/notes/named branches,
  and annotated PGN export.
- **Optional Ask Coach (Coach AI):** Opt-in, off-by-default conversational coach supporting local
  Ollama and OpenAI-compatible endpoints (including environment-variable API keys), model discovery
  and pinning, per-box model selection, whole-game and archive grounding, and `shakmaty` move
  verification on every reply across Review, Analysis, and Insights.
- **Insights:** Archive analytics with Benjamini–Hochberg false-discovery screening (`q = 0.05`),
  recurring principles, 5-axis skill profile and cohort benchmarks, motif index, ladders, game
  bands, coach brief, opening explorer, move-classification pie chart, calendar month/year filters,
  and local 2400 × 1600 PNG recap card export.
- **Train hub:** Unified **Today** daily plan alongside **Puzzles** (Rated, Puzzle Rush, Themes,
  Daily, Your mistakes, Stats, Database with 300 CC0 starter puzzles and full Lichess DB import),
  **Woodpecker Method** fixed repetition cycles, **Blunder Shield** timed mistake drills,
  **Practice** (curated endgames with optional Lichess Syzygy tablebases, spaced-repetition
  repertoire drills, clock-restored conversion challenges, Maia-2 ONNX opponent, Play Coach mode),
  **Calculation** drills, and **Clock** management trainer.
- **Analysis Board:** Branching variation tree, preview lines, visual board editor, offline
  screenshot/paste-image board recognition (`board.onnx` with piece-template fallback),
  Multi-Engine Compare, Depth Stability tracking across passes, infinite position analysis, and
  saved local studies.
- **Offline neural voice:** Optional local read-aloud TTS via `onnxruntime-web` and eSpeak NG
  (`phonemizer`) with 16 pinned, SHA-256-verified English voice downloads (Kokoro 82M, Kitten TTS
  0.8, and 10 Piper voices) served over the read-only `openply-voice:` scheme.
- **Opponent prep and deep links:** Player preparation views (`#/player/<platform>/<username>`)
  and validated `openply://` deep links.
- **Ply Link (WIP):** Work-in-progress `openply-link` native-messaging host scaffold (currently
  greyed out and disabled in Settings while browser extension support is under development).
- **Localization and accessibility:** Complete English, Spanish, and German UI catalogs with
  independent regional number/date formatting, localized Coach templates, dark/light contrast unit
  tests, reduced-motion helpers, and automated axe-core WCAG 2.2 A/AA audits in CI.
- **Engine installer and updater:** One-click SHA-256-verified Stockfish 18 installer (with UCI
  probe and launch re-verification) plus a checksum-verified GitHub Releases in-app updater
  (`SHA256SUMS.txt` required before staging) with graceful API rate-limit handling.
- **Packaging and release gates:** Cross-platform CI and release workflows (`.github/workflows/`),
  Windows NSIS/MSI, Linux `.deb`/AppImage, opt-in signed/notarized macOS `.dmg` builds, release
  preflight and asset-gate scripts (`tools/release/`), full icon sets, `LICENSE`
  (`AGPL-3.0-or-later`), and `THIRD_PARTY_NOTICES.md`.

### Security
- Hardened desktop shell with least-privilege Tauri capabilities (`core:event:allow-listen` and
  `allow-unlisten` only), `withGlobalTauri: false`, strict CSP with COOP/COEP isolation, validated
  `openply://` deep links, strict UCI engine path checks, read-only `openply-voice:` and
  `openply-maia:` custom schemes, sealed-live analysis gated off by default behind explicit Fair
  Play acknowledgement, and scrubbed repository paths/captures ahead of public release.

### Fixed
- Centered Chessground boards cleanly inside Train and Analysis frames and improved matchup/time-control
  spacing in the Review header.
- Resolved Train section listener leaks, serialized settings writes, light-theme contrast issues,
  and Coach AI drawer collapse behaviour.
- Fixed host-independent link path assertions, Windows test-binary manifest embedding, Insights
  `until_ms` cache isolation, and late-finishing account sync handling.
