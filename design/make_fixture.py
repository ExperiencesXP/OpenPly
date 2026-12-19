"""Design-prototype fixture generator for OpenPly (NOT product grading code).

Analyses real public Lichess games with native Stockfish and writes JSON with per-ply evals,
clocks and approximate classes following docs/review-spec.md section 3. The product grading is
implemented separately in Rust; this only gives the design lane realistic data.

usage: python make_fixture.py games.pgn out_dir [n_fixtures]
"""
import io
import json
import math
import os
import sys
from pathlib import Path

import chess
import chess.engine
import chess.pgn

# Path to a local Stockfish binary: set OPENPLY_TEST_STOCKFISH (or put `stockfish` on PATH).
SF = os.environ.get("OPENPLY_TEST_STOCKFISH", "stockfish")
VAL = {chess.PAWN: 1, chess.KNIGHT: 3, chess.BISHOP: 3, chess.ROOK: 5, chess.QUEEN: 9, chess.KING: 0}


def win_pct(cp=None, mate=None):
    # Lichess WinPercent.scala: 50 + 50 * (2 / (1 + exp(-0.00368208 * cp)) - 1), cp clamped +-1000
    if mate is not None:
        cp = 1000 if mate > 0 else -1000
    cp = max(-1000, min(1000, cp))
    return 50 + 50 * (2 / (1 + math.exp(-0.00368208 * cp)) - 1)


def score_tuple(score: chess.engine.PovScore, pov: chess.Color):
    s = score.pov(pov)
    if s.is_mate():
        return None, s.mate()
    return s.score(), None


def analyse(engine, board, depth, multipv):
    infos = engine.analyse(board, chess.engine.Limit(depth=depth), multipv=multipv)
    if isinstance(infos, dict):
        infos = [infos]
    out = []
    for info in infos:
        cp, mate = score_tuple(info["score"], board.turn)
        pv = info.get("pv", [])
        b = board.copy()
        san = []
        for mv in pv[:10]:
            san.append(b.san(mv))
            b.push(mv)
        out.append({"uci": pv[0].uci() if pv else None, "cp": cp, "mate": mate,
                    "pvSan": san, "pvUci": [m.uci() for m in pv[:10]], "depth": info.get("depth")})
    return out


def is_sacrifice(board_before: chess.Board, move: chess.Move) -> bool:
    piece = board_before.piece_at(move.from_square)
    if piece is None or VAL[piece.piece_type] < 3:
        return False
    after = board_before.copy()
    captured = board_before.piece_at(move.to_square)
    gain = VAL[captured.piece_type] if captured else 0
    after.push(move)
    attackers = after.attackers(after.turn, move.to_square)
    if not attackers:
        return False
    defenders = after.attackers(not after.turn, move.to_square)
    cheapest = min(VAL[after.piece_at(sq).piece_type] or 100 for sq in attackers)
    net = gain - VAL[piece.piece_type]
    return net <= -2 and (not defenders or cheapest < VAL[piece.piece_type])


def lichess_accuracy(win_before, win_after):
    # AccuracyPercent.scala per move (mover's view), including the +1 term, clamped 0..100
    drop = max(0.0, win_before - win_after)
    raw = 103.1668100711649 * math.exp(-0.04354415386753951 * drop) - 3.166924740191411 + 1
    return max(0.0, min(100.0, raw))


def aggregate(accs, wins_white_pov, color_index):
    # simplified volatility-weighted + harmonic mean per Lichess (window by game length)
    n = len(wins_white_pov)
    if not accs:
        return None
    window = max(2, min(8, (n - 1) // 10)) if n > 1 else 2
    weights = []
    for i in range(n):
        lo = max(0, i - window // 2)
        seg = wins_white_pov[lo:lo + window] or [50]
        mean = sum(seg) / len(seg)
        sd = math.sqrt(sum((x - mean) ** 2 for x in seg) / len(seg))
        weights.append(max(0.5, min(12.0, sd)))
    pairs = [(a, weights[ply]) for ply, a, ci in accs if ci == color_index]
    if not pairs:
        return None
    wmean = sum(a * w for a, w in pairs) / sum(w for _, w in pairs)
    hmean = len(pairs) / sum(1 / max(a, 0.01) for a, _ in pairs)
    return round((wmean + hmean) / 2, 1)


def classify(ctx):
    if ctx["legal"] == 1:
        return "forced"
    if ctx["book"]:
        return "book"
    loss = ctx["ep_loss"]
    if ctx["is_best"] or loss <= 0.02:
        if ctx["sacrifice"] and ctx["ep_after"] >= 0.5 and ctx["ep_before"] <= 0.92:
            return "brilliant"
        if ctx["second_loss"] is not None and ctx["second_loss"] >= 0.10 and 0.08 < ctx["ep_before"] < 0.92:
            return "great"
    if ctx["prev_opp_loss"] >= 0.10 and ctx["gave_back"] >= 0.7:
        return "miss"
    if ctx["is_best"]:
        return "best"
    if loss <= 0.02:
        return "excellent"
    if loss <= 0.05:
        return "good"
    if loss <= 0.10:
        return "inaccuracy"
    if loss <= 0.20:
        return "mistake"
    return "blunder"


def run_game(engine, game, depth, multipv):
    board = game.board()
    nodes = list(game.mainline())
    tc = game.headers.get("TimeControl", "-")
    base, inc = (tc.split("+") + ["0"])[:2] if "+" in tc else (tc, "0")
    base_ms, inc_ms = int(base) * 1000 if base.isdigit() else 0, int(inc) * 1000 if inc.isdigit() else 0
    last_clock = {chess.WHITE: base_ms, chess.BLACK: base_ms}
    plies = []
    top = analyse(engine, board, depth, multipv)
    prev_opp_loss = 0.0
    for i, node in enumerate(nodes):
        mover = board.turn
        move = node.move
        before = top
        best = before[0]
        wb = win_pct(best["cp"], best["mate"])
        fen_before = board.fen()
        san = board.san(move)
        legal = board.legal_moves.count()
        sac = is_sacrifice(board, move)
        board.push(move)
        after_lines = analyse(engine, board, depth, multipv) if not board.is_game_over() else []
        if after_lines:
            a = after_lines[0]
            cp_after = -a["cp"] if a["cp"] is not None else None
            mate_after = -a["mate"] if a["mate"] is not None else None
        else:
            res = board.result()
            cp_after, mate_after = (0, None) if res == "1/2-1/2" else (None, 1)
        wa = win_pct(cp_after, mate_after)
        ep_b, ep_a = wb / 100, wa / 100
        loss = max(0.0, ep_b - ep_a)
        second_loss = None
        if len(before) > 1:
            second_loss = max(0.0, ep_b - win_pct(before[1]["cp"], before[1]["mate"]) / 100)
        clk = node.clock()
        clock_ms = int(round(clk * 1000)) if clk is not None else None
        think = None
        if clock_ms is not None:
            think = max(0, last_clock[mover] + (inc_ms if i >= 2 else 0) - clock_ms)
            last_clock[mover] = clock_ms
        gave_back = (loss / prev_opp_loss) if prev_opp_loss > 0 else 0.0
        ctx = {"legal": legal, "book": i < 8 and loss <= 0.02, "ep_loss": loss,
               "is_best": move.uci() == best["uci"], "sacrifice": sac, "ep_after": ep_a,
               "ep_before": ep_b, "second_loss": second_loss, "prev_opp_loss": prev_opp_loss,
               "gave_back": gave_back}
        cls = classify(ctx)
        plies.append({
            "ply": i + 1, "moveNumber": i // 2 + 1, "color": "w" if mover else "b", "san": san,
            "uci": move.uci(), "fenBefore": fen_before, "fenAfter": board.fen(),
            "clockMs": clock_ms, "thinkMs": think,
            "evalBefore": {"cp": best["cp"], "mate": best["mate"], "pov": "mover"},
            "evalAfter": {"cp": cp_after, "mate": mate_after, "pov": "mover"},
            "winPctBefore": round(wb, 2), "winPctAfter": round(wa, 2), "epLoss": round(loss, 4),
            "best": {"uci": best["uci"], "pvSan": best["pvSan"], "pvUci": best["pvUci"]},
            "lines": [{"uci": l["uci"], "cp": l["cp"], "mate": l["mate"], "pvSan": l["pvSan"]} for l in before],
            "class": cls, "sacrifice": sac, "legalMoves": legal,
        })
        prev_opp_loss = loss
        top = after_lines
    return plies


def white_pov_win(p):
    w = p["winPctAfter"]
    return w if p["color"] == "w" else 100 - w


def summarize(game, plies):
    counts = {"w": {}, "b": {}}
    accs = []
    for p in plies:
        counts[p["color"]][p["class"]] = counts[p["color"]].get(p["class"], 0) + 1
        if p["class"] != "forced":
            accs.append((p["ply"] - 1, lichess_accuracy(p["winPctBefore"], p["winPctAfter"]), 0 if p["color"] == "w" else 1))
    wins = [50.0] + [white_pov_win(p) for p in plies]
    return {
        "headers": dict(game.headers),
        "accuracy": {"method": "lichess", "white": aggregate(accs, wins, 0), "black": aggregate(accs, wins, 1)},
        "counts": counts,
        "keyPlies": [p["ply"] for p in plies if p["class"] in ("brilliant", "great", "miss", "mistake", "blunder")],
        "plies": plies,
        "note": "Design fixture: real Lichess game, Stockfish 19 evals; classes are an approximation of docs/review-spec.md section 3, not product grading.",
    }


def main():
    pgn_path, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    want = int(sys.argv[3]) if len(sys.argv) > 3 else 2
    out_dir.mkdir(parents=True, exist_ok=True)
    games = []
    with open(pgn_path, encoding="utf-8") as fh:
        while (g := chess.pgn.read_game(fh)) is not None:
            n = len(list(g.mainline_moves()))
            if 40 <= n <= 110 and g.headers.get("Variant", "Standard") == "Standard":
                games.append(g)
    engine = chess.engine.SimpleEngine.popen_uci(SF)
    engine.configure({"Threads": 8, "Hash": 512})
    scored = []
    for g in games[:30]:
        plies = run_game(engine, g, 10, 2)
        variety = {p["class"] for p in plies}
        wanted = {"brilliant", "great", "miss", "blunder", "mistake", "inaccuracy"}
        scored.append((len(variety & wanted) * 10 + len(variety), g))
        print(g.headers.get("Site"), sorted(variety), file=sys.stderr)
    scored.sort(key=lambda t: -t[0])
    for k, (_, g) in enumerate(scored[:want], start=1):
        plies = run_game(engine, g, 18, 3)
        data = summarize(g, plies)
        (out_dir / f"game-{k}.json").write_text(json.dumps(data, indent=1), encoding="utf-8")
        print("wrote", k, g.headers.get("Site"), sorted({p["class"] for p in plies}), data["accuracy"], file=sys.stderr)
    engine.quit()


if __name__ == "__main__":
    main()
