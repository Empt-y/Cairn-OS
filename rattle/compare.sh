#!/bin/bash
# compare.sh [PART...]: runs the same requests through Cairn's Rust code and its Rattle
# twin, for each part (all of them if none is named). Also breaks the twin on purpose,
# to show that the comparison would notice.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# compare PART CHANGE: CHANGE is a sed command that puts in the bug.
compare() {
  local part=$1 change=$2 digest version answer
  digest=$(cd .. && cargo test -q -p "$part" digest_for_rattle -- --nocapture 2> "$work/test.log" | tee -a "$work/test.log" | sed -n 's/.*digest \([0-9]*\).*/\1/p') || digest=
  [ -n "$digest" ] || { tail -20 "$work/test.log"; echo "FAIL  $part: the Rust test gave no digest"; exit 1; }
  sed "s/^const EXPECTED: u64 = .*/const EXPECTED: u64 = $digest;/" "$work/$part.rt" > "$work/right.rt"
  sed "$change" "$work/right.rt" > "$work/wrong.rt"
  cmp -s "$work/right.rt" "$work/wrong.rt" && { echo "the deliberate bug didn't go in"; exit 1; }
  for version in right wrong; do
    ./build.sh "$work/$version.rt" "$work/$version" > "$work/$version.log" 2>&1 || { tail -20 "$work/$version.log"; exit 1; }
  done
  answer=0; "$work/right" || answer=$?
  [ $answer = 0 ] && echo "ok    $part: Rattle and Rust agree on every answer (digest $digest)" || { echo "FAIL  $part: returned $answer"; exit 1; }
  answer=0; "$work/wrong" || answer=$?
  # A program that didn't run or crashed gives another number.
  [ $answer = 1 ] && echo "ok    $part: a deliberate bug is noticed" || { echo "FAIL  $part: the deliberate bug gave $answer, not 1"; exit 1; }
}

heap() {
  cp heap/src/main.rt "$work/heap.rt"
  compare heap 's/if at + size <= end {/if at + size < end {/'
}

# The program can't read files, so the test streams go into its source, each after its length.
zstd() {
  local bytes
  bytes=$(awk -F';' '{ print $NF }' ../zstd/tests/streams.txt ../zstd/tests/bad.txt | while read -r hex; do
    printf '%02x%02x%s' $((${#hex} / 2 % 256)) $((${#hex} / 512)) "$hex"; done | sed 's/../\\\\x&/g')
  awk -v bytes="$bytes" '/^static STREAMS/ { print "static STREAMS: &[u8] = b\"" bytes "\";"; next } { print }' zstd/src/main.rt > "$work/zstd.rt"
  # The bug mixes up which recent distance is the oldest.
  compare zstd 's/first: old.third, second: old.first, third: old.second/first: old.third, second: old.second, third: old.first/'
}

for part in ${@:-heap zstd}; do $part; done
