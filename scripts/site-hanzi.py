#!/usr/bin/env python3
"""Writes crates/site/src/hanzi.json: the Chinese and Japanese characters the website's boards write, as
centerlines from the app's own handwriting data, so the page carries a few kilobytes rather than the whole sets.

  python3 scripts/site-hanzi.py [assets/hanzi]

The characters are every Han character and kana in the string literals of crates/site/src/scenes.rs, and in the
text marks (`Text { .. s: ".." }`) of board.rs, whose other strings are the transcript, shown as HTML.
Hanzi come from the folder `alcyo-tools fetch glyphs` writes (hanzi-writer-data, under the Arphic Public License),
else from assets/glyphs/kanji.json.gz (KanjiVG); kana from assets/glyphs/kana.json (KanjiVG). Every glyph is stored
in hanzi-writer-data's space, 1024 to the em with y up, which scenes.rs sets on the pen's baseline."""
import gzip, json, pathlib, re, sys

REPO = pathlib.Path(__file__).resolve().parent.parent
HANZI = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else REPO / 'assets/hanzi'
SOURCES = [(REPO / 'crates/site/src/scenes.rs', r'"((?:[^"\\]|\\.)*)"'), (REPO / 'crates/site/src/board.rs', r'Text \{[^}]*\bs: "([^"]*)"')]
OUT = REPO / 'crates/site/src/hanzi.json'

kana = json.load(open(REPO / 'assets/glyphs/kana.json'))
kanji = json.load(gzip.open(REPO / 'assets/glyphs/kanji.json.gz'))

wanted = set()
for src, pattern in SOURCES:
    for lit in re.findall(pattern, src.read_text()):
        wanted |= {c for c in lit if '぀' <= c <= 'ヿ' or '㐀' <= c <= '鿿'}


def from_kana(strokes):
    # kana.json: em units, y down, the baseline at 0.88; the inverse of what scenes.rs does with hanzi space.
    return [[[round((x + 0.03) / 1.08 * 1024), round(900 - (y + 0.06) / 1.08 * 1024)] for x, y in s] for s in strokes]


table, missing = {}, []
for ch in sorted(wanted):
    p = HANZI / f'{ch}.json'
    if p.exists():
        table[ch] = json.load(open(p))
    elif ch in kana:
        table[ch] = from_kana(kana[ch]['strokes'])
    elif ch in kanji:
        table[ch] = [[[round(x), round(y)] for x, y in s] for s in kanji[ch]]
    else:
        missing.append(ch)
if missing:
    sys.exit(f'no strokes for {"".join(missing)}')
OUT.write_text(json.dumps(table, ensure_ascii=False, separators=(',', ':')) + '\n')
print(f'{OUT.relative_to(REPO)}: {len(table)} characters, {OUT.stat().st_size} bytes')
