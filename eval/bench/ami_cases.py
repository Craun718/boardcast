"""AMI meetings as board cases for `alcyo-tools agent-eval --cases`, and the summaries' decisions and actions
as the gold the board is judged against (judge.py).

    python3 -I eval/bench/ami_cases.py <data dir> reference <out.json>             the manual transcript
    python3 -I eval/bench/ami_cases.py <data dir> heard <hear dir> <out.json>      what Alcyo heard (asr-eval hear)
    python3 -I eval/bench/ami_cases.py <data dir> gold <out.json>

Meetings: the scenario meetings of the AMI test set (ES2004, IS1009, TS3003; EN2002 has no summary) and of its
dev set (ES2011, IS1008, TS3004); `heard` takes those it finds in <hear dir>.

reference: each official segment is a line, its words with their punctuation, said by the speaker's letter.
heard: each sentence the app heard is a line, said by the speaker the app gave it. Both carry start and end.

gold: for each meeting, the sentences under ABSTRACT, DECISIONS, PROBLEMS/ISSUES and ACTIONS of the official
abstractive summary, each with the dialogue acts the extractive summary links it to (speaker, time, words):
the evidence a human checking a judgement reads.
"""

import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

NITE = "{http://nite.sourceforge.net/}"
TEST = [f"{m}{s}" for m in ["ES2004", "IS1009", "TS3003"] for s in "abcd"]
DEV = [f"{m}{s}" for m in ["ES2011", "IS1008", "TS3004"] for s in "abcd"]


class Words:
    """A speaker's words file: ids in order, with times, text and whether each is punctuation."""

    def __init__(self, ann: Path, meeting: str, spk: str):
        self.items = []
        for w in ET.parse(ann / "words" / f"{meeting}.{spk}.words.xml").getroot():
            self.items.append((w.get(NITE + "id"), w.tag, w.get("starttime"), w.get("endtime"), (w.text or "").strip(), w.get("punc") == "true"))
        self.index = {it[0]: i for i, it in enumerate(self.items)}

    def span(self, href: str):
        ids = re.findall(r"id\(([^)]+)\)", href)
        a, b = self.index[ids[0]], self.index[ids[-1]]
        return self.items[a:b + 1]


def join(items) -> str:
    out = ""
    for _, tag, _, _, text, punc in items:
        if tag != "w" or not text:
            continue
        out += text if punc or not out else " " + text
    return out.strip()


def times(items):
    ts = [(float(s), float(e)) for _, tag, s, e, _, _ in items if tag == "w" and s and e]
    return (min(t[0] for t in ts), max(t[1] for t in ts)) if ts else (None, None)


def speakers(ann: Path, meeting: str) -> list[str]:
    return sorted(p.name.split(".")[1] for p in (ann / "words").glob(f"{meeting}.*.words.xml"))


def reference(ann: Path, meeting: str) -> list[dict]:
    lines = []
    for spk in speakers(ann, meeting):
        words = Words(ann, meeting, spk)
        for seg in ET.parse(ann / "segments" / f"{meeting}.{spk}.segments.xml").getroot():
            child = seg.find(NITE + "child")
            if child is None:
                continue
            text = join(words.span(child.get("href")))
            if text:
                lines.append({"speaker": spk, "text": text, "start": float(seg.get("transcriber_start")), "end": float(seg.get("transcriber_end"))})
    return sorted(lines, key=lambda l: l["start"])


def heard(hear_dir: Path, meeting: str) -> list[dict] | None:
    path = hear_dir / f"{meeting}.json"
    if not path.is_file():
        return None
    return [{"speaker": s.get("speaker"), "text": s["text"], "start": s["start"], "end": s["end"]}
            for s in json.loads(path.read_text())["sentences"] if s["text"].strip()]


def gold(ann: Path, meeting: str) -> dict:
    root = ET.parse(ann / "abstractive" / f"{meeting}.abssumm.xml").getroot()
    sections = {}
    for part in root:
        # "NA." stands for a section with nothing in it.
        sections[part.tag] = [{"id": s.get(NITE + "id"), "text": (s.text or "").strip()} for s in part.iter("sentence")
                              if (s.text or "").strip().rstrip(".").upper() not in ("", "NA", "N/A", "NONE")]
    # Abstractive sentence -> the dialogue acts linked to it.
    links: dict[str, list[str]] = {}
    path = ann / "extractive" / f"{meeting}.summlink.xml"
    if path.is_file():
        for link in ET.parse(path).getroot():
            ptr = {p.get("role"): p.get("href") for p in link.findall(NITE + "pointer")}
            if "abstractive" in ptr and "extractive" in ptr:
                a = re.search(r"id\(([^)]+)\)", ptr["abstractive"]).group(1)
                links.setdefault(a, []).append(ptr["extractive"])
    das: dict[str, dict] = {}
    for spk in speakers(ann, meeting):
        f = ann / "dialogueActs" / f"{meeting}.{spk}.dialog-act.xml"
        if not f.is_file():
            continue
        words = Words(ann, meeting, spk)
        for d in ET.parse(f).getroot():
            child = d.find(NITE + "child")
            if child is None:
                continue
            items = words.span(child.get("href"))
            s, e = times(items)
            das[d.get(NITE + "id")] = {"speaker": spk, "start": s, "end": e, "text": join(items)}
    for items in sections.values():
        for item in items:
            ev = []
            for href in links.get(item["id"], []):
                da = re.search(r"id\(([^)]+)\)", href).group(1)
                if da in das:
                    ev.append(das[da])
            item["evidence"] = sorted(ev, key=lambda x: x["start"] or 0)
    return {"meeting": meeting, "split": "test" if meeting in TEST else "dev", **sections}


def main() -> None:
    a = sys.argv[1:]
    if len(a) < 3:
        sys.exit(__doc__)
    ann = Path(a[0]).expanduser() / "ami/annotations"
    kind = a[1]
    if kind == "gold":
        out = [gold(ann, m) for m in TEST + DEV]
        Path(a[2]).write_text(json.dumps(out, ensure_ascii=False, indent=1))
        n = {k: sum(len(g.get(k, [])) for g in out) for k in ("abstract", "decisions", "problems", "actions")}
        print(f"gold: {len(out)} meetings, {n}")
        return
    cases = []
    for m in TEST + DEV:
        if kind == "reference":
            lines = reference(ann, m)
        elif kind == "heard":
            lines = heard(Path(a[2]).expanduser(), m)
            if lines is None:
                continue
        else:
            sys.exit(__doc__)
        cases.append({"id": m, "name": f"AMI {m} ({'test' if m in TEST else 'dev'}), {kind}", "turns": lines, "gold": {}})
    Path(a[-1]).write_text(json.dumps(cases, ensure_ascii=False, indent=0))
    print(f"{kind}: {len(cases)} meetings, {sum(len(c['turns']) for c in cases)} lines")


if __name__ == "__main__":
    main()
