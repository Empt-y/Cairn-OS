#!/bin/bash
# build.sh SOURCE OUTPUT: compiles one Rattle file, which may use the core library
# only, to a Linux program. It uses Rattle's first-stage compiler, which checks no
# proofs and no borrows. See README.md.
#
# RATTLE is a checkout of github.com/anthropics/rattle, with AnTT built in it.
# CORE keeps the core library's results between runs: the first takes about an hour.
set -euo pipefail
source=$(realpath "$1") output=$(realpath -m "$2")
RATTLE=$(realpath "${RATTLE:?a checkout of the Rattle repository}") CORE=${CORE:-$HOME/.cache/cairn-rattle-core}
export ANTT=${ANTT:-$RATTLE/antt/target/release/antt} JOBS=${JOBS:-1} JOB_MEMORY=${JOB_MEMORY:-6}
PATH=$(dirname "$ANTT"):$PATH

# The results are only good for the same Rattle.
version=$(git -C "$RATTLE" rev-parse HEAD)
WORK=$(mktemp -d) && export WORK
trap 'rm -rf "$WORK"' EXIT
if [ "$(cat "$CORE/version" 2> /dev/null || true)" = "$version" ]; then cp -r "$CORE/." "$WORK"; fi
mkdir -p "$WORK/app" && cp "$source" "$WORK/app/main.rt"
printf 'core %s\napp %s\n' "$RATTLE/rattle/library/core/src/lib.rt" "$WORK/app/main.rt" > "$WORK/crates"
(cd "$RATTLE/rattle" && reference/stage0/stage0.sh --unproved "$WORK/crates" "$output")

[ -e "$CORE/version" ] || "$(dirname "$0")/keep_core.sh" "$WORK" "$CORE" "$version"
