#!/bin/bash
# setup.sh: sets up what prove.sh needs, in the folders that it looks in. Takes a few minutes, as root.
#
# The compiler is one that others built from Rattle's source, since building it takes hours and
# 32 GB. It runs only if it is the very file that was checked before (DECISIONS.md).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
commit=3237c1496bb7566637d2bacf51c67d8c984d4e56
compiler=https://github.com/irhamuba/rattle-prebuilt/releases/download/v0.0.0-3237c1496/rattle
sum=f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0
P=${PROOFS:-/root/rp} R=${PREBUILT:-/root/rattle-prebuilt} S=${RATTLE:-/root/rattle}

if [[ ${1:-} != inside ]]; then
  [[ ! -e $R/library-proofs ]] || { echo "$R is set up already. Delete it to start again."; exit 0; }
  mkdir -p "$P/tmp" "$R"
  [[ -e $R/rattle ]] || curl -fsSL --retry 5 --retry-all-errors -o "$R/rattle" "$compiler"
  echo "$sum  $R/rattle" | sha256sum --check || { rm "$R/rattle"; echo "error: this isn't the compiler that was checked"; exit 1; }
  chmod 755 "$R/rattle"
  if [[ ! -e $S ]]; then
    git init -q "$S"
    git -C "$S" fetch -q --depth 1 https://github.com/anthropics/rattle "$commit"
    git -C "$S" checkout -q FETCH_HEAD
  fi
  [[ $(git -C "$S" rev-parse HEAD) = "$commit" && -z $(git -C "$S" status --porcelain --untracked-files=no) ]] ||
    { echo "error: $S isn't Rattle as it was at $commit"; exit 1; }

  # The list of the logic's libraries, and their hashes, as Bazel makes them.
  (
    cd "$S/rattle"
    source bootstrap/steps.sh
    unset RUSTC_WRAPPER RUSTFLAGS
    rm -rf build/call-table; mkdir -p build; write_call_table build/call-table/src
    : > "$P/logic.args"; : > "$P/linux.hashes"
    for group in compiler_logic stated_logic logic linux_logic; do
      sed -En "/name = \"$group\"/,/^\)/ s/.*\"\/\/(.*)\": \"(.*)\".*/\1 \2/p" bazel/BUILD.bazel
    done |
      sed 's|^antt:std|antt/lib|; s|^antt:native|antt/lib/native|; s|^antt:text|antt/lib/native-text|; s|^antt:reals|antt/lib/reals|; s|^antt:|antt/port/|; s|^logic/linux/table|build/call-table|' |
      while read -r folder library; do
        printf '%s\n%s\n' "$library" "$PWD/$folder/src" >> "$P/logic.args"
        mapfile -t files < <(find -L "$folder/src" -name '*.antt' -printf '%P\n' | sort)
        bash bazel/hash_library.sh "$library" "$folder/src" "${files[@]}" >> "$P/linux.hashes"
      done
  )
  rm -rf "$P/library"; mkdir "$P/library"; cp "$0" "$P/setup.sh"
  "$here/alone.sh" "$P" 1800 env PROOFS="$P" PREBUILT="$R" RATTLE="$S" bash "$P/setup.sh" inside
  mv "$P/library" "$R/library-proofs"
  exit
fi

# Checks the logic, and makes the interfaces and contracts of Rattle's library.
export LC_ALL=C TMPDIR=$P/tmp GLIBC_TUNABLES=glibc.malloc.top_pad=67108864:glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=1000
O=$P/library
cd "$S/rattle"
mapfile -t a < "$P/logic.args"
logic=(--untracked --logic-hashes "$P/linux.hashes")
for ((i = 0; i < ${#a[@]}; i += 2)); do logic+=(--logic "${a[i]}=${a[i + 1]}"); done
"$R/rattle" logic --library-crates core --crate-name core --threads "$(nproc)" "${logic[@]}" --output "$O/core.logic"
echo "logic checked after $SECONDS s"
logic+=(--checked-logic "$O/core.logic")

# What each of its crates uses, and how deep its types go, as in their BUILD.bazel. Each comes after those that it uses.
declare -A uses=([core]="" [os]="core" [access]="core os" [heap]="core access os" [global]="core" [alloc]="core global" [std]="core access alloc global heap os")
declare -A depth=([core]=2 [os]=1 [access]=0 [heap]=4 [global]=128 [alloc]=6 [std]=9)
known=() contracts=()
antt() { [[ ! -d $1 ]] || find -L "$1" -name '*.antt' -printf "--antt\n$2%P=%p\n"; } # FOLDER PREFIX
for crate in core os access heap global alloc std; do
  known+=("$crate") source=$PWD/library/$crate interfaces=()
  for other in ${uses[$crate]}; do interfaces+=(--interface "$O/$other.interface" --codegen-interface "$O/$other.codegen-interface"); done
  step() {
    "$R/rattle" "$1" --crate-name "$crate" --library-crates "$(IFS=,; echo "${known[*]}")" --threads "$(nproc)" --output "$O/$crate.$1" "${@:2}"
  }
  step interface "${interfaces[@]}" "$source/src/lib.rt" &
  step codegen-interface "${interfaces[@]}" "$source/src/lib.rt"
  wait $!
  mapfile -t words < <(antt "$source/specs" ""; antt "$source/lemmas" Lemmas/; antt "$source/proofs/Impls" ../proofs/Impls/
    [[ ! -e $source/proofs/Impls.antt ]] || printf '%s\n' --antt "../proofs/Impls.antt=$source/proofs/Impls.antt")
  step contracts "${logic[@]}" --max-type-depth "${depth[$crate]}" "${interfaces[@]}" "${contracts[@]}" "${words[@]}" "$source/src/lib.rt"
  contracts+=(--contracts "$O/$crate.contracts")
  echo "library: $crate ready after $SECONDS s"
done
