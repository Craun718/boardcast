"""A page for a person to check the judge's verdicts on a few meetings, saving every answer beside it.

    python3 -I eval/bench/review.py make <judged.json> <cases.json> <out dir> <meeting>... [--supported N]
    python3 -I eval/bench/review.py boards <out dir> <run.json>          each meeting's whole board and summary
    python3 -I eval/bench/review.py translate-requests <out dir> <requests.jsonl>
    alcyo-tools ask <requests.jsonl> <replies.jsonl> --saved               a Chinese aid, machine-translated
    python3 -I eval/bench/review.py translate-merge <out dir> <replies.jsonl>
    python3 -I eval/bench/review.py serve <out dir> [--port 8765]     then open http://127.0.0.1:8765/
    python3 -I eval/bench/review.py agree <out dir>                    agreement with the judge (Cohen's kappa)

`make` writes <out dir>/items.json and index.html: for each sampled meeting, every reference point (decision,
action, problem) with the board items the judge cited and the annotators' own evidence, and every board item
and summary point with the transcript lines the judge cited and the lines around them. The judge's verdict is
hidden until the person answers, so it does not lead them. With --supported N, only N board items the judge
called supported are kept (seeded), beside every one it did not and every summary point, so a short sheet still
checks the verdicts that matter; agreement is then reported per stratum. `serve` serves the page on this computer only and
writes each answer to <out dir>/review.json as it is given; reload and carry on at any time.
"""

import html
import http.server
import json
import sys
from pathlib import Path

PAGE = r"""<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Judge review</title>
<style>
:root{--bg:#fbfaf7;--fg:#1d1d1b;--mut:#6b6a66;--line:#e3e0d8;--card:#fff;--zh:#2b5d8a}
@media (prefers-color-scheme:dark){:root{--bg:#161614;--fg:#ecebe6;--mut:#a09e97;--line:#34332f;--card:#1f1e1b;--zh:#8ab8e0}}
body{background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,"PingFang SC","Noto Sans CJK SC","Microsoft YaHei",sans-serif;margin:0;padding:24px 16px}
main{max-width:860px;margin:auto}h1{font-size:20px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 8px}
.mut{color:var(--mut);font-size:13px}.card{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:14px 16px;margin:10px 0}
.q{font-weight:600}.ev{font-size:13px;color:var(--mut);margin:6px 0 0;white-space:pre-wrap;max-height:260px;overflow:auto;border-left:3px solid var(--line);padding-left:10px}
.zh{color:var(--zh)}.zh .tag{font-size:11px;color:var(--mut);display:block;margin-top:6px}.ev.zh{color:var(--zh);border-left-color:var(--zh)}
details{margin-top:8px;font-size:13px}summary{cursor:pointer;color:var(--mut)}details .ev{max-height:420px}
.row{display:flex;flex-wrap:wrap;gap:6px;margin-top:10px;align-items:center}button{font:inherit;font-size:13px;border:1px solid var(--line);background:transparent;color:var(--fg);border-radius:6px;padding:4px 10px;cursor:pointer}
button.on{background:var(--fg);color:var(--bg)}.gloss{font-size:12px;color:var(--mut);margin-top:4px}.judge{font-size:13px;margin-top:8px}.judge b{font-weight:600}
.bar{position:sticky;top:0;background:var(--bg);padding:8px 0;border-bottom:1px solid var(--line);z-index:1;display:flex;flex-wrap:wrap;gap:8px 16px;align-items:baseline}
.bar label{font-size:13px;cursor:pointer}
input[type=text]{font:inherit;font-size:13px;flex:1;min-width:160px;border:1px solid var(--line);background:transparent;color:var(--fg);border-radius:6px;padding:4px 8px}
</style>
<main><div class="bar"><h1>Judge review</h1><label><input type="checkbox" id="zh" checked> 中文</label><div class="mut" id="progress"></div></div><div id="list"></div></main>
<script>
const KINDS={recall:["covered","partial","missing"],support:["supported","partial","unsupported","structure"]};
const GLOSS={recall:"covered 完整覆盖 / partial 部分 / missing 没有",support:"supported 有依据 / partial 部分有依据 / unsupported 没依据 / structure 只是标题或分组"};
const ZHTAG="机器翻译，以英文原文为准";
let items=[],answers={},meetings={},zh=true;
try{zh=localStorage.getItem("zh")!=="0"}catch(e){}
const esc=s=>String(s??"").replace(/[&<>"]/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"}[c]));
async function load(){items=await (await fetch("items.json")).json();
try{meetings=await (await fetch("meetings.json")).json()}catch(e){meetings={}}
try{answers=await (await fetch("review.json",{cache:"no-store"})).json()}catch(e){answers={}}
const box=document.getElementById("zh");box.checked=zh;box.onchange=()=>{zh=box.checked;try{localStorage.setItem("zh",zh?"1":"0")}catch(e){}document.querySelectorAll(".zh").forEach(el=>el.hidden=!zh)};render()}
function save(){fetch("save",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(answers)}).catch(()=>{});progress()}
function progress(){const n=Object.values(answers).filter(a=>a.verdict).length;document.getElementById("progress").textContent=`${n} of ${items.length} answered · saved to review.json in this folder`}
function zhBlock(text,cls){return text?`<div class="${cls} zh" ${zh?"":"hidden"}>${esc(text)}<span class="tag">${ZHTAG}</span></div>`:""}
function boardPanel(it){const m=meetings[it.meeting];if(!m)return"";
const en=`BOARD\n${m.board}\n\nSUMMARY\n${m.summary||"(no summary)"}`;const zhText=m.zh_board?`白板\n${m.zh_board}\n\n纪要\n${m.zh_summary||"（没有纪要）"}`:"";
return `<details><summary>Whole board and summary for this meeting · 本场会议的整块白板与纪要</summary><div class="ev">${esc(en)}</div>${zhBlock(zhText,"ev")}</details>`}
function card(it){const a=answers[it.key]||{};const el=document.createElement("div");el.className="card";
el.innerHTML=`<div class="mut">${esc(it.kind==="recall"?"Is this point on the board or in the summary? · 这一点在白板或纪要里吗？":"Is this board item supported by what was said? · 这条内容有会上说的话作依据吗？")}</div>
<div class="q">${esc(it.text)}</div>${zhBlock(it.zh_text,"q")}
${it.context?`<div class="ev">${esc(it.context)}</div>`:""}${zhBlock(it.zh_context,"ev")}
${it.kind==="recall"?boardPanel(it):""}
<div class="row">${KINDS[it.kind].map(v=>`<button data-v="${v}" class="${a.verdict===v?"on":""}">${v}</button>`).join("")}
<input type="text" placeholder="note (optional)" value="${esc(a.note||"")}"></div><div class="gloss">${esc(GLOSS[it.kind])}</div>
<div class="judge" ${a.verdict?"":"hidden"}>Judge: <b>${esc(it.judge)}</b> — ${esc(it.why)}</div>`;
el.querySelectorAll("button").forEach(b=>b.onclick=()=>{answers[it.key]={...(answers[it.key]||{}),verdict:b.dataset.v};save();
el.querySelectorAll("button").forEach(x=>x.classList.toggle("on",x===b));el.querySelector(".judge").hidden=false});
el.querySelector("input").onchange=e=>{answers[it.key]={...(answers[it.key]||{}),note:e.target.value};save()};return el}
function render(){const list=document.getElementById("list");let last="";list.innerHTML="";
for(const it of items){if(it.group!==last){last=it.group;const h=document.createElement("h2");h.textContent=it.group;list.append(h)}list.append(card(it))}progress()}
load();
</script>"""


def make(judged_path: str, cases_path: str, out: str, meetings: list[str], supported: int | None = None) -> None:
    import random
    judged = json.loads(Path(judged_path).read_text())
    cases = {c["id"]: c for c in json.loads(Path(cases_path).read_text())}
    out_dir = Path(out)
    out_dir.mkdir(parents=True, exist_ok=True)
    items = []
    for mid in meetings:
        m = judged["meetings"][mid]
        turns = cases[mid]["turns"]
        nodes = {s["id"]: s for s in m["support"]}
        kind = "recall-board+summary" if "recall-board+summary" in m["recall"] else "recall-board"
        for v in m["recall"][kind]:
            cited = "\n".join(f"[{w}] {nodes[w]['label']}" for w in v["where"] if w in nodes)
            ev = "\n".join(f"{e['speaker']}: {e['text']}" for e in v["evidence"][:6])
            ctx = (f"Board items the judge cited:\n{cited}\n\n" if cited else "Board items the judge cited: none\n\n") + (f"What the annotators linked it to:\n{ev}" if ev else "")
            items.append({"key": f"{mid}/{v['id']}", "group": f"{mid} · reference points ({v['section']})", "kind": "recall", "stratum": "reference points",
                          "text": v["text"], "context": ctx.strip(), "judge": v["verdict"], "why": v["why"]})
        board_ok = [s for s in m["support"] if s["id"].startswith("n") and s["verdict"] == "supported"]
        keep_ok = set(id(s) for s in (board_ok if supported is None else random.Random(mid).sample(board_ok, min(supported, len(board_ok)))))
        for s in m["support"]:
            if s["id"].startswith("n") and s["verdict"] == "supported" and id(s) not in keep_ok:
                continue
            stratum = "summary" if s["id"].startswith("S") else ("board, judged supported" if s["verdict"] == "supported" else "board, judged otherwise")
            lines = sorted({int(l[1:]) for l in s["lines"] if l[1:].isdigit()})
            around = sorted({j for i in lines for j in range(max(1, i - 2), min(len(turns), i + 2) + 1)})
            ctx = "\n".join(f"[L{j}] {turns[j - 1].get('speaker') or '?'}: {turns[j - 1]['text']}" for j in around)
            items.append({"key": f"{mid}/{s['id']}", "group": f"{mid} · board items and summary points", "kind": "support", "stratum": stratum,
                          "text": s["label"] + (f"   (under: {s['under']})" if s["under"] else ""),
                          "context": ctx or "(the judge cited no lines)", "judge": s["verdict"], "why": s["why"]})
    (out_dir / "items.json").write_text(json.dumps(items, ensure_ascii=False, indent=0))
    (out_dir / "index.html").write_text(PAGE)
    print(f"{len(items)} items in {out_dir}; serve with: python3 -I eval/bench/review.py serve {out_dir}")


TRANSLATE = """Translate the user's text into Simplified Chinese. Translate only: do not judge, explain, shorten or add anything. Keep ids such as [n12], [L34], [S3], [g4], speaker letters (A, B, C, D) and line breaks exactly as they are. Reply with the translation only."""


def load_judge():
    import importlib.util

    spec = importlib.util.spec_from_file_location("bench_judge", Path(__file__).with_name("judge.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def boards(out: str, run_path: str) -> None:
    """meetings.json: each sampled meeting's whole board (outline with ids) and summary, for the recall cards;
    each item gets its meeting. items.json keeps its keys and every other field."""
    judge = load_judge()
    root = Path(out)
    items = json.loads((root / "items.json").read_text())
    run = {r["id"]: r for r in json.loads(Path(run_path).read_text())}
    for it in items:
        it["meeting"] = it["key"].split("/")[0]
    meetings = json.loads((root / "meetings.json").read_text()) if (root / "meetings.json").is_file() else {}
    for mid in sorted({it["meeting"] for it in items}):
        row = run[mid]
        summ = "\n".join(f"[{p['id']}] {p['label']}" for p in judge.summary_points(row.get("summary")))
        meetings.setdefault(mid, {}).update({"board": judge.outline(judge.board_items(row["graph"])), "summary": summ})
    (root / "items.json").write_text(json.dumps(items, ensure_ascii=False, indent=0))
    (root / "meetings.json").write_text(json.dumps(meetings, ensure_ascii=False, indent=1))
    (root / "index.html").write_text(PAGE)
    print(f"{len(meetings)} meetings' boards in {root / 'meetings.json'}")


def translate_requests(out: str, requests: str) -> None:
    root = Path(out)
    items = json.loads((root / "items.json").read_text())
    meetings = json.loads((root / "meetings.json").read_text())
    reqs = []
    ask = lambda rid, text: reqs.append({"id": rid, "max_tokens": 16000, "messages": [{"role": "system", "content": TRANSLATE}, {"role": "user", "content": text}]})
    for it in items:
        ask(f"item|{it['key']}|text", it["text"])
        if it.get("context"):
            ask(f"item|{it['key']}|context", it["context"])
    for mid, m in meetings.items():
        ask(f"meeting|{mid}|board", m["board"])
        if m.get("summary"):
            ask(f"meeting|{mid}|summary", m["summary"])
    with open(requests, "w") as f:
        for r in reqs:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"{len(reqs)} translation requests")


def translate_merge(out: str, replies: str) -> None:
    root = Path(out)
    items = json.loads((root / "items.json").read_text())
    meetings = json.loads((root / "meetings.json").read_text())
    got = {}
    for line in Path(replies).read_text().splitlines():
        r = json.loads(line)
        if "reply" in r:
            got[r["id"]] = r["reply"].strip()
    by_key = {it["key"]: it for it in items}
    missing = 0
    for rid in got:
        kind, key, field = rid.split("|")
        if kind == "item" and key in by_key:
            by_key[key][f"zh_{field}"] = got[rid]
        elif kind == "meeting" and key in meetings:
            meetings[key][f"zh_{field}"] = got[rid]
    # The sheet's own headings are put in Chinese by hand: the model read "judge" as 法官 and "board" as 董事会.
    headings = {"Board items the judge cited:": "评审模型引用的白板条目：", "Board items the judge cited: none": "评审模型引用的白板条目：无",
                "What the annotators linked it to:": "标注者关联的原话：", "(the judge cited no lines)": "（评审模型没有引用任何发言）"}
    for it in items:
        en, zh = (it.get("context") or "").split("\n"), (it.get("zh_context") or "").split("\n")
        if it.get("zh_context") and len(en) == len(zh):
            it["zh_context"] = "\n".join(headings.get(e, z) for e, z in zip(en, zh))
    for it in items:
        missing += ("zh_text" not in it) + (bool(it.get("context")) and "zh_context" not in it)
    (root / "items.json").write_text(json.dumps(items, ensure_ascii=False, indent=0))
    (root / "meetings.json").write_text(json.dumps(meetings, ensure_ascii=False, indent=1))
    print(f"{len(got)} translations merged; {missing} item fields still without one")


def serve(out: str, port: int) -> None:
    root = Path(out).resolve()

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=str(root), **k)

        def do_POST(self):
            if self.path != "/save":
                self.send_error(404)
                return
            body = self.rfile.read(int(self.headers.get("content-length", 0)))
            data = json.loads(body)
            tmp = root / "review.json.part"
            tmp.write_text(json.dumps(data, ensure_ascii=False, indent=1))
            tmp.replace(root / "review.json")
            self.send_response(204)
            self.end_headers()

    print(f"open http://127.0.0.1:{port}/ — answers go to {root / 'review.json'}")
    http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()


def kappa(pairs: list[tuple[str, str]]) -> float | None:
    if not pairs:
        return None
    labels = sorted({x for p in pairs for x in p})
    n = len(pairs)
    po = sum(a == b for a, b in pairs) / n
    pe = sum((sum(a == l for a, _ in pairs) / n) * (sum(b == l for _, b in pairs) / n) for l in labels)
    return (po - pe) / (1 - pe) if pe < 1 else 1.0


def agree(out: str) -> None:
    root = Path(out)
    items = {i["key"]: i for i in json.loads((root / "items.json").read_text())}
    answers = json.loads((root / "review.json").read_text())
    res = {}
    for stratum in sorted({i.get("stratum", "") for i in items.values()}):
        pairs = [(items[k]["judge"], a["verdict"]) for k, a in answers.items() if k in items and items[k].get("stratum") == stratum and a.get("verdict")]
        res[f"stratum: {stratum}"] = {"answered": len(pairs), "agreement": sum(a == b for a, b in pairs) / len(pairs) if pairs else None}
    for kind in ("recall", "support"):
        pairs = [(items[k]["judge"], a["verdict"]) for k, a in answers.items() if k in items and items[k]["kind"] == kind and a.get("verdict")]
        # Also as yes/no: covered or supported against everything else.
        yes = {"recall": "covered", "support": "supported"}[kind]
        binary = [(a == yes, b == yes) for a, b in pairs]
        res[kind] = {"answered": len(pairs), "of": sum(1 for i in items.values() if i["kind"] == kind),
                     "agreement": sum(a == b for a, b in pairs) / len(pairs) if pairs else None, "kappa": kappa(pairs),
                     "kappa_binary": kappa([(str(a), str(b)) for a, b in binary])}
    (root / "agreement.json").write_text(json.dumps(res, indent=1))
    print(json.dumps(res, indent=1))


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[:1] == ["make"] and len(a) >= 5:
        n = int(a[a.index("--supported") + 1]) if "--supported" in a else None
        rest = [x for i, x in enumerate(a) if x != "--supported" and (i == 0 or a[i - 1] != "--supported")]
        make(rest[1], rest[2], rest[3], rest[4:], n)
    elif a[:1] == ["boards"] and len(a) == 3:
        boards(a[1], a[2])
    elif a[:1] == ["translate-requests"] and len(a) == 3:
        translate_requests(a[1], a[2])
    elif a[:1] == ["translate-merge"] and len(a) == 3:
        translate_merge(a[1], a[2])
    elif a[:1] == ["serve"] and len(a) >= 2:
        serve(a[1], int(a[a.index("--port") + 1]) if "--port" in a else 8765)
    elif a[:1] == ["agree"] and len(a) == 2:
        agree(a[1])
    else:
        sys.exit(__doc__)
