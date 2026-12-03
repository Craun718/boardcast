"""Reference transcripts and speaker turns of the benchmark's test sets, as SegLST JSON (meeteval's format) and
RTTM, from the publishers' own annotations.

    python3 -I eval/bench/refs.py <data dir> ami|alimeeting|aishell4|fleurs-ja

Writes <data dir>/refs/<set>.seglst.json (one segment per speaker turn: session_id, speaker, start_time,
end_time, words) and <data dir>/refs/<set>.rttm (speech per speaker, for DER).

- AMI: the manual words of each speaker, grouped by the official segments; only <w> elements, punctuation
  dropped; vocal sounds, gaps and disfluency markers are not words and are left out. RTTM: each speaker's word
  times, joined across gaps under 0.5 s.
- AliMeeting, AISHELL-4: every speaker tier of the official TextGrid, an interval per segment; nonlexical tags
  in angle brackets and markup ("<sil>", "&", "<%>") removed. RTTM: the intervals.
- FLEURS: one utterance per recording, raw_transcription.
"""

import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

NITE = "{http://nite.sourceforge.net/}"
AMI_TEST = [f"{m}{s}" for m in ["ES2004", "IS1009", "TS3003", "EN2002"] for s in "abcd"]
AMI_DEV_SCENARIO = [f"{m}{s}" for m in ["ES2011", "IS1008", "TS3004"] for s in "abcd"]


def ami_words(ann: Path, meeting: str, spk: str) -> dict:
    words = {}
    for w in ET.parse(ann / "words" / f"{meeting}.{spk}.words.xml").getroot():
        if w.tag != "w" or w.get("punc") == "true":
            continue
        words[w.get(NITE + "id")] = (float(w.get("starttime", "nan")), float(w.get("endtime", "nan")), (w.text or "").strip())
    return words


def ami_segments(ann: Path, meeting: str) -> list[dict]:
    out = []
    for path in sorted((ann / "segments").glob(f"{meeting}.*.segments.xml")):
        spk = path.name.split(".")[1]
        words = ami_words(ann, meeting, spk)
        order = list(words)
        index = {k: i for i, k in enumerate(order)}
        all_ids = [w.get(NITE + "id") for w in ET.parse(ann / "words" / f"{meeting}.{spk}.words.xml").getroot()]
        for seg in ET.parse(path).getroot():
            child = seg.find(NITE + "child")
            if child is None:
                continue
            ids = re.findall(r"id\(([^)]+)\)", child.get("href"))
            first, last = ids[0], ids[-1]
            span = all_ids[all_ids.index(first): all_ids.index(last) + 1]
            ws = [words[i] for i in span if i in index]
            text = " ".join(t for _, _, t in ws if t)
            if not text:
                continue
            out.append({"session_id": meeting, "speaker": spk, "start_time": float(seg.get("transcriber_start")),
                        "end_time": float(seg.get("transcriber_end")), "words": text})
    return sorted(out, key=lambda s: s["start_time"])


def ami_rttm(ann: Path, meeting: str, gap: float = 0.5) -> list[tuple]:
    turns = []
    for path in sorted((ann / "words").glob(f"{meeting}.*.words.xml")):
        spk = path.name.split(".")[1]
        times = sorted((s, e) for s, e, _ in ami_words(ann, meeting, spk).values() if e > s)
        for s, e in times:
            if turns and turns[-1][2] == spk and s - turns[-1][1] < gap:
                turns[-1] = (turns[-1][0], max(turns[-1][1], e), spk)
            else:
                turns.append((s, e, spk))
    return turns


def textgrid(path: Path) -> list[tuple]:
    """(tier name, start, end, text) of every non-empty interval of a long-format TextGrid."""
    text = path.read_text(encoding="utf-8", errors="replace")
    out = []
    for tier in re.split(r"\n\s*item \[\d+\]:", text)[1:]:
        name = re.search(r'name = "([^"]*)"', tier).group(1)
        for xmin, xmax, t in re.findall(r'xmin = ([\d.]+)\s*\n\s*xmax = ([\d.]+)\s*\n\s*text = "([^"]*)"', tier):
            if t.strip():
                out.append((name, float(xmin), float(xmax), t))
    return out


def clean_mandarin(t: str) -> str:
    t = re.sub(r"<[^>]*>", "", t)
    return t.replace("&", "").replace("%", "").strip()


def mandarin(grids: list[Path], session) -> tuple[list[dict], list[tuple]]:
    segs, rttm = [], []
    for g in grids:
        sid = session(g)
        for spk, s, e, t in textgrid(g):
            t = clean_mandarin(t)
            rttm.append((sid, s, e, spk))
            if t:
                segs.append({"session_id": sid, "speaker": spk, "start_time": s, "end_time": e, "words": t})
    return segs, rttm


def write(data: Path, name: str, segs: list[dict], rttm: list[tuple]) -> None:
    out = data / "refs"
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{name}.seglst.json").write_text(json.dumps(segs, ensure_ascii=False, indent=0))
    with open(out / f"{name}.rttm", "w") as f:
        for sid, s, e, spk in rttm:
            f.write(f"SPEAKER {sid} 1 {s:.3f} {e - s:.3f} <NA> <NA> {spk} <NA> <NA>\n")
    print(f"{name}: {len({s['session_id'] for s in segs})} sessions, {len(segs)} segments")


def main(data: Path, name: str) -> None:
    if name == "ami":
        ann = data / "ami/annotations"
        for subset, meetings in [("ami", AMI_TEST), ("ami-dev-scenario", AMI_DEV_SCENARIO)]:
            segs = [s for m in meetings for s in ami_segments(ann, m)]
            rttm = [(m, s, e, spk) for m in meetings for s, e, spk in ami_rttm(ann, m)]
            write(data, subset, segs, rttm)
    elif name == "alimeeting":
        grids = sorted((data / "alimeeting/Test_Ali/Test_Ali_far/textgrid_dir").glob("*.TextGrid"))
        write(data, name, *mandarin(grids, lambda g: g.stem))
    elif name == "aishell4":
        grids = sorted((data / "aishell4/test/TextGrid").glob("*.TextGrid"))
        write(data, name, *mandarin(grids, lambda g: g.stem))
    elif name == "fleurs-ja":
        refs = json.loads((data / "fleurs-ja/references.json").read_text())
        segs = [{"session_id": k, "speaker": "A", "start_time": 0.0, "end_time": 0.0, "words": v} for k, v in refs.items()]
        write(data, name, segs, [])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]).expanduser(), sys.argv[2])
