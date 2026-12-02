#!/bin/sh
# Rebuild every app icon from the website's mark (scripts/site-favicon.sh, landing/public/favicon.svg): the red pen
# stroke centred on the site's off-white ground, drawn straight from the vector at each size. From 32 px down the
# line is heavier and the mark a little larger, as on the site's 16 px favicon, so it holds.
# Needs rsvg-convert, ImageMagick and png2icns (libicns). The outputs are committed, so packaging never runs this.
#   icon.ico                 Windows, embedded in alcyo.exe by crates/ui/build.rs: rounded tile, 16 to 256 px
#   128x128@2x.png           Linux hicolor 256x256: rounded tile
#   icon.icns                macOS bundle (Big Sur grid: 824 px tile on a 1024 canvas, with shadow)
#   ios-1024.png             App Store Connect: full bleed square, no alpha (iOS rounds it itself)
#   source/alcyo-*.png       the rounded tile at 192 and 512 px, which the app draws itself (theme::app_icon)
#   source/mark-*.png        the mark alone on transparency, as the site's favicon.svg, at 192 and 512 px
#                            (theme::app_mark, where the app shows its mark rather than its icon)
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

ground='#f5f3ee' # the site's paper, as behind landing/public/apple-touch-icon.png
ink='#dc4420'
# The mark's path spans 5..23 by 7..21 around (14, 14); a view box centred there sets how much of the tile it fills.
#   <out.svg> <view box side> <stroke width> <corner radius as a share of the side, 0 for a square>
icon() {
  awk -v s="$2" -v w="$3" -v r="$4" -v g="$ground" -v i="$ink" 'BEGIN {
    o = 14 - s / 2
    printf "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"%g %g %g %g\">", o, o, s, s
    printf "<rect x=\"%g\" y=\"%g\" width=\"%g\" height=\"%g\" rx=\"%g\" fill=\"%s\"/>", o, o, s, s, r * s, g
    printf "<path d=\"M5 21c3-9 6-14 9-14s4 6 1 10-8 3-6-1 8-4 14 1\" fill=\"none\" stroke=\"%s\" stroke-width=\"%g\"", i, w
    printf " stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>\n"
  }' > "$1"
}
icon "$tmp/tile.svg" 34 2.2 0.225   # as apple-touch-icon.png, on a rounded tile
icon "$tmp/small.svg" 28 3.1 0.225  # the heavier line, for 32 px and below
icon "$tmp/square.svg" 34 2.2 0     # full bleed, for iOS
png() { # <svg> <size> <out>
  rsvg-convert -w "$2" -h "$2" "$1" | magick - -strip "PNG32:$3"
}

# The rounded tile, transparent outside its corners: the app's own copy, Windows and Linux.
for s in 192 512; do png "$tmp/tile.svg" $s "source/alcyo-$s.png"; done
# The mark alone, straight from the site's favicon, with nothing behind it.
for s in 192 512; do png ../../landing/public/favicon.svg $s "source/mark-$s.png"; done
for s in 16 24 32; do png "$tmp/small.svg" $s "$tmp/win-$s.png"; done
for s in 48 64 128 256; do png "$tmp/tile.svg" $s "$tmp/win-$s.png"; done
magick "$tmp"/win-16.png "$tmp"/win-24.png "$tmp"/win-32.png "$tmp"/win-48.png "$tmp"/win-64.png \
  "$tmp"/win-128.png "$tmp"/win-256.png icon.ico
cp "$tmp/win-256.png" 128x128@2x.png

# macOS draws icons on a 1024 canvas with the tile at 824 px and a soft shadow under it. The shadow is a grey image,
# so the result is written as PNG32, or ImageMagick would keep it grey.
mac() { # <tile svg> <out 1024>
  png "$1" 824 "$tmp/mac-tile.png"
  magick "$tmp/mac-tile.png" -alpha extract -background black -alpha shape -channel A -evaluate multiply 0.3 +channel \
    -background none -gravity center -extent 1024x1024 -page +0+10 -flatten -blur 0x10 "$tmp/shadow.png"
  magick "$tmp/shadow.png" -colorspace sRGB -type TrueColorAlpha "$tmp/mac-tile.png" -gravity center -composite "PNG32:$2"
}
mac "$tmp/tile.svg" "$tmp/mac-1024.png"
mac "$tmp/small.svg" "$tmp/mac-small-1024.png"
for s in 16 32; do magick "$tmp/mac-small-1024.png" -filter Lanczos -resize ${s}x$s "PNG32:$tmp/mac-$s.png"; done
for s in 48 128 256 512; do magick "$tmp/mac-1024.png" -filter Lanczos -resize ${s}x$s "PNG32:$tmp/mac-$s.png"; done
png2icns icon.icns "$tmp"/mac-16.png "$tmp"/mac-32.png "$tmp"/mac-48.png "$tmp"/mac-128.png \
  "$tmp"/mac-256.png "$tmp"/mac-512.png "$tmp"/mac-1024.png > /dev/null 2>&1 # libicns is noisy on stderr

# iOS masks the corners itself and refuses alpha: a square of the ground, edge to edge.
rsvg-convert -w 1024 -h 1024 "$tmp/square.svg" | magick - -strip -alpha off -define png:color-type=2 ios-1024.png
