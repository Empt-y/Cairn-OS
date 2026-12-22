#!/bin/bash
# keep_core.sh WORK CORE VERSION: copies what belongs to the core library alone.
set -euo pipefail
work=$1 core=$2
# The number of the first item that isn't core's, and the last batch wholly before it.
first=$(head -c 200 "$work/Crate_app" | sed -En '1s/^[^=]*= \[\]; count = ([0-9]+).*/\1/p')
last=$(grep -oE '[0-9]+' "$work/Ends" | awk -v first="$first" '$1 < first' | tail -1)
rm -rf "$core" && mkdir -p "$core/src"
cp "$work"/{Syntax*_core,Part*_core,Imported_core,Crate_core} "$core"
cp "$work"/src/{Syntax*_core,Part*_core,Imported_core,Crate_core}.antt "$core/src"
for file in "$work"/Mir*; do
  name=$(basename "$file") number=${name#Mir}
  if [[ $number =~ ^[0-9]+$ ]] && ((number < last)); then cp "$file" "$core"; cp "$work/src/$name.antt" "$core/src"; fi
done
(cd "$core/src" && ls *.antt | sed 's/^\(.*\)\.antt$/pub mod \1/') > "$core/src/Lib.antt"
echo "$3" > "$core/version"
