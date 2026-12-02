#!/bin/sh
# The website's tab and home-screen icons, from the red pen mark beside "Alcyo" in the nav (pages/nav.html):
#   landing/public/favicon.svg           the mark on a tight square, for every browser that takes SVG
#   landing/public/favicon.ico           16, 32 and 48 px; at 16 px the line is a little heavier so it holds
#   landing/public/apple-touch-icon.png  180 px, the mark centred on the site's off-white ground
# The app icons draw the same mark on the same ground: packaging/icons/make.sh.
# Needs rsvg-convert and ImageMagick. The outputs are committed.
set -eu
cd "$(dirname "$0")/../landing/public"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mark() { # viewBox, stroke width, ground
  printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="%s">%s<path d="M5 21c3-9 6-14 9-14s4 6 1 10-8 3-6-1 8-4 14 1" fill="none" stroke="#dc4420" stroke-width="%s" stroke-linecap="round" stroke-linejoin="round"/></svg>\n' "$1" "$3" "$2"
}
mark '3.2 3.2 21.6 21.6' 2.4 '' > favicon.svg
mark '3 3 22 22' 3.1 '' > "$tmp/small.svg"
rsvg-convert -w 16 -h 16 "$tmp/small.svg" -o "$tmp/16.png"
rsvg-convert -w 32 -h 32 favicon.svg -o "$tmp/32.png"
rsvg-convert -w 48 -h 48 favicon.svg -o "$tmp/48.png"
magick "$tmp/16.png" "$tmp/32.png" "$tmp/48.png" favicon.ico
mark '-3 -3 34 34' 2.2 '<rect x="-3" y="-3" width="34" height="34" fill="#f5f3ee"/>' > "$tmp/touch.svg"
rsvg-convert -w 180 -h 180 "$tmp/touch.svg" | magick - -strip -alpha off apple-touch-icon.png
