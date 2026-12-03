"""The glance test: does a board let someone who missed the meeting get what matters in about two minutes?

    python3 -I eval/bench/glance.py questions <gold.json> <cases.json> <requests.jsonl>
    alcyo-tools ask <requests.jsonl> <replies.jsonl> --saved --workers 4
    python3 -I eval/bench/glance.py read <run.json> <questions.replies.jsonl> <requests.jsonl> [--words 450]
    alcyo-tools ask …                                                    (the reader)
    python3 -I eval/bench/glance.py grade <run.json> <questions.replies.jsonl> <read.replies.jsonl> <requests.jsonl>
    alcyo-tools ask …                                                    (the grader, and chit-chat labels)
    python3 -I eval/bench/glance.py score <run.json> <judged.json> <questions.replies.jsonl> <read.replies.jsonl> <grade.replies.jsonl> <out.json>

Questions: five per meeting, written once by a model from the meeting's official AMI summary (abstract,
decisions, actions, problems) and its manual transcript, each with a gold answer: what was decided, who does what,
what is still open, a key number, and what the meeting was mainly about. The same questions serve every board, so
boards are compared on equal terms; a sample is checked by a person (review.py).

Reading: the reader model sees only the board, as its outline text in board order (the board's content, standing
in for the drawing), cut after --words words (450: about two minutes at 230 words a minute), and answers each
question from it or says it is not there. Grading: another request compares each answer with the gold answer:
right (1), partly (0.5) or wrong / not there (0).

Also per board: items, near-duplicate labels (word sets 80% the same), the share of items that are chit-chat
(greetings, introductions, filler, talk about the meeting itself; labelled by the model), and of the gold
decisions and actions the judge found on the board (judge.py), how many sit at the top two levels (a topic or
directly under one) rather than deeper.
"""

import json
import random
import re
import sys
from pathlib import Path

QUESTIONS = """You write a short quiz for someone who missed a meeting, to test whether a page of notes tells them what matters.
You get the meeting's official summary, written by a human annotator (ABSTRACT, DECISIONS, ACTIONS, PROBLEMS), and the transcript.
Write exactly 5 questions, one of each type, each answerable in a few words, with the answer:
1. "decision": what was decided about something specific (prefer a DECISIONS sentence).
2. "action": who will do what next, or what was assigned (prefer an ACTIONS sentence; if there is none, what the next step is).
3. "open": a problem or question left unresolved (prefer a PROBLEMS sentence).
4. "number": a key number stated in the meeting (price, cost, size, count, date) and what it is for; take it from the transcript.
5. "gist": what the meeting was mainly about or for.
Answers must be stated in the summary or the transcript; do not infer. Ask about substance, not about who spoke when. Do not mention the notes, the summary or the transcript in the question.
Reply with JSON only: {"questions": [{"id": "q1", "type": "decision", "question": "...", "answer": "...", "source": "<the summary sentence or transcript line it comes from>"}]}"""

READ = """You missed a meeting. All you have is the whiteboard below, written during it. Answer each question from the whiteboard only, in a few words. If the whiteboard does not say, answer exactly "not on the board". Do not guess and do not use outside knowledge.
Reply with JSON only: {"answers": [{"id": "q1", "answer": "..."}]}"""

GRADE = """You grade short answers against gold answers about a meeting.
For each question: "right" if the answer states the gold answer's essential content (paraphrase and extra detail are fine; for a number the number must match); "partly" if it is incomplete or only partly right; "wrong" if it is wrong, missing, or "not on the board".
Reply with JSON only: {"grades": [{"id": "q1", "grade": "right|partly|wrong"}]}"""

CHITCHAT = """Label each whiteboard item from a meeting. "chit-chat": greetings, introductions and names alone, small talk, filler, jokes, or talk about the meeting itself (who speaks next, can you hear me, the time left, the slides not working). "content": anything about the meeting's subject: facts, ideas, options, decisions, tasks, problems, questions, numbers, topic headings.
Reply with JSON only: {"labels": [{"id": "n1", "label": "content|chit-chat"}]}"""


def load_judge():
    import importlib.util

    spec = importlib.util.spec_from_file_location("bench_judge", Path(__file__).with_name("judge.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def replies(path: str) -> dict:
    out = {}
    for line in Path(path).read_text().splitlines():
        r = json.loads(line)
        if "reply" in r:
            m = re.search(r"\{.*\}", r["reply"], re.S)
            if m:
                out[r["id"]] = json.loads(m.group(0))
    return out


def write(reqs: list[dict], path: str) -> None:
    with open(path, "w") as f:
        for r in reqs:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"{len(reqs)} requests in {path}")


def ask(rid: str, system: str, user: str, tokens: int = 16000) -> dict:
    return {"id": rid, "json": True, "max_tokens": tokens, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]}


def questions(gold_path: str, cases_path: str, out: str) -> None:
    judge = load_judge()
    cases = {c["id"]: c for c in json.loads(Path(cases_path).read_text())}
    reqs = []
    for g in json.loads(Path(gold_path).read_text()):
        summ = "\n".join(f"{k.upper()}:\n" + "\n".join(f"- {s['text']}" for s in g.get(k, [])) for k in ("abstract", "decisions", "actions", "problems"))
        reqs.append(ask(g["meeting"], QUESTIONS, f"SUMMARY\n{summ}\n\nTRANSCRIPT\n{judge.transcript(cases[g['meeting']])}"))
    write(reqs, out)


def board_text(row: dict, words: int) -> str:
    """The board's outline, top to bottom, without ids, cut after `words` words."""
    judge = load_judge()
    lines, n = [], 0
    for it in judge.board_items(row["graph"]):
        label = it["label"] if it["kind"] != "edge" else f"arrow: {it['label']}"
        line = "  " * it["depth"] + label + (" (struck out)" if it["struck"] else "")
        n += len(label.split())
        if n > words:
            lines.append("…")
            break
        lines.append(line)
    return "\n".join(lines)


def read(run_path: str, q_path: str, out: str, words: int) -> None:
    run = json.loads(Path(run_path).read_text())
    qs = replies(q_path)
    reqs = []
    for row in run:
        if row["id"] not in qs:
            continue
        listed = "\n".join(f"[{q['id']}] {q['question']}" for q in qs[row["id"]]["questions"])
        reqs.append(ask(row["id"], READ, f"WHITEBOARD\n{board_text(row, words)}\n\nQUESTIONS\n{listed}", 8000))
    write(reqs, out)


def grade(run_path: str, q_path: str, read_path: str, out: str) -> None:
    judge = load_judge()
    run = json.loads(Path(run_path).read_text())
    qs, ans = replies(q_path), replies(read_path)
    reqs = []
    for row in run:
        mid = row["id"]
        if mid in qs and mid in ans:
            got = {a["id"]: a["answer"] for a in ans[mid]["answers"]}
            listed = "\n".join(f"[{q['id']}] Q: {q['question']}\n  gold: {q['answer']}\n  answer: {got.get(q['id'], 'not on the board')}" for q in qs[mid]["questions"])
            reqs.append(ask(f"{mid}/grade", GRADE, listed, 8000))
        items = [i for i in judge.board_items(row["graph"]) if i["kind"] != "edge"]
        for k in range(0, len(items), 80):
            listed = "\n".join(f"[{i['id']}] {i['label']}" for i in items[k:k + 80])
            reqs.append(ask(f"{mid}/chitchat/{k // 80}", CHITCHAT, listed, 16000))
    write(reqs, out)


def near_duplicates(labels: list[str]) -> int:
    sets = [frozenset(re.findall(r"\w+", l.lower())) for l in labels]
    dup = 0
    for i, a in enumerate(sets):
        if a and any(len(a & b) / len(a | b) >= 0.8 for b in sets[:i] if b):
            dup += 1
    return dup


def bootstrap(rows: list[tuple[float, int]]) -> list[float]:
    rng = random.Random(0)
    rates = sorted(sum(x for x, _ in p) / max(1, sum(u for _, u in p)) for p in ([rows[rng.randrange(len(rows))] for _ in rows] for _ in range(2000)))
    return [rates[50], rates[1949]]


def score(run_path: str, judged_path: str, q_path: str, read_path: str, grade_path: str, out: str) -> None:
    judge = load_judge()
    run = {r["id"]: r for r in json.loads(Path(run_path).read_text())}
    judged = json.loads(Path(judged_path).read_text())["meetings"] if judged_path != "-" else {}
    qs, ans, gr = replies(q_path), replies(read_path), replies(grade_path)
    per, rows, by_type = {}, [], {}
    for mid, row in run.items():
        items = judge.board_items(row["graph"])
        nodes = [i for i in items if i["kind"] != "edge"]
        depth = {i["id"]: i["depth"] for i in nodes}
        labels = {}
        k = 0
        while f"{mid}/chitchat/{k}" in gr:
            labels.update({l["id"]: l["label"] for l in gr[f"{mid}/chitchat/{k}"]["labels"]})
            k += 1
        m = {"items": len(nodes), "near_duplicates": near_duplicates([i["label"] for i in nodes]),
             "chit_chat": sum(1 for i in nodes if labels.get(i["id"]) == "chit-chat"), "labelled": sum(1 for i in nodes if i["id"] in labels)}
        found = [v for v in judged.get(mid, {}).get("recall", {}).get("recall-board", []) if v["section"] in ("decisions", "actions") and v["verdict"] != "missing"]
        tops = [min((depth[w] for w in v["where"] if w in depth), default=None) for v in found]
        m["gold_on_board"] = len(found)
        m["gold_at_top_two_levels"] = sum(1 for t in tops if t is not None and t <= 1)
        m["gold_total"] = sum(1 for v in judged.get(mid, {}).get("recall", {}).get("recall-board", []) if v["section"] in ("decisions", "actions"))
        if f"{mid}/grade" in gr:
            g = {x["id"]: x["grade"] for x in gr[f"{mid}/grade"]["grades"]}
            types = {q["id"]: q["type"] for q in qs[mid]["questions"]}
            pts = {i: {"right": 1.0, "partly": 0.5}.get(v, 0.0) for i, v in g.items()}
            m["glance"] = {"score": sum(pts.values()), "of": len(types), "grades": g,
                           "answers": {a["id"]: a["answer"] for a in ans.get(mid, {}).get("answers", [])}}
            rows.append((sum(pts.values()), len(types)))
            for i, t in types.items():
                by_type.setdefault(t, []).append(pts.get(i, 0.0))
        per[mid] = m
    med = lambda xs: sorted(xs)[len(xs) // 2] if xs else None
    total = lambda key: sum(m[key] for m in per.values())
    totals = {
        "glance score": {"rate": sum(x for x, _ in rows) / max(1, sum(u for _, u in rows)), "ci95": bootstrap(rows) if rows else None, "questions": sum(u for _, u in rows), "meetings": len(rows)},
        "glance by type": {t: sum(v) / len(v) for t, v in by_type.items()},
        "items per meeting (median)": med([m["items"] for m in per.values()]),
        "near-duplicate share": total("near_duplicates") / max(1, total("items")),
        "chit-chat share": total("chit_chat") / max(1, total("labelled")),
        "gold decisions+actions on the board": total("gold_on_board") / max(1, total("gold_total")),
        "of those, at the top two levels": total("gold_at_top_two_levels") / max(1, total("gold_on_board")),
    }
    Path(out).write_text(json.dumps({"run": Path(run_path).name, "totals": totals, "meetings": per}, indent=1, ensure_ascii=False))
    print(json.dumps(totals, indent=1))


if __name__ == "__main__":
    a = sys.argv[1:]
    words = int(a[a.index("--words") + 1]) if "--words" in a else 450
    a = [x for i, x in enumerate(a) if x != "--words" and (i == 0 or a[i - 1] != "--words")]
    if a[:1] == ["questions"] and len(a) == 4:
        questions(*a[1:])
    elif a[:1] == ["read"] and len(a) == 4:
        read(*a[1:], words)
    elif a[:1] == ["grade"] and len(a) == 5:
        grade(*a[1:])
    elif a[:1] == ["score"] and len(a) == 7:
        score(*a[1:])
    else:
        sys.exit(__doc__)
