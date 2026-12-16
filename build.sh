#!/usr/bin/env bash
# Build the add-ons: every addons/<name>/build.sh, or only the ones named.
#
#   addons/build.sh              all of them
#   addons/build.sh claude-code  only that one
#
# Each writes addons/<name>/out/<name>.cpio; its addon.json is copied beside it as <name>.json.
# This is `python3 addons/build.py build`, which also tests, cleans and releases them (--help).
exec "${PYTHON:-python3}" "$(dirname "${BASH_SOURCE[0]}")/build.py" build "$@"
