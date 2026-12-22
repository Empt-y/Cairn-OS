#!/bin/bash
# Runs the same requests through Cairn's Rust code and its Rattle twin. Also breaks
# the twin on purpose, to show that the comparison would notice.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
digest=$(cd .. && cargo test -q -p heap digest_for_rattle -- --nocapture | sed -n 's/.*digest \([0-9]*\).*/\1/p')
sed "s/^const EXPECTED: u64 = .*/const EXPECTED: u64 = $digest;/" heap/src/main.rt > "$work/right.rt"
sed 's/if at + size <= end {/if at + size < end {/' "$work/right.rt" > "$work/wrong.rt"
cmp -s "$work/right.rt" "$work/wrong.rt" && { echo "the deliberate bug didn't go in"; exit 1; }
for version in right wrong; do
  ./build.sh "$work/$version.rt" "$work/$version" > "$work/$version.log" 2>&1 || { tail -20 "$work/$version.log"; exit 1; }
done
answer=0; "$work/right" || answer=$?
[ $answer = 0 ] && echo "ok    heap: Rattle and Rust agree on every address (digest $digest)" || { echo "FAIL  heap: returned $answer"; exit 1; }
answer=0; "$work/wrong" || answer=$?
[ $answer != 0 ] && echo "ok    heap: a deliberate bug is noticed (returned $answer)" || { echo "FAIL  the comparison misses bugs"; exit 1; }
