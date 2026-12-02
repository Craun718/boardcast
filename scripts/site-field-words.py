#!/usr/bin/env python3
"""Writes crates/site/src/field-words.bin: the words the home page's stroke field writes, laid out in stroke
order from the app's own handwriting data, so the page carries a few kilobytes rather than the whole sets.

  python3 scripts/site-field-words.py [assets/hanzi]

Latin, with its accents, comes from assets/glyphs/handwritten.json (Excalifont centerlines), kana from
assets/glyphs/kana.json (KanjiVG), Hangul from assets/glyphs/hangul.json.gz (Xiaolai), and kanji and hanzi from
the folder `alcyo-tools fetch glyphs` writes (hanzi-writer-data). Each word is a language the app hears: English,
Chinese, Japanese and Korean by its own models, and German, French, Spanish and Italian by Apple's recognizer,
which follows the Mac's or iPad's language in Automatic."""
import gzip, json, math, pathlib, struct, sys

REPO = pathlib.Path(__file__).resolve().parent.parent
HANZI = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else REPO / 'assets/hanzi'
OUT = REPO / 'crates/site/src/field-words.bin'

# (language, word). The field picks Latin about 45% of the time, Japanese and Korean 20% each, Chinese 15%.
WORDS = {
    0: ['plan', 'launch', 'notes', 'budget', 'Termin', 'Lösung', 'Prüfung', 'Größe', 'réunion', 'décision', 'équipe',
        'idée', 'reunión', 'mañana', 'año', 'riunione', 'più', 'perché'],
    1: ['会議', '予定', '確認', '資料', 'まとめ', 'メモ', 'タスク', 'けってい'],
    2: ['회의', '결정', '일정', '계획', '확인', '메모'],
    3: ['会议', '计划', '决定', '讨论'],
}

latin = json.load(open(REPO / 'assets/glyphs/handwritten.json'))
kana = json.load(open(REPO / 'assets/glyphs/kana.json'))
hangul = json.load(gzip.open(REPO / 'assets/glyphs/hangul.json.gz'))


def thin(stroke, gap=0.025):
    """Keep points at least `gap` apart, and the last one, so a stroke keeps its shape in fewer points."""
    out = [stroke[0]]
    for p in stroke[1:-1]:
        if math.dist(p, out[-1]) >= gap:
            out.append(p)
    out.append(stroke[-1])
    return out


def from_hanzi_space(strokes):
    # hanzi-writer-data and the Hangul set: 1024 to the em, y up from a baseline 124 below.
    return [[(x / 1024 * 1.08 - 0.03, (900 - y) / 1024 * 1.08 - 0.02) for x, y in s] for s in strokes]


def glyph(ch):
    """Strokes in em units, y down with the baseline at 0.88, and the advance."""
    if ch in latin:
        g = latin[ch]
        return g['strokes'], g['advance']
    if ch in kana:
        return kana[ch]['strokes'], 1.0
    if ch in hangul:
        return from_hanzi_space(hangul[ch]), 1.0
    p = HANZI / f'{ch}.json'
    if p.exists():
        return from_hanzi_space(json.load(open(p))), 1.0
    sys.exit(f'no strokes for {ch!r}')


out = bytearray()
count = 0
for lang, words in WORDS.items():
    for w in words:
        strokes, x = [], 0.0
        for ch in w:
            s, adv = glyph(ch)
            strokes += [[(x + px, py) for px, py in thin(st)] for st in s if len(st) > 1]
            x += adv
        out += struct.pack('<BHH', lang, round(x * 1000), len(strokes))
        for st in strokes:
            out += struct.pack('<B', min(len(st), 255))
            for px, py in st[:255]:
                out += struct.pack('<hh', round(px * 1000), round(py * 1000))
        count += 1
OUT.write_bytes(bytes([count]) + out)
print(f'{count} words, {OUT.stat().st_size} bytes in {OUT.relative_to(REPO)}')
