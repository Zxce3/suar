#!/usr/bin/env bash
# Puts light and dark side by side for review: sheets.sh SHOTS_DIR OUT_DIR
set -euo pipefail
in=$1 out=$2
mkdir -p "$out"
for f in "$in"/*-light.jpg; do
    name=$(basename "$f" -light.jpg)
    height=1500
    case $name in *-390) height=2400 ;; esac
    magick montage -label "" -background "#ff00ff" -geometry "+4+0" -tile 2x "$f" "$in/$name-dark.jpg" -gravity north miff:- | magick - -gravity north -crop "0x$height+0+0" +repage -quality 80 "$out/$name.jpg"
done
ls "$out" | wc -l
