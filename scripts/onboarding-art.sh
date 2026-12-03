#!/bin/sh
# The pictures beside the iPad's first run (crates/ui/art/onboarding-*.jpg), 1040 x 1668 px, twice the 520 x 834 pt the
# first run lays them out at:
#
#   1  the app's mark (landing/public/favicon.svg, the stroke on the app icon), 420 px across, its middle at the first
#      run's focus, on the board's dark dotted paper: even all over, with no light behind it
#   2  a board on the dark halftone, its ink in the dark palette
#   3  the same board on the board's dotted paper, light and dark, with the Pencil's contact dot where a circle ends
#
# The boards are drawn by the app's own layout and pen (`alcyo-tools onboarding-art`, crates/tools/src/onboarding_art.rs),
# so every mark is the one the app draws.
#
#   sh scripts/onboarding-art.sh      all of them
#   sh scripts/onboarding-art.sh 1    the first alone, which needs no cargo
#
# Needs ImageMagick, rsvg-convert and Python 3.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
art="$root/crates/ui/art"
W=1040
H=1668

# Paper with the board's dots: 2 pt every 24 pt, at two pixels a point.
paper() { # <paper> <dot> <out.png>
  magick -size 48x48 "xc:$1" -fill "$2" -draw "circle 24,24 26,24" -write mpr:dot +delete -size ${W}x$H tile:mpr:dot "$3"
}
paper '#070707' '#262626' "$work/paper-dark.png"

# 1: the mark, drawn straight from its path, 420 px across, its middle at (0.5, 0.44) of the picture (ART_FOCUS in
# onboarding.rs). The path spans 5..23 by 7..21 around (14, 14); the view box puts that point at the focus.
awk -v W=$W -v H=$H -v across=420 'BEGIN {
  k = across / 18; cx = W * 0.5; cy = H * 0.44
  printf "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"%d\" height=\"%d\" viewBox=\"%g %g %g %g\">", W, H, 14 - cx / k, 14 - cy / k, W / k, H / k
  printf "<path d=\"M5 21c3-9 6-14 9-14s4 6 1 10-8 3-6-1 8-4 14 1\" fill=\"none\" stroke=\"#dc4420\" stroke-width=\"2.2\""
  printf " stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>\n"
}' > "$work/mark.svg"
rsvg-convert -w $W -h $H "$work/mark.svg" -o "$work/mark.png"
magick "$work/paper-dark.png" -colorspace sRGB -type TrueColorAlpha "PNG32:$work/under-1.png"
magick "PNG32:$work/under-1.png" "$work/mark.png" -composite -alpha off -type TrueColor -quality 90 "$art/onboarding-1.jpg"
if [ "${1:-all}" = 1 ]; then
  echo "onboarding picture 1 written"
  exit 0
fi

python3 "$root/scripts/onboarding-art.py" ground "$work/ground.gray"
magick -size ${W}x$H -depth 8 "gray:$work/ground.gray" -colorspace sRGB -type TrueColor "PNG32:$work/ground.png"

# 2 and 3: the board, 960 px wide, its middle at a share `y` of the picture's height (the focus in onboarding.rs).
cargo run -q -p alcyo-tools -- onboarding-art "$root" "$work" > /dev/null
place() { # <svg> <ground.png> <y share> <out.jpg>
  rsvg-convert -w 960 "$1" -o "$work/board.png"
  bh=$(magick identify -format %h "$work/board.png")
  top=$(awk -v h="$H" -v y="$3" -v bh="$bh" 'BEGIN { printf "%d", h * y - bh / 2 }')
  # A ground of greys alone would turn the coloured ink grey: it is made a colour picture first.
  magick "$2" -colorspace sRGB -type TrueColorAlpha "PNG32:$work/under.png"
  magick "PNG32:$work/under.png" "$work/board.png" -geometry +40+"$top" -composite -alpha off -type TrueColor -quality 90 "$4"
}
paper '#fbfbf9' '#e2e2e2' "$work/paper-light.png"
place "$work/board-dark.svg" "$work/ground.png" 0.37 "$art/onboarding-2.jpg"
place "$work/board-light.svg" "$work/paper-light.png" 0.45 "$art/onboarding-3.jpg"
place "$work/board-dark.svg" "$work/paper-dark.png" 0.45 "$art/onboarding-3-dark.jpg"
echo "onboarding pictures written"
