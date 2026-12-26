"""Reviews first used for grading 18, scored once after its rules were frozen (docs/grading-18.md).

    python tools/openply-parity/tools/fresh_reviews.py WORK --prepare INPUTS --known OBF
    python tools/openply-parity/tools/fresh_reviews.py WORK --engine STOCKFISH_18 --shard 0/4
    python tools/openply-parity/tools/fresh_reviews.py WORK --grade before.json   # once per build
    python tools/openply-parity/tools/fresh_reviews.py WORK --compare before.json after.json

INPUTS is any folder tree holding the pinned files. They are found by SHA-256, because their names
and contents carry player names, and none of them is copied into the repository. OBF is the
folder of open-brilly-finder data that grading_validation.py reads. A game that shares its id with that
data, or its first 30 plies with that or with the reviews used for grading 15 and 16, is refused.

- `marked`: 21 games in jsantos15/firstmove, transcribed from Chess.com's move list with every
  Brilliant, Great, Inaccuracy, Mistake, Miss and Blunder. The other moves are known to be none of
  these, which is all they count for ("other").
- `exports`: 9 games from eight public repositories with Chess.com's review glyphs, four of them between
  players below 1500 (one against a bot). An unmarked move is probably, not surely, an ordinary one, so
  their figures measure agreement with the glyphs. Two of the games do not cover Inaccuracy.
- `counted`: 14 games from the same project between players rated about 1100 to 1700, with the
  number of moves per class and side only. They show whether a class is called too often, not
  whether the right move is.
"""
import argparse
from collections import Counter
from io import StringIO
import json
from pathlib import Path
import re

import chess.pgn

import benchmark
import compare_grading
import dev_games
import fit_bands
import grading_validation
import later_reviews
import rule_trials
import under1500

SOURCE = "https://github.com/jsantos15/firstmove/tree/f7ba861f70ecbe2e3f4d1010a4b8f870c6744bee"
PINS = {
    "marked": "9bd6cea0e999d68e74edb459264c465997413de9b7a3ce4e27695d4990dcc677",
    "counted": "bf3670e897c095351905b7147c92349d16b66cd1012d240233800216b027dc1b",
}
# Repository at commit -> files, for the glyph exports.
EXPORTS = {
    "bongoSLAP/brilliant@c8c5a20353e493868d092c8926ba1e42fb780a53": [
        "1447ed70e8b36371382f4a80bde120a47953b4903e94def3b24e1d4531f4de55"],
    "wesc111/claude_wsc@3c8e52e53eb716d10e647209313327325367391a": [
        "e3ea0b2aaac98da993d878144a829a7db78a755c88f672bb43451ce31f414b60"],
    "JoaoKishimoto/Obsidian-templates@e9f95532ad2dc99ceb9577597084d2a968a1c9ae": [
        "d26ec3bbd8e19a6d2bf32f6a652bb80408bae9e52fcfe0df60d70828112b265b"],
    "Theawesometurtl/Chess-Game-Explorer@2dbd6dd157cc792a63a0792edc4bae66fab0128a": [
        "b03c6b5fbded4df00e885edd721d68dcab06f31130ef7d0ae68153d169e9a3a2"],
    "galacticism/hallucination@00aed40537b54e01358796607d859be0a951a966": [
        "c7bfecc7970948297b10c0b1c8fe9ce299631ac08ce7bafd3d18d1b83d70f0ca"],
    "Nathaniel-Akubuo/chess_app@c76f334a0327401d29a7f48f2749bb340e0e993f": [
        "a7f65eca90520908da4de61660b975005176ca858c047c90f76eaef1c526bbbc"],
    "ataylor89/chess@a3b2cbcf11e0a99b4334f0db0897f9fce3d11f21": [
        "a0b500132f4b16e31e7376627eedd8a7132210863b13aa6a3a13c0b7f436c48d"],
    "isharghura/eloholic@2e5845a43841387f7c0658b392e4c2d353974710": [
        "7639e2dc86196d6594cab609c8691c32c4965b2a38341dcb4f61056ce4457412",
        "94d19ba645d08497c748612c98c0783a9ecc9384f02df822e093b391deec0455"],
}
PANELS = (*PINS, "exports")
MARKS = ("brilliant", "great", "inaccuracy", "mistake", "miss", "blunder")
# Forced replies are not listed in the source.
COUNTED = [c for c in benchmark.CLASSES if c != "forced"]


def exported(text):
    """The game and marks of a review export, wherever the source file embeds its PGN."""
    covers = MARKS
    if text.startswith("{"):
        data = json.loads(text)
        text, covers = data["pgn"], data["covers"]
    text = text.replace("\\n", "\n").replace('\\"', '"')
    for part in re.split(r"(?=\[Event )", text)[1:]:
        game = chess.pgn.read_game(StringIO(part))
        nodes = list(game.mainline())
        labels = ({int(k): v for k, v in data["labels"].items()} if covers is not MARKS
                  else under1500.marked_moves(nodes))
        if labels:
            found = {n.ply(): labels.get(n.ply(), "other") for n in nodes}
            return game, {"covers": list(covers),
                          "labels": {k: v if v in MARKS else "other" for k, v in found.items()}}
    raise ValueError("no marks")


def find(inputs):
    """(panel, game, reference) for every pinned review."""
    files = {}
    for path in inputs.rglob("*"):
        if path.is_file():
            files.setdefault(dev_games.sha256(path), path)
    wanted = [*PINS.values(), *(digest for group in EXPORTS.values() for digest in group)]
    if missing := [digest for digest in wanted if digest not in files]:
        raise ValueError(f"missing inputs: {missing}")
    for panel, digest in PINS.items():
        for entry in json.loads(files[digest].read_text(encoding="utf-8"))["games"].values():
            game = chess.pgn.read_game(StringIO(entry["pgn"]))
            yield panel, game, ({"covers": MARKS, "labels": marks(list(game.mainline()), entry["moveBadges"])}
                                if panel == "marked" else
                                {side: {c: entry[side][c] for c in COUNTED} for side in ("white", "black")})
    for group in EXPORTS.values():
        for digest in group:
            yield "exports", *exported(files[digest].read_text(encoding="utf-8-sig"))


def marks(nodes, badges):
    """Class per ply for the covered classes, "other" for the rest. Every badge must fit the game."""
    index = {((n.ply() + 1) // 2, "white" if n.ply() % 2 else "black"): n for n in nodes}
    labels = {n.ply(): "other" for n in nodes}
    for badge in badges:
        node = index[badge["moveNo"], badge["side"]]
        if node.san().rstrip("+#") != badge["san"].rstrip("+#"):
            raise ValueError(f"badge does not match the move at {node.ply()}")
        if badge["category"] in MARKS:
            labels[node.ply()] = badge["category"]
        elif badge["category"] not in COUNTED:
            raise ValueError("unknown badge")
    return labels


def prepare(inputs, known, work):
    seen_ids, seen = grading_validation.previous(known)
    cache = work / "cache"
    seen |= {dev_games.opening(r.moves) for r in under1500.load(cache) + later_reviews.load(cache)[1]}
    batch = []
    for panel, game, reference in find(inputs):
        moves = [m.uci() for m in game.mainline_moves()]
        opening = dev_games.opening(moves)
        link = re.search(r"/(?:live|computer)/(\d+)", game.headers.get("Link", ""))
        if (game.errors or game.board().fen() != chess.STARTING_FEN or opening in seen
                or (link and link[1] in seen_ids)):
            raise ValueError("invalid or known game")
        seen.add(opening)
        clean = chess.pgn.Game()
        ratings = tuple(int(game.headers[side + "Elo"]) for side in ("White", "Black"))
        clean.headers.update(White="White", Black="Black", Site="Chess.com", Result=game.headers["Result"],
                             WhiteElo=str(ratings[0]), BlackElo=str(ratings[1]))
        clean.add_line(game.mainline_moves())
        batch.append(under1500.Review(panel, "fresh", "", ratings, moves, str(clean), reference))
    games = under1500.import_games(batch)
    for review in batch:
        folder = work / review.panel / "corpus" / review.name[:12]
        folder.mkdir(parents=True)
        (folder / "game.json").write_text(json.dumps(games[review.name]), encoding="utf-8")
        (folder / "reference.json").write_text(json.dumps(review.labels), encoding="utf-8")
    for panel in PANELS:
        part = [r for r in batch if r.panel == panel]
        print(panel, len(part), "games", sum(len(r.moves) for r in part), "plies")


def grade(work):
    """Every ply of every panel under the current build, references kept apart from the grader."""
    result = {}
    for panel in PANELS:
        rows = []
        cases, references = [], {}
        for folder in sorted((work / panel / "corpus").iterdir()):
            game, evals, reference = (json.loads((folder / f"{name}.json").read_text(encoding="utf-8"))
                                      for name in ("game", "evals", "reference"))
            if [p["fen"] for p in evals["positions"]] != [game["initial_fen"], *(m["fen_after"] for m in game["moves"])]:
                raise ValueError("misaligned evaluations")
            references[folder.name] = reference
            # parity_sweep lists labelled plies only. A placeholder makes it list them all.
            cases.append(dict(name=folder.name, game=game, evals=evals,
                              labels={str(m["ply"]): "best" for m in game["moves"]}))
        root = work / panel / "graded"
        if not root.exists():
            fit_bands.write_cases(root, cases)
        for row in compare_grading.predict(root, {}).values():
            reference = references[row["case"]]
            expected = "unknown" if panel == "counted" else reference["labels"][str(row["ply"])]
            rows.append({**row, "expected": expected})
        result[panel] = dict(rows=rows, references=references)
    return result


def covered(rows):
    return [{**r, "predicted": r["predicted"] if r["predicted"] in MARKS else "other"} for r in rows]


def distance(rows, references, below=None):
    """Sum over players of |moves called - moves reviewed| per class, optionally for low-rated movers."""
    calls, ratings = Counter(), {}
    for r in rows:
        side = "white" if r["ply"] % 2 else "black"
        calls[r["case"], side, r["predicted"]] += 1
        ratings[r["case"], side] = r["rating"]
    players = [p for p, rating in ratings.items() if below is None or rating < below]
    return len(players), {c: sum(abs(calls[case, side, c] - references[case][side][c]) for case, side in players)
                          for c in COUNTED}


def show(title, before, after, targets, below=None):
    references = before["references"]
    pairs = [r for r in rule_trials.pair(covered(before["rows"]), covered(after["rows"]))
             if below is None or r[2] < below]
    print(f"{title}: {len({r[0] for r in pairs})} games, {len(pairs)} plies")
    for name in MARKS:
        # Count a class only in the games whose source covers it.
        rows = [r for r in pairs if name in references[r[0]]["covers"]]
        support = sum(r[3] == name for r in rows)
        cells = [(sum(r[3] == r[i] == name for r in rows), sum(r[i] == name for r in rows)) for i in (4, 5)]
        scores = [200 * hits / (support + calls) if support + calls else 0 for hits, calls in cells]
        print(f"  {name:11} {support:5} labels  hits/calls {cells[0][0]}/{cells[0][1]} -> {cells[1][0]}/{cells[1][1]}"
              f"  F1 {scores[0]:.3f} -> {scores[1]:.3f} ({scores[1] - scores[0]:+.3f})")
    for (a, b, label), count in sorted(Counter((r[4], r[5], r[3]) for r in pairs if r[4] != r[5]).items()):
        print(f"  {a} -> {b}, label {label}: {count}")
    if targets:
        for target, (low, high) in rule_trials.interval(pairs, targets).items():
            print(f"  {target} gain, 95% over games: {low:+.3f} to {high:+.3f}")


def compare(before, after, targets):
    show("marked", before["marked"], after["marked"], targets)
    show("exports", before["exports"], after["exports"], targets)
    show("exports, movers below 1500", before["exports"], after["exports"], (), 1500)
    for below in (None, 1500):
        sides = [distance(p["counted"]["rows"], p["counted"]["references"], below) for p in (before, after)]
        print(f"counted, {'all' if below is None else f'below {below}'}: {sides[0][0]} players, "
              f"distance {sum(sides[0][1].values())} -> {sum(sides[1][1].values())}")
        print("  " + ", ".join(f"{c} {sides[0][1][c]} -> {sides[1][1][c]}" for c in COUNTED
                               if sides[0][1][c] or sides[1][1][c]))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("work", type=Path)
    parser.add_argument("--prepare", type=Path, metavar="INPUTS")
    parser.add_argument("--known", type=Path, metavar="OBF")
    parser.add_argument("--engine", type=Path)
    parser.add_argument("--shard", default="0/1")
    parser.add_argument("--grade", type=Path, metavar="OUT")
    parser.add_argument("--compare", type=Path, nargs=2, metavar=("BEFORE", "AFTER"))
    parser.add_argument("--target", action="append", default=[], choices=MARKS)
    args = parser.parse_args()
    if args.prepare:
        prepare(args.prepare, args.known, args.work)
    elif args.engine:
        for panel in PANELS:
            dev_games.evaluate(args.work / panel, args.engine.resolve(), args.shard)
    elif args.grade:
        args.grade.write_text(json.dumps(grade(args.work)), encoding="utf-8")
    elif args.compare:
        compare(*(json.loads(p.read_text(encoding="utf-8")) for p in args.compare), args.target)


if __name__ == "__main__":
    main()
