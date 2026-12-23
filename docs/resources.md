# Training resources for 0.3.0

Lane E reuses the existing offline data. No new download or third-party asset is needed.

| Candidate | Licence | Size checked | Decision |
| --- | --- | --- | --- |
| [Lichess puzzle starter](../crates/openply-puzzles/data/README.md) | CC0 | 300 puzzles, 57,501 bytes | Reuse the bundled CSV. Choose weaker themes and prefer popular positions in the same difficulty band. Keep opening tags for future opening drills. |
| [Full puzzle export](https://database.lichess.org/#puzzles) | CC0 | 309,751,173 bytes compressed in the November 2026 starter snapshot | Keep the existing optional import. Misses from the local database can enter Today. Too large to ship. |
| [Lichess broadcast studies](https://database.lichess.org/#broadcasts) | CC0 database export | November 2026, 36,537 games, 23.1 MB compressed | Reject for now. Games grouped by study and round could supply examples, but lack verified solutions. This licence does not establish rights to arbitrary user study annotations. |
| [Lichess SFX by Enigmahack](https://github.com/lichess-org/lila/blob/master/COPYING.md) | AGPL-3.0-or-later | [Check.mp3](https://github.com/lichess-org/lila/blob/master/public/sound/sfx/Check.mp3) is 17,425 bytes | Reject the recording. Optional local Web Audio tones give success and retry cues with zero media bytes. |
| [OpenPly endgames](../crates/openply-practice/src/lessons.rs) | AGPL-3.0-or-later | 17 lessons, 8,084 bytes of Rust source | Reuse the existing goals and offline outcome checks. Give conversion weaknesses priority. |
