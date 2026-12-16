#!/usr/bin/env bash
# Renders the menu bar icons from on.svg and paused.svg, on a Mac (sips draws the SVG):
# black templates for macOS, which colours them for the menu bar, and blue ones for a tray elsewhere.
# Each comes plain and with a mark (a dot top right, with the drawing cut away under it) for the
# times something needs attention.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cut='<circle cx="15" cy="3" r="4.2" fill="black"/>'
dot='<circle cx="15" cy="3" r="2.6" fill="COLOR"/>'
render() { # <svg> <colour> <name> [mark]
  if [ "${4:-}" = mark ]; then
    sed -e "s|<!--MARKCUT-->|$cut|" -e "s|<!--MARKDOT-->|$dot|" -e "s|MARKMASK|mask=\"url(#mark)\"|" -e "s/COLOR/$2/g" "$1" >"$scratch/$3.svg"
  else
    sed -e "s|<!--MARKCUT-->||" -e "s|<!--MARKDOT-->||" -e "s|MARKMASK||" -e "s/COLOR/$2/g" "$1" >"$scratch/$3.svg"
  fi
  sips -s format png -z 18 18 "$scratch/$3.svg" --out "$3.png" >/dev/null
  sips -s format png -z 36 36 "$scratch/$3.svg" --out "$3@2x.png" >/dev/null
}
render on.svg black onTemplate
render paused.svg black pausedTemplate
render on.svg '#2f6bff' on
render paused.svg '#2f6bff' paused
render on.svg black onMarkTemplate mark
render paused.svg black pausedMarkTemplate mark
render on.svg '#2f6bff' onMark mark
render paused.svg '#2f6bff' pausedMark mark
