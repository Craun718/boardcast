"""Two systems scored on the same recordings (score.py's JSON): the difference in error rate, with a paired 95%
bootstrap interval over recordings (2,000 resamples, seed 0). An interval that holds 0 is no difference shown.

    python3 -I eval/bench/compare.py <a.json> <b.json> [tcorc|orc|cp|wer]
"""

import json
import random
import sys


def rows(result: dict, metric: str) -> dict:
    per = result["words"]["per_recording"]
    return {sid: (v[metric] if metric in v else v) for sid, v in per.items()}


def main() -> None:
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    a, b = (json.load(open(p)) for p in sys.argv[1:3])
    metric = sys.argv[3] if len(sys.argv) > 3 else ("tcorc" if a["meeting"] else "wer")
    ra, rb = rows(a, metric), rows(b, metric)
    ids = sorted(set(ra) & set(rb))
    assert len(ids) == len(ra) == len(rb), "the two runs must cover the same recordings"
    rate = lambda r, pick: sum(r[i]["errors"] for i in pick) / sum(r[i]["units"] for i in pick)
    diff = rate(ra, ids) - rate(rb, ids)
    rng = random.Random(0)
    ds = sorted(rate(ra, p) - rate(rb, p) for p in ([ids[rng.randrange(len(ids))] for _ in ids] for _ in range(2000)))
    print(json.dumps({"a": a["label"], "b": b["label"], "metric": metric, "a_rate": rate(ra, ids), "b_rate": rate(rb, ids),
                      "difference": diff, "ci95": [ds[50], ds[1949]], "recordings": len(ids),
                      "a_better_in": sum(rate(ra, [i]) < rate(rb, [i]) for i in ids)}, indent=1))


if __name__ == "__main__":
    main()
