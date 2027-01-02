#!/bin/bash
# prove.sh [CRATE [SECONDS]]: proves a crate of Cairn's with Rattle, from the same source that
# rustc compiles. That no function of it can panic or run for ever is always claimed. What
# else is claimed stands in the source, as `//@ ` comments, in the words of CRATE/specs.
# Prints ALL PROVED, or the open goals. Without a CRATE it proves them all. Needs setup.sh first, and root.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
if [[ $# = 0 ]]; then
  # A crate that claims something and has no proofs counts as well, and fails. Three at a time need about 4 GB.
  cd "$here/.."
  { ls -d rattle/*/proofs | cut -d/ -f2; grep -lE '^ *//@ ' */src/*.rs | cut -d/ -f1; } | sort -u |
    xargs -P 3 -n 1 bash -c 'r=0; said=$("$0" "$1" 2>&1) || r=1; echo "$1: $said"; [[ $r = 0 ]] || { echo "$1: NOT PROVED"; exit 1; }' "$here/prove.sh" ||
    { echo "error: not every crate is proved"; exit 1; }
  echo "EVERY CRATE IS PROVED"; exit
fi
crate=$1
P=${PROOFS:-/root/rp}; L=$P/$crate; O=$L/out; R=${PREBUILT:-/root/rattle-prebuilt}
if [[ ${3:-} != inside ]]; then
  [[ -d $here/$crate/proofs ]] || { echo "error: there are no proofs for $crate in rattle/"; exit 1; }
  # Whatever stands in a `//@` comment is part of what is proved, but not of what rustc compiles. So nothing but claims may.
  [[ -z $(find $here/../$crate/src -mindepth 1 -type d) ]] || { echo "error: a folder in $crate/src, which isn't covered"; exit 1; }
  if grep -HnE '//[[:space:]]*@' "$here/../$crate/src"/*.rs | grep -vE '^[^:]*:[0-9]+: *//@ ((ensures|requires)( [a-z_]+)? \{ .* \}|ghost [a-z_]+: \{ .* \};?)$'; then
    echo "error: these lines are neither a claim nor an ordinary comment"; exit 1
  fi
  mkdir -p $O $P/tmp; rm -rf $L/{src,proofs,specs,prove.sh} $O/$crate.*
  [[ -e $O/core.logic ]] || cp -a $R/library-proofs/. $O/
  cp -r "$here/../$crate/src" "$here/$crate/proofs" "$here/$crate/specs" $L/; cp "$0" $L/prove.sh
  # What is claimed of the whole crate, which a .rs file can't say.
  { grep '^//!' $L/src/lib.rs; echo '#![total]'; echo '#![dialect(Rust)]'; case $crate in blocks|elf) echo '#![targets("x86_64-linux")]';; esac; grep -v -e '^//!' -e '^#!\[' -e '^#\[cfg_attr(test, .*)\]$' $L/src/lib.rs | sed 's#^\( *\)//@ #\1#'; } > $L/src/lib.rt
  # A test module that lies elsewhere isn't part of what is proved.
  perl -0pi -e 's/#\[cfg\(test\)\]\n#\[path = [^\n]*\nmod \w+;\n//g' $L/src/lib.rt
  rm $L/src/lib.rs
  for f in $L/src/*.rs; do [[ ! -e $f ]] || { sed -e 's#^\( *\)//@ #\1#' -e '/^#\[cfg_attr(test, .*)\]$/d' $f > ${f%.rs}.rt; rm $f; }; done
  "$here/alone.sh" $P ${2:-600} env PROOFS=$P PREBUILT=$R ${RATTLE:+RATTLE=$RATTLE} bash $L/prove.sh $crate 0 inside
  exit
fi
export LC_ALL=C TMPDIR=$P/tmp GLIBC_TUNABLES=glibc.malloc.top_pad=67108864:glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=1000
cd ${RATTLE:-/root/rattle}/rattle; std="core os access heap global alloc std"
mapfile -t a < $P/logic.args
logic=(--untracked --logic-hashes $P/linux.hashes --checked-logic $O/core.logic)
for ((i = 0; i < ${#a[@]}; i += 2)); do logic+=(--logic "${a[i]}=${a[i + 1]}"); done
outs() { for n in "${@:3}"; do echo $2 $O/$n.$1; done; }
antt() { find $L/$1 -name '*.antt' -printf '--antt %P=%p\n' | sort; }
step() { # STEP ARGUMENT...
  $R/rattle $1 --library-crates ${std// /,} --crate-name $crate --threads 8 --output $O/$crate.$1 "${@:2}"
}
con=$(outs contracts --contracts $std)
src="$(outs interface --interface core alloc std) $(outs codegen-interface --codegen-interface core alloc std) $L/src/lib.rt"
step interface $src; step codegen-interface $src; step contracts "${logic[@]}" $src $con $(antt specs)
step theorem "${logic[@]}" $src $con --contracts $O/$crate.contracts $(antt proofs)
step typing "${logic[@]}" $con $O/$crate.theorem; echo "ALL PROVED"
peak=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)/memory.peak
[[ ! -r $peak ]] || echo "peak $(($(cat $peak) / 1048576)) MB"
