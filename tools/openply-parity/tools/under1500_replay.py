"""Audit the returned Colab archive and replay frozen evaluations without an engine.

The trials set the logistic knobs of the grading-14 and grading-15 curve (scale_cp), which
openply-grading-16 replaced: rerun them from the grading-15 commits.
"""
import argparse
import gzip
import json
from pathlib import Path
import zipfile

import compare_grading as grading
import fit_bands
import under1500 as data
import under1500_run as runner

SOURCE = "e34c702f0d113ce6dd8a0d0f6b33d77cf7448e59"
DIGESTS = {
    "dev-evals.json": "b77c8f2227e1ac609341b37905b6e92d89a7b946775496c695863ae91812ffb8",
    "test-evals.json": "b2ece0dcf92e0ce22259223d2b0a7c945aa2e48852f669042a406ef580e02af8",
    "development.json": "11ad57a75c8de2a887bb4d88e549012e9c5d0e44f66d39098018bdbaaadee21f",
}
PROBES = {
    "grading-14": grading.BASELINE,
    "core_120": {**grading.BASELINE, "scale_cp": 120},
    "core_115": {**grading.BASELINE, "scale_cp": 115},
    "slope_065": {**grading.BASELINE, "rating_scale_per_100": .065},
    "good_045": {**grading.BASELINE, "good_max_ep": .045},
}

# Freeze one independent change. The Brilliant eligibility ceiling stays at 0.05.
FINAL = {
    "grading-14": grading.BASELINE,
    "good_045": {**grading.BASELINE, "good_max_ep": .045, "brilliant_max_loss_ep": .05},
}


def read_archive(path):
    with zipfile.ZipFile(path) as archive:
        names = [*DIGESTS, "metadata.json"]
        if sorted(archive.namelist()) != sorted(names) or any(
                info.file_size > 16_000_000 for info in archive.infolist()):
            raise ValueError("unexpected archive members or sizes")
        files = {name: archive.read(name) for name in names}
    meta = json.loads(files["metadata.json"])
    engine = dict(url=runner.URL, archive_sha256=runner.ARCHIVE_SHA,
                  binary_sha256=runner.BINARY_SHA, depth=18, multipv=3, **runner.PROFILE)
    if (meta["commit"] != SOURCE or meta["engine"] != engine or meta["seed"] != data.SEED
            or meta["manifest_sha256"] != data.sha(data.MANIFEST.read_bytes())
            or meta["chess"] != "1.11.2" or meta["sha256"] != DIGESTS
            or {k: data.sha(files[k]) for k in DIGESTS} != DIGESTS):
        raise ValueError("different experiment or evidence")
    cases = {s: json.loads(files[f"{s}-evals.json"])["cases"] for s in ("dev", "test")}
    return meta, cases, json.loads(files["development.json"])


def validate_cases(meta, cases, reviews, games):
    """Match both splits to the original imports. Never attach test labels here."""
    for split in ("dev", "test"):
        source = [r for r in reviews if r.split == split]
        if meta["splits"][split] != [r.name for r in source]:
            raise ValueError("game split changed")
        for r, case in zip(source, cases[split], strict=True):
            if (r.name != case["name"] or r.panel != case["panel"]
                    or games[r.name] != case["game"]):
                raise ValueError("wrong game, ratings or panel")
            runner.verify(case["game"], case["evals"])
            if split == "test":
                if "labels" in case:
                    raise ValueError("unexpected test labels")
            elif case["labels"] != {str(p): label for p, label in r.labels.items()}:
                raise ValueError("development labels changed")


def development(cases, original):
    replay = runner.score_development(cases)
    if replay != original:
        raise ValueError("Colab development results differ from the local replay")
    prior = json.loads(gzip.decompress(fit_bands.FIXTURE.read_bytes()))["cases"]
    return dict(colab=replay, probes=runner.score_panels(cases, PROBES, trace=True),
                prior_dev=runner.score_panels(prior, PROBES, trace=True),
                prior_sha256=data.sha(fit_bands.FIXTURE.read_bytes()))


def test_cases(cases, reviews):
    labels = {r.name: r.labels for r in reviews if r.split == "test"}
    if len(cases) != len(labels) or {c["name"] for c in cases} != labels.keys():
        raise ValueError("test cases must match the complete reserved split")
    return [dict(c, labels=labels[c["name"]]) for c in cases]


def final(cases, reviews):
    """No fitting, sweep or command-line overrides on these games."""
    test = runner.score_panels(test_cases(cases, reviews), FINAL, trace=True)
    historical = fit_bands.ROOT / "spec/grading/obf-heldout-games.json.gz"
    prior = json.loads(gzip.decompress(historical.read_bytes()))["cases"]
    calibration = fit_bands.ROOT / "spec/parity"
    before = grading.predict(calibration, FINAL["grading-14"])
    after = grading.predict(calibration, FINAL["good_045"])
    return dict(test=test, historical=runner.score_panels(prior, FINAL, trace=True),
                historical_sha256=data.sha(historical.read_bytes()),
                calibration={"grading-14": grading.compare(before, before),
                             "good_045": grading.compare(before, after)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--cache", type=Path, required=True, help="Pinned source downloads")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--final", action="store_true", help="Only the frozen pair on reserved games and regressions")
    args = parser.parse_args()
    meta, cases, original = read_archive(args.archive)
    reviews = data.load(args.cache)
    validate_cases(meta, cases, reviews, data.import_games(reviews))
    results = final(cases["test"], reviews) if args.final else development(cases["dev"], original)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(runner.encode(dict(run=meta, results=results)) + b"\n")


if __name__ == "__main__":
    main()
