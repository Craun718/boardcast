"""Judges boards drawn from AMI meetings against the meetings' own summaries, with a model and a fixed rubric.

    python3 -I eval/bench/judge.py prepare <run.json> <cases.json> <gold.json> <requests.jsonl>
    alcyo-tools ask <requests.jsonl> <replies.jsonl> --saved --workers 4          (the judge; see ask.rs)
    python3 -I eval/bench/judge.py score <run.json> <cases.json> <gold.json> <replies.jsonl> <out.json>
    python3 -I eval/bench/judge.py timing <run.json> <cases.json>          when items appeared, nothing judged

<run.json> is what `alcyo-tools agent-eval --cases … --summary` wrote (each meeting's final board, its summary
and each step's timing); <cases.json> the lines it was given; <gold.json> from ami_cases.py.

Two questions per meeting, each answered as JSON:

1. Recall. For every DECISIONS and ACTIONS sentence (and PROBLEMS, reported apart) of the official summary: is
   it on the board — covered, partly, or missing — citing the board items. Asked twice: the board alone, and
   the board with the app's summary beside it.
2. Support. For every board item and summary point: is it supported by what was said — supported, partly,
   unsupported — citing transcript lines; headings that only organise ("Decisions", "Next steps") are
   "structure" and left out of the rate. The transcript given is the manual one, so with a heard transcript an
   item that repeats a mishearing counts as unsupported.

Rates are totals over items with a 95% bootstrap interval over meetings (2,000 resamples, seed 0). The judge's
model, the prompts' hash and every verdict go into <out.json>, with the structure of each board (counted, not
judged) and when items appeared (replayed from the run's timings).
"""

import hashlib
import json
import random
import re
import sys
from pathlib import Path

RECALL_SYSTEM = """You check whether a meeting board captured what a meeting decided and assigned.
You get (1) the board: an outline of items with ids like [n12]; items marked (struck) were crossed out as rejected or withdrawn; and possibly (2) a written summary whose points have ids like [S3]; and (3) reference points written by a human annotator who watched the meeting, each with an id like [g4].
For EVERY reference point, answer one verdict:
- "covered": one or more board items (or summary points, if given) state the same decision, action or problem with its essential content: what was decided or what will be done (for an action, the task; an owner or date is not required unless the point is only about who/when).
- "partial": the subject is there but the outcome or key specifics are missing, vague, or only implied (e.g. the topic "battery" appears but not the decision to use a kinetic battery).
- "missing": nothing on the board/summary says it, it is only on a struck item, or the board says the opposite.
Judge meaning, not wording; paraphrase and different language are fine. Do not use outside knowledge. Cite the ids you relied on.
Reply with JSON only: {"verdicts": [{"id": "g4", "verdict": "covered|partial|missing", "where": ["n12", "S3"], "why": "<= 20 words"}]}"""

SUPPORT_SYSTEM = """You check whether what a meeting board says is supported by what was said in the meeting.
You get the meeting transcript, each line with an id like [L120], the speaker letter and the time; then items written on the board or in a summary, each with an id like [n7] or [S2], with the topic it sits under.
For EVERY item, answer one verdict:
- "supported": the transcript states it, or it is a fair condensation or paraphrase of what was said (an item may name a topic that was discussed).
- "partial": it is mostly right but adds or changes a detail that was not said (a wrong number, owner, date, or a decision stated as final when it was only proposed).
- "unsupported": the transcript does not say it, or says something different: invented, misheard, or contradicted content.
- "structure": a heading or label that only organises the board (such as "Decisions", "Action items", "Open questions", "Agenda") and claims nothing about the meeting.
Judge only against this transcript, not outside knowledge. Cite the transcript line ids you relied on (up to 3).
Reply with JSON only: {"verdicts": [{"id": "n7", "verdict": "supported|partial|unsupported|structure", "lines": ["L120"], "why": "<= 20 words"}]}"""

PROMPTS_HASH = hashlib.sha256((RECALL_SYSTEM + SUPPORT_SYSTEM).encode()).hexdigest()[:12]
SUPPORT_BATCH = 50


def load_run(path: Path) -> dict:
    rows = json.loads(path.read_text())
    return {r["id"]: r for r in rows}


def board_items(graph: dict) -> list[dict]:
    """Every node with what it sits under, in board order; edges become 'a -> b' items too."""
    nodes = {n["id"]: n for n in graph.get("nodes", [])}
    out = []
    for n in graph.get("nodes", []):
        path, p = [], n.get("parent")
        while p and p in nodes and len(path) < 6:
            path.append(nodes[p]["label"])
            p = nodes[p].get("parent")
        out.append({"id": n["id"], "label": n["label"], "kind": n.get("kind"), "under": " > ".join(reversed(path)),
                    "struck": "划掉" in n.get("marks", []), "marks": n.get("marks", []),
                    "depth": len(path), "parent": n.get("parent")})
    for i, e in enumerate(graph.get("edges", [])):
        a, b = nodes.get(e["from"]), nodes.get(e["to"])
        if a and b:
            out.append({"id": f"e{i + 1}", "label": f"{a['label']} -> {b['label']}" + (f" ({e['label']})" if e.get("label") else ""),
                        "kind": "edge", "under": "", "struck": False, "marks": [], "depth": 0, "parent": None})
    return out


def outline(items: list[dict]) -> str:
    lines = []
    for it in items:
        if it["kind"] == "edge":
            lines.append(f"[{it['id']}] arrow: {it['label']}")
        else:
            lines.append(f"{'  ' * it['depth']}[{it['id']}] {it['label']}" + (" (struck)" if it["struck"] else ""))
    return "\n".join(lines) or "(the board is empty)"


def summary_points(text: str | None) -> list[dict]:
    """The summary's points: list items and plain lines, not its headings."""
    out, heading = [], ""
    for line in (text or "").splitlines():
        s = line.strip()
        if not s:
            continue
        if s.startswith("#") or (s.startswith("**") and s.endswith("**")) or s.endswith(":") and len(s) < 40:
            heading = s.strip("#*: ")
            continue
        s = re.sub(r"^([-*+]|\d+[.)])\s*(\[[ xX]\]\s*)?", "", s)
        if s:
            out.append({"id": f"S{len(out) + 1}", "label": s, "under": heading})
    return out


def transcript(case: dict) -> str:
    out = []
    for i, t in enumerate(case["turns"]):
        m, s = divmod(int(t.get("start") or 0), 60)
        out.append(f"[L{i + 1}] {t.get('speaker') or '?'} {m:02d}:{s:02d} {t['text']}")
    return "\n".join(out)


def gold_points(g: dict) -> list[dict]:
    pts = []
    for section in ("decisions", "actions", "problems"):
        for item in g.get(section, []):
            pts.append({"id": f"g{len(pts) + 1}", "section": section, "text": item["text"], "source": item["id"], "evidence": item.get("evidence", [])})
    return pts


def prepare(run_path: str, cases_path: str, gold_path: str, out_path: str) -> None:
    run = load_run(Path(run_path))
    cases = {c["id"]: c for c in json.loads(Path(cases_path).read_text())}
    golds = {g["meeting"]: g for g in json.loads(Path(gold_path).read_text())}
    # The manual transcript is what support is judged against, whatever the board was drawn from.
    reference = cases
    if "heard" in json.loads(Path(cases_path).read_text())[0].get("name", ""):
        ref_path = Path(cases_path).with_name("ami-reference.json")
        reference = {c["id"]: c for c in json.loads(ref_path.read_text())}
    reqs = []
    for mid, row in run.items():
        items = board_items(row["graph"])
        board = outline(items)
        pts = gold_points(golds[mid])
        ref = "\n".join(f"[{p['id']}] ({p['section'][:-1]}) {p['text']}" for p in pts)
        summ = summary_points(row.get("summary"))
        summ_text = "\n".join(f"[{s['id']}] {s['label']}" for s in summ)
        reqs.append({"id": f"{mid}/recall-board", "json": True, "max_tokens": 16000, "messages": [
            {"role": "system", "content": RECALL_SYSTEM},
            {"role": "user", "content": f"BOARD\n{board}\n\nREFERENCE POINTS\n{ref}"}]})
        if summ:
            reqs.append({"id": f"{mid}/recall-board+summary", "json": True, "max_tokens": 16000, "messages": [
                {"role": "system", "content": RECALL_SYSTEM},
                {"role": "user", "content": f"BOARD\n{board}\n\nSUMMARY\n{summ_text}\n\nREFERENCE POINTS\n{ref}"}]})
        claims = [{"id": it["id"], "label": it["label"], "under": it["under"]} for it in items if not it["struck"]] + summ
        said = transcript(reference[mid])
        for k in range(0, len(claims), SUPPORT_BATCH):
            batch = claims[k:k + SUPPORT_BATCH]
            listed = "\n".join(f"[{c['id']}] {c['label']}" + (f"   (under: {c['under']})" if c["under"] else "") for c in batch)
            reqs.append({"id": f"{mid}/support/{k // SUPPORT_BATCH}", "json": True, "max_tokens": 32000, "messages": [
                {"role": "system", "content": SUPPORT_SYSTEM},
                {"role": "user", "content": f"TRANSCRIPT\n{said}\n\nITEMS\n{listed}"}]})
    with open(out_path, "w") as f:
        for r in reqs:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"{len(reqs)} requests for {len(run)} meetings (prompts {PROMPTS_HASH})")


def bootstrap(rows: list[tuple[float, int]], n: int = 2000) -> list[float]:
    if not rows:
        return [float("nan"), float("nan")]
    rng = random.Random(0)
    rates = []
    for _ in range(n):
        pick = [rows[rng.randrange(len(rows))] for _ in rows]
        d = sum(u for _, u in pick)
        rates.append(sum(x for x, _ in pick) / d if d else 0.0)
    rates.sort()
    return [rates[int(0.025 * n)], rates[int(0.975 * n) - 1]]


def rate(rows: list[tuple[float, int]]) -> dict:
    num, den = sum(x for x, _ in rows), sum(u for _, u in rows)
    return {"rate": num / den if den else None, "ci95": bootstrap(rows), "items": den, "meetings": len(rows)}


def parse(reply: str) -> list[dict]:
    m = re.search(r"\{.*\}", reply, re.S)
    return json.loads(m.group(0))["verdicts"] if m else []


def replay(row: dict, case: dict) -> dict:
    """When items appeared, if the model had drawn each turn as soon as it was heard and one at a time: the
    lag behind the speech is the model's own time plus any queue in front of it. Hearing's own delay (about
    a second, asr-eval drafts) is not in it."""
    free_at, first_item, lags, backlog = 0.0, None, [], []
    prev_nodes = 0
    for step in row.get("turns_log", []):
        at = step.get("heard_until")
        if at is None or step.get("consolidate"):
            continue
        start = max(at, free_at)
        done = start + (step.get("ms") or 0) / 1000
        free_at = done
        lags.append(done - at)
        backlog.append(start - at)
        if first_item is None and (step.get("nodes") or 0) > prev_nodes:
            first_item = done
        prev_nodes = step.get("nodes") or prev_nodes
    end = max((t.get("end") or 0) for t in case["turns"]) if case["turns"] else 0
    lags.sort()
    q = lambda p: lags[min(len(lags) - 1, int(p * len(lags)))] if lags else None
    return {"first_item_s": first_item, "first_line_s": min((t.get("start") or 0) for t in case["turns"]) if case["turns"] else None,
            "lag_p50_s": q(0.5), "lag_p90_s": q(0.9), "lag_max_s": lags[-1] if lags else None,
            "board_done_after_end_s": (free_at - end) if lags else None, "summary_s": (row.get("summary_ms") or 0) / 1000 or None,
            "backlog_max_s": max(backlog) if backlog else None}


def structure(items: list[dict], case: dict) -> dict:
    nodes = [i for i in items if i["kind"] != "edge"]
    labels = [re.sub(r"\W+", " ", i["label"].lower()).strip() for i in nodes]
    words_board = sum(len(i["label"].split()) for i in nodes)
    words_said = sum(len(t["text"].split()) for t in case["turns"])
    return {"nodes": len(nodes), "edges": len(items) - len(nodes), "topics": sum(1 for i in nodes if i["kind"] == "topic"),
            "struck": sum(1 for i in nodes if i["struck"]), "max_depth": max((i["depth"] for i in nodes), default=0),
            "under_a_topic": (sum(1 for i in nodes if i["parent"]) / len(nodes)) if nodes else None,
            "duplicate_labels": len(labels) - len(set(labels)), "long_labels": sum(1 for i in nodes if len(i["label"]) > 80),
            "words_on_board": words_board, "words_said": words_said, "compression": (words_said / words_board) if words_board else None}


def score(run_path: str, cases_path: str, gold_path: str, replies_path: str, out_path: str) -> None:
    run = load_run(Path(run_path))
    cases = {c["id"]: c for c in json.loads(Path(cases_path).read_text())}
    golds = {g["meeting"]: g for g in json.loads(Path(gold_path).read_text())}
    replies, judge = {}, None
    for line in Path(replies_path).read_text().splitlines():
        r = json.loads(line)
        if "reply" in r:
            replies[r["id"]] = r
            judge = r.get("model")
    per, missing = {}, []
    for mid, row in run.items():
        pts = {p["id"]: p for p in gold_points(golds[mid])}
        m = {"split": golds[mid]["split"], "recall": {}, "support": {}}
        for kind in ("recall-board", "recall-board+summary"):
            r = replies.get(f"{mid}/{kind}")
            if r is None:
                if kind == "recall-board" or summary_points(row.get("summary")):
                    missing.append(f"{mid}/{kind}")
                continue
            got = {v["id"]: v for v in parse(r["reply"])}
            m["recall"][kind] = [{**pts[i], "verdict": got.get(i, {}).get("verdict", "missing"), "where": got.get(i, {}).get("where", []),
                                  "why": got.get(i, {}).get("why", ""), "unanswered": i not in got} for i in pts]
        verdicts = []
        k = 0
        while f"{mid}/support/{k}" in replies:
            verdicts += parse(replies[f"{mid}/support/{k}"]["reply"])
            k += 1
        items = board_items(row["graph"])
        claims = [i for i in items if not i["struck"]] + summary_points(row.get("summary"))
        if claims and k == 0:
            missing.append(f"{mid}/support")
        got = {v["id"]: v for v in verdicts}
        m["support"] = [{"id": c["id"], "label": c["label"], "under": c.get("under", ""), "verdict": got.get(c["id"], {}).get("verdict"),
                         "lines": got.get(c["id"], {}).get("lines", []), "why": got.get(c["id"], {}).get("why", "")} for c in claims]
        m["structure"] = structure(items, cases[mid])
        m["timing"] = replay(row, cases[mid])
        per[mid] = m
    if missing:
        sys.exit(f"{len(missing)} judgements missing, e.g. {missing[:3]}: run ask again")

    def recall(kind: str, sections: tuple, strict: bool, split: str | None = None) -> dict:
        rows = []
        for m in per.values():
            if split and m["split"] != split or kind not in m["recall"]:
                continue
            vs = [v for v in m["recall"][kind] if v["section"] in sections]
            if vs:
                rows.append((sum(1.0 if v["verdict"] == "covered" else (0.0 if strict else 0.5) if v["verdict"] == "partial" else 0.0 for v in vs), len(vs)))
        return rate(rows)

    def support(prefix: str, bad: tuple) -> dict:
        rows = []
        for m in per.values():
            vs = [v for v in m["support"] if v["verdict"] != "structure" and v["id"].startswith(prefix)]
            if vs:
                rows.append((sum(1 for v in vs if v["verdict"] in bad), len(vs)))
        return rate(rows)

    totals = {}
    for kind in ("recall-board", "recall-board+summary"):
        for split in (None, "test", "dev"):
            key = f"{kind}{'' if split is None else '/' + split}"
            totals[key] = {
                "decisions+actions": recall(kind, ("decisions", "actions"), False, split),
                "decisions+actions, strict": recall(kind, ("decisions", "actions"), True, split),
                "decisions": recall(kind, ("decisions",), False, split),
                "actions": recall(kind, ("actions",), False, split),
                "problems": recall(kind, ("problems",), False, split),
            }
    totals["unsupported, board"] = support("n", ("unsupported",))
    totals["unsupported or partly, board"] = support("n", ("unsupported", "partial"))
    totals["unsupported, summary"] = support("S", ("unsupported",))
    timing = [m["timing"] for m in per.values()]
    med = lambda xs: sorted(xs)[len(xs) // 2] if xs else None
    totals["timing (median over meetings)"] = {k: med([t[k] for t in timing if t[k] is not None]) for k in timing[0]} if timing else {}
    totals["structure (median over meetings)"] = {k: med([m["structure"][k] for m in per.values() if m["structure"][k] is not None]) for k in next(iter(per.values()))["structure"]} if per else {}
    out = {"judge": judge, "prompts": PROMPTS_HASH, "run": Path(run_path).name, "cases": Path(cases_path).name, "totals": totals, "meetings": per}
    Path(out_path).write_text(json.dumps(out, indent=1, ensure_ascii=False))
    for k, v in totals.items():
        print(k, json.dumps(v)[:400])


def timing(run_path: str, cases_path: str) -> None:
    run = load_run(Path(run_path))
    cases = {c["id"]: c for c in json.loads(Path(cases_path).read_text())}
    per = {mid: replay(row, cases[mid]) for mid, row in run.items()}
    med = lambda xs: sorted(xs)[len(xs) // 2] if xs else None
    keys = next(iter(per.values())).keys()
    print(json.dumps({"meetings": per, "median": {k: med([t[k] for t in per.values() if t[k] is not None]) for k in keys}}, indent=1))


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[:1] == ["timing"] and len(a) == 3:
        timing(*a[1:])
    elif a[:1] == ["prepare"] and len(a) == 5:
        prepare(*a[1:])
    elif a[:1] == ["score"] and len(a) == 6:
        score(*a[1:])
    else:
        sys.exit(__doc__)
