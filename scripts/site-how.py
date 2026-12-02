#!/usr/bin/env python3
"""Writes the home page's two "How it works" figures from one table of facts (scripts/site_how/):

  Relay (relay.py): one sentence travels a red line through six stops, with three helpers as branch lines.
  Score (score.py): the same sentence against the clock, a row per stage under the transcript and the board.

Outputs, all generated, none edited by hand:
  crates/site-gen/pages/figs/how-relay.html, how-score.html, how-sprite.html   the markup site-gen inlines
  landing/how.js                                                                   the figures' small script
  landing/site.css, between /* how:begin */ and /* how:end */                     their CSS, scoped to each figure

JS only moves the time (--t) and the pointer state; CSS draws every state from it. Without JS every detail is in
place; under reduced motion (or ?t=, which the page marks as .still) each figure shows its finished state.
Every number is from promo/research/pipeline-figure/FACTS.md."""
import pathlib, re, sys, tempfile

REPO = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO / 'scripts/site_how'))
import relay, score  # noqa: E402

FIGS = REPO / 'crates/site-gen/pages/figs'
tmp = pathlib.Path(tempfile.mkdtemp())
relay.HERE = score.HERE = tmp
relay.build_a()
score.build_b()


# Class names the site already uses for something else take a prefix inside the figures.
TAKEN = ['say', 'more', 'stats', 'tk', 'tx', 'res', 'who', 'rec']


def classes(html):
    def one(m):
        return 'class="' + ' '.join(f'h-{c}' if c in TAKEN else c for c in m.group(1).split()) + '"'
    return re.sub(r'class="([^"]*)"', one, html)


def selectors(text):
    return re.sub(r'\.(' + '|'.join(TAKEN) + r')(?![\w-])', r'.h-\1', text)


def figure(path):
    html = (tmp / path).read_text()
    return classes(re.search(r'<figure .*?</figure>', html, re.S).group(0))


# Their keyframes take a prefix, so they never meet the site's own.
KEYS = ['flow', 'halo', 'swap', 'talk']


def keyframes(css):
    for k in KEYS:
        css = re.sub(rf'\b{k}\b(?=[ ;,}}]|\s*\{{)', f'how-{k}', css)
    return css


def scope(css, root):
    """Prefix every selector with the figure's class, so nothing leaks into the rest of the site."""
    css = re.sub(r'/\*.*?\*/', '', css, flags=re.S)
    out, i = [], 0
    while i < len(css):
        brace = css.find('{', i)
        if brace < 0:
            out.append(css[i:])
            break
        head = css[i:brace].strip()
        if head.startswith('@media') or head.startswith('@supports'):
            depth, j = 1, brace + 1
            while depth:
                depth += {'{': 1, '}': -1}.get(css[j], 0)
                j += 1
            out.append(f'{head} {{\n{scope(css[brace + 1:j - 1], root)}}}\n')
            i = j
            continue
        end = css.find('}', brace)
        body = css[brace + 1:end]
        if head.startswith('@keyframes') or head.startswith('@property'):
            depth, j = 1, brace + 1
            while depth:
                depth += {'{': 1, '}': -1}.get(css[j], 0)
                j += 1
            out.append(f'{head} {css[brace:j]}\n')
            i = j
            continue
        sels = []
        for sel in head.split(','):
            sel = sel.strip()
            if sel.startswith(root):
                sels.append(sel)
            elif sel.startswith('.js '):
                rest = sel[4:]
                sels.append(f'.js {rest}' if rest.startswith(root) else f'.js {root} {rest}')
            else:
                sels.append(f'{root} {sel}')
        out.append(f'{", ".join(sels)} {{{body}}}\n')
        i = end + 1
    return ''.join(out)


css = '/* how:begin: written by scripts/site-how.py, do not edit */\n' + \
      keyframes(selectors(re.sub(r'\bh4\b', 'h3', scope(relay.A_CSS, '.relay')) + scope(score.B_CSS, '.score'))) + '/* how:end */'
site = REPO / 'landing/site.css'
text = site.read_text()
if '/* how:begin' in text:
    text = re.sub(r'/\* how:begin.*?/\* how:end \*/', lambda _: css, text, flags=re.S)
else:
    text = text.replace('/* The board\'s ink and the transcript badges */', css + '\n\n/* The board\'s ink and the transcript badges */', 1)
site.write_text(text)

# The page marks itself .still for ?t= screenshots: treat it as reduced motion, and keep each loop asleep while
# its figure is off screen.
STILL = "{ matches: matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.classList.contains('still') }"
js = []
for src, sel in ((relay.A_JS, '[data-relay]'), (score.B_JS, '[data-score]')):
    src = src.replace("const still = matchMedia('(prefers-reduced-motion: reduce)');", f'const still = {STILL};')
    src = src.replace(f"const fig = document.querySelector('{sel}');", f"const fig = document.querySelector('{sel}'); if (!fig) return;")
    src = re.sub(r"\n  window\.(relay|score) = .*\n", '\n', src)
    src = src.replace('    requestAnimationFrame(frame);\n  }', '    if (seen) requestAnimationFrame(frame); else last = 0;\n  }')
    src = src.replace('new IntersectionObserver(es => { seen = es[0].isIntersecting; }',
                      'new IntersectionObserver(es => { const was = seen; seen = es[0].isIntersecting; if (seen && !was) requestAnimationFrame(n => { last = n; frame(n); }); }')
    js.append(selectors(src.strip()))
(REPO / 'landing/how.js').write_text('/* The "How it works" figures; written by scripts/site-how.py. */\n' + '\n'.join(js) + '\n')

# Relay follows the section's h2, so its details are h3; Score's follow its own h3.
(FIGS / 'how-relay.html').write_text(re.sub(r'(</?)h4\b', r'\1h3', figure('a.html')) + '\n')
(FIGS / 'how-score.html').write_text(figure('b.html') + '\n')
(FIGS / 'how-sprite.html').write_text(relay.sprite(['mic', 'cut', 'users', 'text', 'card', 'board', 'captions', 'pause', 'play']) + '\n')
print('how figures written')
