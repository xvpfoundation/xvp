#!/bin/bash
# Render the native 4K camera plates and composite them with the ocean.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=.tools/night-signal/blender
mkdir -p "$work" artifacts
build_scene() {
  blender -b --factory-startup --python-exit-code 1 \
    -P samples/showcase/blender/film.py -- "$@" --save
}
case "${1:-}" in
  --8k)
    shift
    exec bash samples/showcase/blender/eight.sh "$@"
    ;;
  ""|--uhd)
    for shot in Beacon Memory Below Lantern Perch Call Listen Answer Tide Return Home; do
      build_scene "$shot" --animation
    done
    bash samples/showcase/blender/finish.sh
    ;;
  --cover)
    build_scene Cover 1169 --full
    bash samples/showcase/blender/finish.sh --cover
    ;;
  *)
    echo "Usage: $0 [--uhd | --cover | --8k [--cover]]" >&2
    exit 2
    ;;
esac
