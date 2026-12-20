"""Read the pinned public under-1500 reviews, without running a chess engine."""

from collections import defaultdict
import csv
from dataclasses import dataclass
import hashlib
from io import StringIO
import json
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import quote

import chess.pgn

import fit_bands

MANIFEST = Path(__file__).resolve().parents[1] / "colab/under1500.csv"
PARITY = fit_bands.ROOT / "target/release/openply-parity"
SEED = 20261220
CATEGORIES = {
    "Libro": "book", "Migliore": "best", "Ottima": "excellent", "Buona": "good",
    "Imprecisione": "inaccuracy", "Errore": "mistake", "Mossa mancata": "miss",
    "Errore grave": "blunder", "Grande": "great", "Geniale": "brilliant", "Forzata": "forced",
}
# Chess.com analysis exports. These are not generic PGN glyph semantics.
NAGS = {1: "great", 2: "mistake", 3: "brilliant", 4: "blunder", 6: "inaccuracy", 9: "miss"}
EFFECTS = {label.title(): label for label in NAGS.values()}
EFFECTS["GreatFind"] = "great"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def fetch(cache, source, digest):
    if not re.fullmatch(r"[^/]+/[^/]+/[0-9a-f]{40}/.+", source):
        raise ValueError("unversioned source")
    path = cache / digest
    if not path.exists():
        url = "https://raw.githubusercontent.com/" + quote(source)
        data = subprocess.check_output(["curl", "-fsSL", "--retry", "3", "--max-time", "60", url])
        if sha(data) != digest:
            raise ValueError(f"source hash mismatch for {source}")
        path.write_bytes(data)
    data = path.read_bytes()
    if sha(data) != digest:
        raise ValueError(f"corrupt cached input {digest}")
    return data.decode("utf-8-sig")


@dataclass
class Review:
    panel: str
    split: str
    game_id: str
    ratings: tuple[int, int]
    moves: list[str]
    pgn: str
    labels: dict[int, str]

    @property
    def name(self):
        return sha(" ".join(self.moves).encode())


def marked_moves(nodes):
    labels = {}
    for node in nodes:
        marks = {NAGS[n] for n in node.nags}
        for effect in re.findall(r"type;(\w+)", node.comment):
            if effect in EFFECTS:
                marks.add(EFFECTS[effect])
        if len(marks) > 1:
            raise ValueError(f"conflicting marks at {node.ply()}")
        if marks:
            labels[node.ply()] = marks.pop()
    return labels


def parse(panel, split, pgn, reference=None):
    stream = StringIO(pgn)
    game = chess.pgn.read_game(stream)
    if (not game or game.errors or game.board().fen() != chess.STARTING_FEN
            or chess.pgn.read_game(stream) is not None):
        raise ValueError("expected one standard, legal game")
    link = re.match(r"https://www\.chess\.com/(?:[a-z][a-z]/)?analysis/game/live/(\d+)\b", game.headers["Link"])
    ratings = tuple(int(game.headers[s + "Elo"]) for s in ("White", "Black"))
    if not link or not all(0 < r < 1500 for r in ratings):
        raise ValueError("ineligible game or ratings")
    nodes = list(game.mainline())
    if panel == "complete":
        reserved = reference.get("role") == "reserved-holdout-validation"
        if reserved != (split == "test") or str(reference.get("gameId", link[1])) != link[1]:
            raise ValueError("wrong split or game ID")
        if reference.get("role") != "development" and not (
                reference["status"] == "user-confirmed" and reference["benchmarkEligible"]):
            raise ValueError("unconfirmed review")
        labels = {}
        for node, entry in zip(nodes, reference["annotations"], strict=True):
            if (entry["ply"] != node.ply() or entry["san"] != node.san()
                    or entry.get("needsReview")):
                raise ValueError("unverified or misaligned annotation")
            labels[node.ply()] = CATEGORIES[entry["category"]]
    elif panel == "partial":
        labels = marked_moves(nodes)
    else:
        raise ValueError("unknown panel")
    if not labels:
        raise ValueError("no reference moves")

    # The Rust importer receives just the main line, ratings and basic game metadata.
    clean = chess.pgn.Game()
    clean.headers.update(Site="Chess.com", White="White", Black="Black")
    for key in ("WhiteElo", "BlackElo", "TimeControl", "Result"):
        if key in game.headers:
            clean.headers[key] = game.headers[key]
    clean.add_line(game.mainline_moves())
    return Review(panel, split, link[1], ratings, [n.move.uci() for n in nodes], str(clean), labels)


def validate(reviews):
    for ids in ({r.game_id for r in reviews}, {r.name for r in reviews}):
        if len(ids) != len(reviews):
            raise ValueError("duplicate game ID or move sequence")
    # Keep the upstream reservation for complete games. Split additional games
    # without using labels, stratified by whether either player reached 1000.
    groups = defaultdict(list)
    for r in reviews:
        if r.panel == "partial":
            groups[max(r.ratings) >= 1000].append(r)
    for group in groups.values():
        ordered = sorted(group, key=lambda r: sha(f"{SEED}:{r.game_id}".encode()))
        for i, review in enumerate(ordered):
            if review.split != ("test" if i < len(group) // 3 else "dev"):
                raise ValueError("partial game split changed")


def load(cache):
    cache.mkdir(parents=True, exist_ok=True)
    reviews = []
    with MANIFEST.open(encoding="utf-8") as file:
        for row in csv.DictReader(file):
            source = row["source"]
            raw = fetch(cache, source, row["sha256"])
            reference = None
            if row["panel"] == "complete":
                reference = json.loads(raw)
                if row["pgn_sha256"]:
                    path = source.removesuffix("riferimento.json") + "partita.pgn"
                    raw = fetch(cache, path, row["pgn_sha256"])
                else:
                    raw = reference["pgn"]
            reviews.append(parse(row["panel"], row["split"], raw, reference))
    validate(reviews)
    return reviews


def import_games(reviews):
    with tempfile.TemporaryDirectory() as work:
        source, out = Path(work) / "pgn", Path(work) / "corpus"
        source.mkdir()
        for r in reviews:
            (source / f"{r.name}.pgn").write_text(r.pgn, encoding="utf-8")
        subprocess.run([PARITY, "import", source, "--out", out], check=True, stdout=subprocess.DEVNULL)
        games = {}
        for r in reviews:
            game = json.loads((out / r.name / "game.json").read_bytes())
            if ([m["uci"] for m in game["moves"]] != r.moves
                    or tuple(game[s]["rating"] for s in ("white", "black")) != r.ratings):
                raise ValueError(f"Rust import differs for {r.name}")
            games[r.name] = game
        return games
