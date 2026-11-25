"""Reproduce the numbers docs/review-spec.md section 3.7 quotes from chess.com's own labels.

    python crates/openply-analysis/tools/obf_evidence.py [--fit]

Stdlib only. Reads the open-brilly-finder joined table named by OBF_CSV (default in obf_data.py;
SHA-256 checked). `--fit` also refits the curve by coordinate descent on the training games
(slow-ish, about a minute); the Rust `parity_sweep --obf` example does the same on the shipped
classifier and is the supported refit path. Source: github.com/Dash1971/open-brilly-finder
(AGPL-3.0).
"""
import collections
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import obf_data as d  # noqa: E402

PLAIN = ("excellent", "good", "inaccuracy", "mistake", "blunder")
BANDS = [(0.02, "excellent"), (0.05, "good"), (0.10, "inaccuracy"), (0.20, "mistake"), (9, "blunder")]
# The shipped curve (tuning.rs EpCurve::default, no rating term for strong players).
S1, S2, W, MATE = 125.0, 3300.0, 0.85, 7000.0


def cp(score):
    kind, v = score
    if kind == "mate":
        return MATE if v >= 0 else -MATE
    return v


def ep(x):
    return W / (1 + math.exp(-x / S1)) + (1 - W) / (1 + math.exp(-x / S2))


def band(loss):
    for hi, name in BANDS:
        if loss <= hi + 1e-9:
            return name


def main():
    if not d.verify():
        sys.exit("SHA-256 of %s does not match the pinned table" % d.PATH)
    moves = d.load()
    print("rows", len(moves), "games", len({m.game for m in moves}))

    print("\n-- played_is_best x label (Great/Brilliant are always the engine's move; Miss never)")
    for key, n in sorted(collections.Counter((m.label, m.is_best) for m in moves).items()):
        print("  ", key, n)

    def quantiles(values):
        values = sorted(values)
        return [int(values[min(len(values) - 1, int(len(values) * p))]) for p in (0, 0.01, 0.05, 0.5)]

    print("\n-- eval before the move (mover cp; mates as +-3000): min / p1 / p5 / median")
    for label in ("best", "great", "brilliant"):
        v = [max(-3000, min(3000, cp(m.before) if m.before[0] == "cp" else 3000 * (1 if m.before[1] >= 0 else -1)))
             for m in moves if m.label == label]
        print("  ", label, quantiles(v))

    print("\n-- recaptures (capture on the square the opponent just captured on), engine-best moves >= -80 cp")
    pool = [m for m in moves if m.is_best and m.label in ("best", "great", "brilliant")
            and m.before[0] == "cp" and m.before[1] >= -80]

    def recapture(m):
        return m.capture and m.prev is not None and m.prev.capture and m.prev.uci[2:4] == m.uci[2:4]

    for name, sel in (("recapture", recapture), ("other", lambda m: not recapture(m))):
        s = [m for m in pool if sel(m)]
        c = collections.Counter(m.label for m in s)
        print("  ", name, len(s), {k: c[k] for k in ("best", "great", "brilliant")})

    print("\n-- walking into a forced mate from a centipawn score (non-engine moves)")
    table = collections.defaultdict(collections.Counter)
    for m in moves:
        if (not m.is_best) and m.before[0] == "cp" and m.after[0] == "mate" and m.after[1] < 0:
            n = abs(m.after[1])
            zone = "before >= -300" if m.before[1] >= -300 else ("-1000..-300" if m.before[1] >= -1000 else "< -1000")
            table[("mate in <= 3" if n <= 3 else "mate in >= 4", zone)][m.label] += 1
    for key in sorted(table):
        print("  ", key, dict(table[key].most_common()))

    print("\n-- shortened defences (mated -> mated sooner)")
    short = collections.defaultdict(collections.Counter)
    for m in moves:
        if (not m.is_best) and m.before[0] == "mate" and m.after[0] == "mate" and m.before[1] < 0 and m.after[1] < 0:
            short[(abs(m.before[1]), abs(m.after[1]))][m.label] += 1
    for key in sorted(short):
        if sum(short[key].values()) >= 8:
            print("  ", key, dict(short[key].most_common()))

    print("\n-- plain-band agreement of the shipped curve, held-out games")
    train, test = d.split([m for m in moves if m.label in PLAIN + ("best",)])
    for name, rows in (("train", train), ("held-out", test)):
        ok = 0
        for m in rows:
            got = "best" if m.is_best else band(max(0.0, ep(cp(m.before)) - ep(cp(m.after))))
            ok += got == m.label
        print("  ", name, len(rows), "%.2f%%" % (100.0 * ok / len(rows)), "(mate rules not applied here)")

    if "--fit" in sys.argv:
        fit(train, test)


def fit(train, test):
    global S1, S2, W, MATE

    def acc(rows):
        ok = 0
        for m in rows:
            got = "best" if m.is_best else band(max(0.0, ep(cp(m.before)) - ep(cp(m.after))))
            ok += got == m.label
        return ok / len(rows)

    best = acc(train)
    for _ in range(4):
        improved = False
        for name in ("S1", "S2", "W", "MATE"):
            for mult in (0.8, 0.9, 0.95, 1.05, 1.1, 1.25):
                old = globals()[name]
                globals()[name] = min(0.99, old * mult) if name == "W" else old * mult
                a = acc(train)
                if a > best + 1e-6:
                    best, improved = a, True
                else:
                    globals()[name] = old
        if not improved:
            break
    print("\nfit: S1=%.1f S2=%.0f W=%.3f MATE=%.0f train %.2f%% held-out %.2f%%" % (S1, S2, W, MATE, 100 * best, 100 * acc(test)))


if __name__ == "__main__":
    main()
