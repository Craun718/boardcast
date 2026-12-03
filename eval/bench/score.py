"""Scores what a system heard against a test set's references: words (or characters) and who spoke.

    python3 -I eval/bench/score.py <data dir> <set> <language> <hypothesis dir> <label> [--out <dir>] [--no-fillers]

<hypothesis dir> holds one <session>.json per recording, as `asr-eval hear` writes them (eval/bench/whisper.py
writes the same shape): {"duration", "elapsed", "sentences": [{"start", "end", "text", "speaker"}]}.
<set> names the references refs.py wrote (<data dir>/refs/<set>.seglst.json and .rttm).

Text is normalised exactly as crates/asr-eval/src/score.rs does (NFKC, lower case, punctuation, symbols and
spaces ignored; English in words, Chinese and Japanese in characters), then scored with meeteval:

- meetings (several speakers, overlap): tcORC-WER, the headline (no speaker labels needed; each reference
  turn goes to one output stream, words must fall within 5 s of their reference time), ORC-WER without the
  time limit, and cpWER (speaker-attributed: the system's speaker labels must also be right);
- single utterances (FLEURS, ReazonSpeech): plain WER/CER per recording, summed;
- DER and JER with pyannote.metrics where the references have speaker turns: 0.25 s forgiveness collar each
  side, overlapped speech scored, and again with overlap left out; scored within the span the reference covers.

Rates are totals over the set (errors over reference units), never across languages, with a 95% bootstrap
interval over recordings (2,000 resamples, seed 0). Writes <out>/<set>-<label>.json and .md.
"""

import json
import random
import sys
import unicodedata
from pathlib import Path


def is_han(c: str) -> bool:
    o = ord(c)
    return (0x2E80 <= o <= 0x2FDF or o in (0x3005, 0x3007) or 0x3021 <= o <= 0x3029 or 0x3038 <= o <= 0x303B
            or 0x3400 <= o <= 0x4DBF or 0x4E00 <= o <= 0x9FFF or 0xF900 <= o <= 0xFAFF or 0x20000 <= o <= 0x323AF)


def tokens(text: str, language: str) -> list[str]:
    """crates/asr-eval/src/score.rs `tokens`, line for line."""
    clean = "".join(c for c in unicodedata.normalize("NFKC", text).lower() if c not in "’'_")
    out: list[str] = []
    if language == "en":
        word = ""
        for c in clean:
            if c.isalnum():
                word += c
            elif word:
                out.append(word)
                word = ""
        if word:
            out.append(word)
    elif language == "zh-en":
        latin = ""
        for c in clean:
            if ("a" <= c <= "z") or ("0" <= c <= "9"):
                latin += c
                continue
            if latin:
                out.append(latin)
                latin = ""
            if is_han(c) or c.isalnum():
                out.append(c)
        if latin:
            out.append(latin)
    else:
        out = [c for c in clean if c.isalnum()]
    return out


# Hesitations an English reference writes and a recognizer may leave out; with --no-fillers they are dropped from
# both sides, as Whisper-style normalisation does, so the rate is about words.
FILLERS = {"um", "umm", "uh", "uhm", "uhh", "er", "erm", "ah", "eh", "hm", "hmm", "mm", "mmm", "mhm", "mmhmm", "uhhuh"}
NO_FILLERS = False


def drop_fillers(words: list[str], language: str) -> list[str]:
    return [w for w in words if w not in FILLERS] if NO_FILLERS and language == "en" else words


def edits(ref: list[str], hyp: list[str]) -> int:
    prev = list(range(len(hyp) + 1))
    for i, w in enumerate(ref):
        cur = [i + 1]
        for j, g in enumerate(hyp):
            cur.append(min(cur[j] + 1, prev[j + 1] + 1, prev[j] + (w != g)))
        prev = cur
    return prev[-1]


def bootstrap(rows: list[tuple[int, int]], n: int = 2000) -> tuple[float, float]:
    """95% interval of sum(errors) / sum(units), resampling recordings."""
    if not rows:
        return (float("nan"), float("nan"))
    rng = random.Random(0)
    rates = []
    for _ in range(n):
        pick = [rows[rng.randrange(len(rows))] for _ in rows]
        units = sum(u for _, u in pick)
        rates.append(sum(e for e, _ in pick) / units if units else 0.0)
    rates.sort()
    return (rates[int(0.025 * n)], rates[int(0.975 * n) - 1])


def total(rows: list[tuple[int, int]]) -> dict:
    errors, units = sum(e for e, _ in rows), sum(u for _, u in rows)
    lo, hi = bootstrap(rows)
    return {"errors": errors, "units": units, "rate": errors / units if units else None, "ci95": [lo, hi], "recordings": len(rows)}


def seglst(segs: list[dict], language: str) -> list[dict]:
    out = []
    for s in segs:
        words = " ".join(drop_fillers(tokens(s["words"], language), language))
        if words:
            out.append({**s, "words": words})
    return out


def load_hyp(hyp_dir: Path, sessions: set[str]) -> tuple[list[dict], dict]:
    segs, meta = [], {}
    for sid in sorted(sessions):
        path = hyp_dir / f"{sid}.json"
        if not path.is_file():
            sys.exit(f"{path} is missing: every recording of the set must be heard, none skipped")
        h = json.loads(path.read_text())
        meta[sid] = {k: h.get(k) for k in ("duration", "elapsed", "rtf")}
        for s in h["sentences"]:
            segs.append({"session_id": sid, "speaker": s.get("speaker") or "?", "start_time": float(s["start"]),
                         "end_time": float(s["end"]), "words": s["text"]})
    return segs, meta


def words_scores(ref: list[dict], hyp: list[dict], language: str, meeting: bool) -> dict:
    sessions = sorted({s["session_id"] for s in ref})
    if not meeting:
        rows, per = [], {}
        for sid in sessions:
            r = drop_fillers(tokens(" ".join(s["words"] for s in ref if s["session_id"] == sid), language), language)
            h = drop_fillers(tokens(" ".join(s["words"] for s in sorted(hyp, key=lambda x: x["start_time"]) if s["session_id"] == sid), language), language)
            rows.append((edits(r, h), len(r)))
            per[sid] = {"errors": rows[-1][0], "units": rows[-1][1]}
        return {"wer": total(rows), "per_recording": per}
    import meeteval
    from meeteval.wer.api import cpwer, orcwer, tcorcwer

    r, h = meeteval.io.SegLST(seglst(ref, language)), meeteval.io.SegLST(seglst(hyp, language))
    # The app writes one stream of sentences: ORC matches every reference turn to it, whatever speaker the
    # sentence was given (several hypothesis streams would also make ORC's matching exponential).
    one = meeteval.io.SegLST([{**s, "speaker": "stream"} for s in seglst(hyp, language)])
    out, per = {}, {}
    for name, fn, hyp_streams, kw in [("tcorc", tcorcwer, one, {"collar": 5}), ("orc", orcwer, one, {}), ("cp", cpwer, h, {})]:
        result = fn(r, hyp_streams, **kw)
        rows = []
        for sid in sessions:
            e = result.get(sid)
            errs, units = (e.errors, e.length) if e is not None else (0, 0)
            rows.append((errs, units))
            per.setdefault(sid, {})[name] = {"errors": errs, "units": units}
        out[name] = total(rows)
    out["per_recording"] = per
    return out


def der_scores(data: Path, name: str, hyp: list[dict]) -> dict | None:
    rttm = data / "refs" / f"{name}.rttm"
    if not rttm.is_file() or rttm.stat().st_size == 0:
        return None
    from pyannote.core import Annotation, Segment, Timeline
    from pyannote.metrics.diarization import DiarizationErrorRate, JaccardErrorRate

    refs: dict[str, Annotation] = {}
    for line in rttm.read_text().splitlines():
        _, sid, _, start, dur, _, _, spk, *_ = line.split()
        a = refs.setdefault(sid, Annotation(uri=sid))
        a[Segment(float(start), float(start) + float(dur)), len(a)] = spk
    out = {}
    for label, skip in [("der", False), ("der_no_overlap", True)]:
        metric = DiarizationErrorRate(collar=0.5, skip_overlap=skip)
        rows = []
        for sid, ref in sorted(refs.items()):
            h = Annotation(uri=sid)
            for i, s in enumerate(x for x in hyp if x["session_id"] == sid):
                if s["end_time"] > s["start_time"]:
                    h[Segment(s["start_time"], s["end_time"]), i] = s["speaker"]
            uem = Timeline([ref.get_timeline().extent()])
            d = metric(ref, h, uem=uem, detailed=True)
            # Errors and total in seconds, so the set's rate weighs recordings by their speech.
            rows.append((d["confusion"] + d["missed detection"] + d["false alarm"], d["total"]))
        t = total([(e, u) for e, u in rows])
        out[label] = {**t, "components": {k: abs(metric[k]) for k in ("confusion", "missed detection", "false alarm")}}
    jer = JaccardErrorRate(collar=0.5)
    for sid, ref in sorted(refs.items()):
        h = Annotation(uri=sid)
        for i, s in enumerate(x for x in hyp if x["session_id"] == sid):
            if s["end_time"] > s["start_time"]:
                h[Segment(s["start_time"], s["end_time"]), i] = s["speaker"]
        jer(ref, h, uem=Timeline([ref.get_timeline().extent()]))
    out["jer"] = abs(jer)
    return out


def main() -> None:
    global NO_FILLERS
    args = sys.argv[1:]
    if "--no-fillers" in args:
        NO_FILLERS = True
        args.remove("--no-fillers")
    out_dir = None
    if "--out" in args:
        i = args.index("--out")
        out_dir = Path(args[i + 1]).expanduser()
        del args[i:i + 2]
    if len(args) != 5:
        sys.exit(__doc__)
    data, name, language, hyp_dir, label = Path(args[0]).expanduser(), args[1], args[2], Path(args[3]).expanduser(), args[4]
    ref = json.loads((data / "refs" / f"{name}.seglst.json").read_text())
    sessions = {s["session_id"] for s in ref}
    hyp, meta = load_hyp(hyp_dir, sessions)
    meeting = len({s["speaker"] for s in ref}) > 1
    result = {"set": name, "language": language, "label": label, "meeting": meeting, "no_fillers": NO_FILLERS, "sessions": len(sessions),
              "audio_seconds": sum(m["duration"] or 0 for m in meta.values()),
              "elapsed_seconds": sum(m["elapsed"] or 0 for m in meta.values()),
              "words": words_scores(ref, hyp, language, meeting), "speakers": der_scores(data, name, hyp) if meeting else None}
    result["rtf"] = result["elapsed_seconds"] / result["audio_seconds"] if result["audio_seconds"] else None
    out_dir = out_dir or hyp_dir.parent / "scores"
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / f"{name}-{label}.json").write_text(json.dumps(result, indent=1, ensure_ascii=False))
    unit = "WER" if language == "en" else "CER"
    pct = lambda t: f"{100 * t['rate']:.2f}% [{100 * t['ci95'][0]:.2f}, {100 * t['ci95'][1]:.2f}]" if t["rate"] is not None else "—"
    w = result["words"]
    lines = [f"## {name} · {label}", "", f"{result['sessions']} recordings, {result['audio_seconds'] / 3600:.2f} h, RTF {result['rtf'] or 0:.3f}", ""]
    if meeting:
        lines += [f"| tcORC-{unit} | ORC-{unit} | cp{unit} |", "|---:|---:|---:|", f"| {pct(w['tcorc'])} | {pct(w['orc'])} | {pct(w['cp'])} |"]
        if result["speakers"]:
            s = result["speakers"]
            lines += ["", "| DER | DER, overlap left out | JER |", "|---:|---:|---:|",
                      f"| {pct(s['der'])} | {pct(s['der_no_overlap'])} | {100 * s['jer']:.2f}% |"]
    else:
        lines += [f"| {unit} |", "|---:|", f"| {pct(w['wer'])} |"]
    (out_dir / f"{name}-{label}.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
