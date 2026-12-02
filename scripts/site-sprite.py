#!/usr/bin/env python3
"""One inline SVG sprite for the page: the app's own iPad icons (crates/ui/icons/ipad), Phosphor's platform
logos (MIT) and Apple's official App Store badge, unmodified, as symbols."""
import pathlib, re
REPO = pathlib.Path(__file__).resolve().parent.parent
ICONS = REPO / 'crates/site-gen/pages/icons'
APP = REPO / 'crates/ui/icons/ipad'
USE = ['mic', 'lasso', 'replay', 'export', 'live', 'lock', 'cloud', 'chip', 'pen', 'download', 'waveform', 'transcript', 'check', 'sparkle', 'person-plus', 'circle', 'mark', 'info', 'play']
out = ['<svg width="0" height="0" style="position:absolute" aria-hidden="true">']
for n in USE:
    s = (APP / f'{n}.svg').read_text()
    vb = re.search(r'viewBox="([^"]+)"', s).group(1)
    attrs = re.search(r'<svg([^>]*)>', s).group(1)
    keep = ' '.join(f'{k}="{v}"' for k, v in re.findall(r'(fill|stroke|stroke-width|stroke-linecap|stroke-linejoin)="([^"]+)"', attrs))
    keep = keep.replace('"#000"', '"currentColor"').replace('"#000000"', '"currentColor"')
    body = re.sub(r'^.*?<svg[^>]*>|</svg>\s*$', '', s, flags=re.S).replace('"#000"', '"currentColor"')
    out.append(f'<symbol id="i-{n}" viewBox="{vb}"><g {keep}>{body}</g></symbol>')
for n in ['apple-logo', 'windows-logo', 'linux-logo']:
    s = (ICONS / f'{n}.svg').read_text()
    body = re.sub(r'^.*?<svg[^>]*>|</svg>\s*$', '', s, flags=re.S)
    out.append(f'<symbol id="i-{n}" viewBox="0 0 256 256"><g fill="currentColor">{body}</g></symbol>')
out.append('<symbol id="i-arrow" viewBox="0 0 24 24"><path d="M5 12h14M13 6l6 6-6 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></symbol>')
badge = (ICONS / 'app-store-badge.svg').read_text()
vb = re.search(r'viewBox="([^"]+)"', badge).group(1)
body = re.sub(r'^.*?<svg[^>]*>|</svg>\s*$', '', badge, flags=re.S)
body = re.sub(r'<title>.*?</title>', '', body, flags=re.S)
out.append(f'<symbol id="appstore-badge" viewBox="{vb}">{body}</symbol>')
out.append('</svg>')
(REPO / 'crates/site-gen/pages/figs/sprite.svg.html').write_text(''.join(out))
print('sprite', len(''.join(out)))
