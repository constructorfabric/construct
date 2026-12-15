#!/usr/bin/env bash
# Renders the menu bar icons from on.svg and paused.svg, on a Mac (sips draws the SVG):
# black templates for macOS, which colours them for the menu bar, and blue ones for a tray elsewhere.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
render() { # <svg> <colour> <name>
  sed "s/COLOR/$2/g" "$1" >"$scratch/$3.svg"
  sips -s format png -z 18 18 "$scratch/$3.svg" --out "$3.png" >/dev/null
  sips -s format png -z 36 36 "$scratch/$3.svg" --out "$3@2x.png" >/dev/null
}
render on.svg black onTemplate
render paused.svg black pausedTemplate
render on.svg '#2f6bff' on
render paused.svg '#2f6bff' paused
