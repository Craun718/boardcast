#!/usr/bin/env python3
"""Writes the Chinese pages' headline fonts: landing/fonts/zh-song-subset.woff2 (the headline, in Song) and
zh-kai-subset.woff2 (its red second line, in Kai), holding only the characters the headlines (and red
italic lines) of crates/site-gen/pages/zh/ use, and crates/site-gen/zh-fonts.txt, which lists them for site-gen's test.

  python3 scripts/site-zh-fonts.py <NotoSerifCJK-Black.ttc> <LXGWWenKai-Medium.ttf>

Song is Noto Serif CJK SC Black (https://github.com/notofonts/noto-cjk), Kai is LXGW WenKai Medium
(https://github.com/lxgw/LxgwWenKai); both are under the SIL OFL, in landing/public/licenses. Needs fontTools and
brotli (pip install fonttools brotli). Run it again whenever a Chinese headline changes; the test says when."""
import html, pathlib, re, sys
from fontTools import subset
from fontTools.ttLib import TTCollection, TTFont

REPO = pathlib.Path(__file__).resolve().parent.parent
PAGES = REPO / 'crates/site-gen/pages/zh'
FONTS = REPO / 'landing/fonts'


def cjk(text):
    return {c for c in text if '　' <= c <= '〿' or '㐀' <= c <= '鿿' or '＀' <= c <= '￯'}


song, kai = set(), set()
for page in sorted(PAGES.rglob('*.html')):
    for heading in re.findall(r'<h[1-6][^>]*class="display"[^>]*>(.*?)</h[1-6]>', page.read_text(), re.S):
        for em in re.findall(r'<em>(.*?)</em>', heading, re.S):
            kai |= cjk(html.unescape(re.sub(r'<[^>]+>', '', em)))
        song |= cjk(html.unescape(re.sub(r'<[^>]+>', '', re.sub(r'<em>.*?</em>', '', heading, flags=re.S))))
    # Lines set in the italic outside a headline (site.css: .claim, .cmp-cta p) are Kai too.
    for line in re.findall(r'<p class="claim[^"]*">(.*?)</p>|<div class="cmp-cta">\s*<p>(.*?)</p>', page.read_text(), re.S):
        line = ''.join(line)
        kai |= cjk(html.unescape(re.sub(r'<[^>]+>', '', line)))


def noto_sc(path):
    for font in TTCollection(path).fonts:
        if font['name'].getDebugName(1) == 'Noto Serif CJK SC Black':
            return font
    sys.exit(f'{path} has no Noto Serif CJK SC Black')


def write(font, chars, out):
    options = subset.Options()
    options.flavor = 'woff2'
    options.layout_features = ['kern', 'palt', 'vert']
    options.name_IDs = ['*']
    options.notdef_outline = True
    sub = subset.Subsetter(options)
    sub.populate(text=''.join(sorted(chars)))
    sub.subset(font)
    font.flavor = 'woff2'
    font.save(out)
    print(f'{out.relative_to(REPO)}: {len(chars)} characters, {out.stat().st_size} bytes')


write(noto_sc(sys.argv[1]), song, FONTS / 'zh-song-subset.woff2')
write(TTFont(sys.argv[2]), kai, FONTS / 'zh-kai-subset.woff2')
(REPO / 'crates/site-gen/zh-fonts.txt').write_text(f"song {''.join(sorted(song))}\nkai {''.join(sorted(kai))}\n")
