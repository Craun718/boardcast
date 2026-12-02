#!/usr/bin/env python3
"""Writes the home page's figures as inline-SVG fragments into crates/site-gen/pages/figs/*.svg.html.

Every figure is plain SVG with classes; the page's CSS colours and animates it, and site-gen inlines them
into the page at build time. Numbers are the measured ones (eval/asr and the board model evaluation)."""
import json
import pathlib

REPO = pathlib.Path(__file__).resolve().parent.parent
OUT = REPO / 'crates/site-gen/pages/figs'
FONT = json.load(open(REPO / 'crates/site/src/excalifont.json'))


def esc(s):
    return s.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')


def t(x, y, s, cls, anchor='start'):
    a = '' if anchor == 'start' else f' text-anchor="{anchor}"'
    return f'<text x="{x:g}" y="{y:g}" class="{cls}"{a}>{esc(s)}</text>'


def tl(x, y, lines, cls, lh, anchor='start'):
    return ''.join(t(x, y + i * lh, s, cls, anchor) for i, s in enumerate(lines))


def hand(word, x, y, size, cls='hw'):
    """Excalifont centerlines as one path; (x, y) is the baseline start."""
    d, cx = [], x
    for ch in word:
        g = FONT.get(ch, FONT[' '])
        for st in g['strokes']:
            if len(st) > 1:
                d.append('M' + ' L'.join(f'{cx + px * size:.1f} {y + (py - 0.88) * size:.1f}' for px, py in st))
        cx += g['advance'] * size
    return f'<path class="{cls}" d="{" ".join(d)}"/>', cx - x


def wave(x, y, w, amp, n=26, seed=3, cls='mini'):
    pts = []
    for i in range(n + 1):
        u = i / n
        env = 0.35 + 0.65 * abs(((i * 7 + seed) % 11) / 10 - 0.5) * 2
        pts.append(f'{x + u * w:.1f} {y + (amp * env if i % 2 else -amp * env):.1f}')
    return f'<path class="{cls}" d="M{" L".join(pts)}"/>'


# ———————————————————————— Figure: how it works, wide ————————————————————————
def arch_wide():
    W, H, Y = 1120, 530, 236
    S = [f'<svg class="fig-arch wide" viewBox="0 0 {W} {H}" role="img" aria-label="How Alcyo works: audio is cut into sentences, recognised and given a speaker, and each finished line becomes board commands and then handwriting, all on your device.">']
    S.append('<defs><marker id="aw-h" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path d="M1 1 9 5 1 9" class="ah"/></marker></defs>')
    # device boundary and its one line
    S.append(f'<rect class="dev" x="6" y="6" width="{W - 12}" height="{H - 12}" rx="20"/>')
    # bands
    bands = [(22, 318, '1', 'Hear', 'audio → sentences'), (330, 732, '2', 'Understand', 'sentences → named lines'), (744, 1098, '3', 'Draw', 'lines → strokes')]
    for x0, x1, n, name, sub in bands:
        S.append(f'<rect class="band" x="{x0}" y="22" width="{x1 - x0}" height="{H - 92}" rx="14"/>')
        S.append(t(x0 + 22, 56, n, 'bn') + t(x0 + 44, 56, name, 'bt') + t(x0 + 22, 78, sub, 'bs'))
    # the data path
    S.append(f'<path id="aw-path" class="flow" d="M70 {Y} H1062"/>')
    S.append(f'<path class="flow-cap" d="M1062 {Y - 7} v14"/>')
    st = []  # stations: x, name, sub lines, models
    st.append((92, 'Microphone', ['16 kHz, or the', 'computer’s audio'], []))
    st.append((234, 'Sentences', ['cut at a', '0.45 s pause'], ['Silero VAD']))
    st.append((410, 'Words', ['language found,', 'then read again'], ['SenseVoice', 'Parakeet · Reazon']))
    st.append((548, 'Speakers', ['8 slots, every', '80 ms'], ['Sortformer', 'CAM++']))
    st.append((672, 'A line', ['0.72 s after', 'the speech ends'], []))
    st.append((808, 'Board model', ['answers with', 'board commands'], ['Qwen3-4B · llama.cpp']))
    st.append((938, 'Strokes', ['laid out, then', 'written in order'], []))
    st.append((1050, 'Board', ['replay · export', '· live share'], []))
    for i, (x, name, sub, models) in enumerate(st):
        S.append(f'<g class="st" style="--i:{i}"><circle class="node" cx="{x}" cy="{Y}" r="7"/>')
        S.append(t(x, Y + 34, name, 'sn', 'middle') + tl(x, Y + 54, sub, 'ss', 17, 'middle'))
        S.append(''.join(t(x, Y + 104 + k * 16, '◆ ' + m, 'sm', 'middle') for k, m in enumerate(models)))
        S.append('</g>')
    # mini illustrations, all in a 104 × 64 box centred over each station, one stroke width
    my = 112
    S.append(wave(44, my + 32, 96, 22))
    S.append(f'<g>{wave(186, my + 32, 42, 18, 12, 5)}{wave(240, my + 32, 42, 18, 12, 9)}<path class="cut" d="M234 {my + 4}v56"/></g>')
    S.append(''.join(f'<path class="bar" d="M362 {my + 14 + k * 16}h{w}"/>' for k, w in enumerate([92, 70, 84])) + f'<path class="bar draft" d="M362 {my + 62}h56"/>')
    for k, segs in enumerate([[(0, 38), (62, 100)], [(38, 62)], [(80, 92)]]):
        y = my + 18 + k * 16
        S.append(f'<path class="lane" d="M496 {y}h104"/>' + ''.join(f'<path class="seg s{k}" d="M{496 + a} {y}h{b - a}"/>' for a, b in segs))
    S.append(f'<circle class="who" cx="626" cy="{my + 32}" r="7"/>{t(626, my + 36, "B", "whot", "middle")}{t(640, my + 37, "Beta, Nov 20", "lt")}')
    S.append(t(756, my + 22, 'T 「Launch plan」', 'code') + t(756, my + 42, 'E Beta -> Launch', 'code') + t(756, my + 62, 'M Launch 圈出', 'code'))
    p, w = hand('Beta', 906, my + 44, 30)
    S.append(p + f'<path class="hw box" d="M896 {my + 10} h{w + 20} v44 h{-(w + 20)} z"/>')
    S.append(f'<g class="mb"><rect x="1004" y="{my + 12}" width="34" height="22"/><rect x="1060" y="{my + 12}" width="34" height="22"/><path d="M1040 {my + 23}h16"/><path d="M1052 {my + 19}l4 4-4 4"/>'
             f'<ellipse class="red" cx="1077" cy="{my + 23}" rx="26" ry="18"/><path d="M1006 {my + 50}h6v6h-6zM1018 {my + 53}h40M1006 {my + 62}h6v6h-6zM1018 {my + 65}h28"/></g>')
    # live drafts: a quiet side path under the line
    S.append(f'<path class="side" d="M234 {Y + 116} C234 {Y + 160}, 300 {Y + 164}, 450 {Y + 164} S672 {Y + 160}, 672 {Y + 84}" marker-end="url(#aw-h)"/>')
    S.append(t(452, Y + 184, 'a grey draft shows while someone is still speaking', 'note', 'middle'))
    # your pen joins in the Draw band
    px, py = 874, Y + 196
    S.append(f'<g class="pen"><path d="M{px - 8} {py + 8}l12-12 6 6-12 12h-6z"/><path d="M{px + 1} {py - 1}l6 6"/></g>')
    S.append(t(px + 22, py + 6, 'Your pen and lasso', 'sn2'))
    S.append(f'<path class="side" d="M{px - 8} {py - 16} C{px - 30} {py - 40}, 812 {Y + 150}, 808 {Y + 126}" marker-end="url(#aw-h)"/>')
    S.append(f'<path class="side" d="M{px + 14} {py - 16} C{px + 34} {py - 40}, 936 {Y + 150}, 938 {Y + 100}" marker-end="url(#aw-h)"/>')
    S.append(t(px - 92, py - 34, 'circle, then say it', 'note', 'end') + t(px + 64, py - 34, 'ink stays put', 'note'))
    # the boundary's sentence
    S.append(t(W - 28, H - 24, 'Everything runs on your device. Audio never leaves it; a remote model is optional and gets text only.', 'dn', 'end'))
    # one sentence travelling along the path
    S.append('<circle class="pulse" r="6"/>')
    S.append('</svg>')
    return ''.join(S)


# ———————————————————————— Figure: how it works, phone ————————————————————————
def arch_tall():
    W, X = 360, 40
    rows = [
        ('1', 'Hear', 'audio → sentences', [('Microphone', '16 kHz, or the computer’s audio', ''), ('Sentences', 'cut at a 0.45 s pause', 'Silero VAD')]),
        ('2', 'Understand', 'sentences → named lines', [('Words', 'language found, then read again', 'SenseVoice · Parakeet · Reazon'), ('Speakers', '8 slots, every 80 ms', 'Sortformer · CAM++'), ('A line', '0.72 s after the speech ends', '')]),
        ('3', 'Draw', 'lines → strokes', [('Board model', 'answers with board commands', 'Qwen3-4B · llama.cpp'), ('Strokes', 'laid out, then written in order', ''), ('Board', 'replay · export · live share', '')]),
    ]
    y = 20
    S, nodes, B = [], [], []
    for n, name, sub, items in rows:
        h = 76 + len(items) * 86
        B.append(f'<rect class="band" x="8" y="{y}" width="{W - 16}" height="{h}" rx="14"/>')
        S.append(t(64, y + 32, n, 'bn') + t(84, y + 32, name, 'bt') + t(64, y + 54, sub, 'bs'))
        yy = y + 96
        for nm, sb, md in items:
            nodes.append(yy)
            S.append(f'<g class="st" style="--i:{len(nodes) - 1}"><circle class="node" cx="{X}" cy="{yy}" r="7"/>{t(X + 24, yy + 5, nm, "sn")}{t(X + 24, yy + 26, sb, "ss")}{t(X + 24, yy + 46, "◆ " + md, "sm") if md else ""}</g>')
            yy += 86
        y += h + 14
    H = y + 40
    head = [f'<svg class="fig-arch tall" viewBox="0 0 {W} {H}" role="img" aria-label="How Alcyo works, from the microphone to the board, all on your device.">',
            f'<rect class="dev" x="2" y="2" width="{W - 4}" height="{H - 4}" rx="18"/>'] + B + [
            f'<path id="at-path" class="flow" d="M{X} {nodes[0]} V{nodes[-1]}"/>']
    S.append(t(20, H - 18, 'Everything runs on your device. Audio never leaves it.', 'dn'))
    S.append('<circle class="pulse" r="6"/></svg>')
    return ''.join(head + S)


# ———————————————————————— Figure: one sentence through time ————————————————————————
def timing(W=1120, phone=False):
    x0, x1, T = (150, W - 60, 5.0) if not phone else (14, W - 24, 4.6)
    x = lambda s: x0 + (x1 - x0) * s / T
    rows = ['Speech', 'Draft', 'Cut', 'Line', 'Speaker', 'Board']
    gap = 50 if not phone else 62
    top = 40
    H = top + gap * len(rows) + 54
    S = [f'<svg class="fig-time{" tall" if phone else " wide"}" viewBox="0 0 {W} {H}" role="img" aria-label="One sentence through time: a draft after about 1.1 s, a cut 0.45 s after the speech, the finished line with its speaker about 0.72 s after the speech, then the board.">']
    S.append('<defs><pattern id="tm-h' + ('p' if phone else '') + '" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><path d="M0 0v6" class="hatch"/></pattern></defs>')
    hid = 'tm-h' + ('p' if phone else '')
    ys = {r: top + i * gap + (18 if phone else 0) for i, r in enumerate(rows)}
    for r, y in ys.items():
        S.append(f'<path class="grid" d="M{x0} {y}H{x1}"/>')
        S.append(t(x0 - 18, y + 5, r, 'rl', 'end') if not phone else t(x0, y - 12, r, 'rl'))
    for s in range(0, int(T) + 1):
        S.append(f'<path class="tick" d="M{x(s):.1f} {top - 14}V{H - 40}"/>' + t(x(s), H - 20, f'{s} s', 'ax', 'middle'))
    end = 3.0
    yS = ys['Speech']
    S.append(f'<path class="speech" d="M{x(0)} {yS}H{x(end):.1f}"/>')
    S.append(t(x(0), yS - 14, '“Beta goes out on November 20.”', 'quote') if not phone else '')
    yD = ys['Draft']
    d0 = 1.1
    k = d0
    while k <= end:
        S.append(f'<circle class="dd" cx="{x(k):.1f}" cy="{yD}" r="4.5"/>')
        k += 0.35
    S.append(t(x(d0) + 8, yD - 12, 'first draft ≈ 1.1 s', 'an'))
    yC = ys['Cut']
    S.append(f'<rect class="pause" x="{x(end):.1f}" y="{yC - 7}" width="{x(end + 0.45) - x(end):.1f}" height="14" fill="url(#{hid})"/><path class="cutm" d="M{x(end + 0.45):.1f} {yC - 14}v28"/>')
    S.append(t(x(end + 0.45) + 10, yC + 5, '0.45 s pause', 'an') if not phone else t(x(end) - 8, yC + 5, '0.45 s pause', 'an', 'end'))
    yL = ys['Line']
    S.append(f'<path class="span" d="M{x(end):.1f} {yL}H{x(end + 0.72) - 9:.1f}"/><circle class="fin" cx="{x(end + 0.72):.1f}" cy="{yL}" r="7"/>')
    S.append(t(x(end + 0.72) + 14, yL + 5, '0.72 s', 'big') if not phone else t(x(end + 0.72) - 14, yL - 12, '0.72 s', 'big', 'end'))
    yK = ys['Speaker']
    S.append(f'<circle class="whoc" cx="{x(end + 0.72):.1f}" cy="{yK}" r="11"/>{t(x(end + 0.72), yK + 5, "B", "whot2", "middle")}')
    S.append(t(x(end + 0.72) + 18, yK + 5, 'same moment', 'an') if not phone else t(x(end + 0.72) - 18, yK + 5, 'same moment', 'an', 'end'))
    yB = ys['Board']
    S.append(f'<rect class="boardbar" x="{x(end + 0.72):.1f}" y="{yB - 7}" width="{x(min(T, 4.9)) - x(end + 0.72):.1f}" height="14" fill="url(#{hid})"/>')
    S.append(t(x(end + 0.72) + 8, yB + 26, 'then the board; its time depends on the machine', 'an') if not phone else t(x(end + 0.72) - 4, yB + 28, 'then the board', 'an', 'end'))
    S.append(f'<path class="playhead" d="M{x(0)} {top - 14}V{H - 40}"/>')
    S.append('</svg>')
    return ''.join(S)


# ———————————————————————— small result charts for the cards ————————————————————————
def chart_delay():
    x = lambda s: 16 + s * 230
    S = ['<svg class="chart" viewBox="0 0 320 150" role="img" aria-label="On the AMI meeting, a line arrives 0.72 s after its sentence on average, 1.03 s for nine in ten; without speaker splitting it was 0.31 s and 0.52 s.">']
    for i, (n, a, b) in enumerate([('mean', 0.31, 0.72), ('9 in 10', 0.52, 1.03)]):
        y = 30 + i * 60
        S.append(t(16, y - 8, n, 'cl'))
        S.append(f'<path class="c-mute" d="M{x(0)} {y + 6}H{x(a):.1f}"/>{t(x(a) + 6, y + 10, f"{a:.2f}", "cv2")}')
        S.append(f'<path class="c-acc" d="M{x(0)} {y + 22}H{x(b):.1f}"/>{t(x(b) + 6, y + 26, f"{b:.2f} s", "cv")}')
    S.append('</svg>')
    return ''.join(S)


def chart_people():
    S = ['<svg class="chart" viewBox="0 0 320 150" role="img" aria-label="On the AMI meeting, heard whole, six speakers were found for four people; split where the speaker changes, the right four.">']
    def person(cx, cy, cls):
        return f'<g class="p {cls}"><circle cx="{cx}" cy="{cy}" r="6.5"/><path d="M{cx - 10} {cy + 23}c0-8 4-13 10-13s10 5 10 13"/></g>'
    S.append(t(16, 22, 'heard whole', 'cl'))
    for i in range(6):
        S.append(person(28 + i * 30, 44, 'ghost' if i >= 4 else 'mute'))
    S.append(t(214, 62, '6', 'cv2'))
    S.append(t(16, 100, 'split by speaker', 'cl'))
    for i in range(4):
        S.append(person(28 + i * 30, 122, 'on'))
    S.append(t(154, 140, '4 of 4', 'cv'))
    S.append('</svg>')
    return ''.join(S)


def chart_words():
    x = lambda v: 16 + v * 8
    S = ['<svg class="chart" viewBox="0 0 320 150" role="img" aria-label="English word error 13.79% with Parakeet against 18.49% with SenseVoice alone; Japanese character error 5.02% with ReazonSpeech against 9.14%.">']
    for i, (n, a, b, an, bn) in enumerate([('English, word error', 18.49, 13.79, 'SenseVoice', 'Parakeet'), ('Japanese, character error', 9.14, 5.02, 'SenseVoice', 'ReazonSpeech')]):
        y = 30 + i * 62
        S.append(t(16, y - 8, n, 'cl'))
        S.append(f'<path class="c-mute" d="M{x(0)} {y + 6}H{x(a):.1f}"/>{t(x(a) + 6, y + 10, f"{a}%", "cv2")}')
        S.append(f'<path class="c-acc" d="M{x(0)} {y + 22}H{x(b):.1f}"/>{t(x(b) + 6, y + 26, f"{b}% {bn}", "cv")}')
    S.append('</svg>')
    return ''.join(S)


def chart_board():
    y = lambda v: 128 - v * 100
    S = ['<svg class="chart" viewBox="0 0 320 150" role="img" aria-label="Board item F1: Qwen3-4B 0.735 against 0.609 for Qwen3.5-4B on the dev set, 0.46 against 0.17 on a real meeting.">']
    for i, (n, a, b) in enumerate([('dev set', 0.735, 0.609), ('a real meeting', 0.46, 0.17)]):
        x0 = 28 + i * 150
        S.append(f'<rect class="c-accf" x="{x0}" y="{y(a):.1f}" width="44" height="{128 - y(a):.1f}" rx="3"/>{t(x0 + 22, y(a) - 6, f"{a:g}", "cv", "middle")}')
        S.append(f'<rect class="c-mutef" x="{x0 + 52}" y="{y(b):.1f}" width="44" height="{128 - y(b):.1f}" rx="3"/>{t(x0 + 74, y(b) - 6, f"{b:g}", "cv2", "middle")}')
        S.append(t(x0 + 48, 146, n, 'cl', 'middle'))
    S.append('<path class="base" d="M16 128H304"/></svg>')
    return ''.join(S)


# ———————————————————————— where data can go ————————————————————————
def privacy():
    cols = [('This device', 'processed and kept'), ('Your network', 'only while you share'), ('A remote model', 'only if you set one up'), ('Alcyo’s servers', 'no meeting data')]
    rows = [('Audio', 'knnn'), ('Transcript lines', 'kssn'), ('Speaker names', 'kssn'), ('Board', 'kssn'), ('Voiceprints', 'knnn'), ('Model files', 'knnd')]
    W, cx = 900, lambda i: 300 + i * 170
    S = [f'<svg class="fig-priv" viewBox="0 0 {W} 400" role="img" aria-label="Where each kind of data can go: audio and voiceprints stay on the device; lines, speaker names and the board leave only while you share on your network or if you set up a remote model; Alcyo’s servers only send model files.">']
    for i, (c, s) in enumerate(cols):
        S.append(t(cx(i), 26, c, 'ch', 'middle') + t(cx(i), 46, s, 'cs', 'middle'))
    for r, (n, v) in enumerate(rows):
        y = 92 + r * 48
        S.append(f'<path class="grid" d="M0 {y + 24}H{W}"/>' + t(0, y + 6, n, 'rn'))
        for i, k in enumerate(v):
            X = cx(i)
            if k == 'k':
                S.append(f'<circle class="m-k" cx="{X}" cy="{y}" r="9"/>')
            elif k == 's':
                S.append(f'<circle class="m-s" cx="{X}" cy="{y}" r="9"/><path class="m-sh" d="M{X} {y - 9}a9 9 0 0 1 0 18z"/>')
            elif k == 'd':
                S.append(f'<path class="m-d" d="M{X} {y - 10}v17M{X - 6} {y + 1}l6 7 6-7"/>')
            else:
                S.append(f'<path class="m-n" d="M{X - 9} {y}h18"/>')
    ly = 386
    S.append(f'<circle class="m-k" cx="8" cy="{ly - 4}" r="6"/>{t(22, ly, "yes", "cs")}'
             f'<circle class="m-s" cx="80" cy="{ly - 4}" r="6"/><path class="m-sh" d="M80 {ly - 10}a6 6 0 0 1 0 12z"/>{t(94, ly, "only when you turn it on", "cs")}'
             f'<path class="m-n" d="M290 {ly - 4}h14"/>{t(312, ly, "never", "cs")}<path class="m-d" d="M384 {ly - 12}v11M380 {ly - 5}l4 5 4-5"/>{t(396, ly, "download only", "cs")}')
    S.append('</svg>')
    return ''.join(S)


for name, svg in [('arch-wide', arch_wide()), ('arch-tall', arch_tall()), ('time-wide', timing()), ('time-tall', timing(360, True)),
                  ('c-delay', chart_delay()), ('c-people', chart_people()), ('c-words', chart_words()), ('c-board', chart_board()), ('privacy', privacy())]:
    (OUT / f'{name}.svg.html').write_text(svg + '\n')
print('figures written to', OUT)
