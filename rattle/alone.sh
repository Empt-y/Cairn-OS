#!/bin/bash
# alone.sh FOLDER SECONDS COMMAND...: runs a command without network that can write to FOLDER
# only, and nowhere else. Rattle's compiler is a program that others built, so it always runs
# like this. Needs root. FOLDER can't be in /tmp, which the command gets its own of.
set -euo pipefail
folder=$(realpath "$1") seconds=$2; shift 2
if [[ -d /run/systemd/system ]]; then
  exec systemd-run --wait --collect --quiet --pipe -p MemoryMax=14G -p MemorySwapMax=1G -p CPUQuota=800% -p Nice=15 \
    -p IOSchedulingClass=idle -p RuntimeMaxSec="$seconds" -p PrivateNetwork=yes -p NoNewPrivileges=yes -p PrivateTmp=yes \
    -p PrivateDevices=yes -p ProtectSystem=strict -p ReadWritePaths="$folder" -p CapabilityBoundingSet= -p InaccessiblePaths=-/mnt \
    "$@"
fi
# Cloud containers have no systemd. This does nearly the same, without the limit for memory.
exec timeout "$seconds" unshare --net --mount --pid --fork --kill-child --mount-proc bash -euc '
  mount --bind "$0" "$0"
  while read -r _ at _; do
    case $at in "$0"|/proc|/dev|/dev/*) ;; *) mount -o remount,bind,ro "$at" 2> /dev/null || mount -t tmpfs none "$at" ;; esac
  done < <(tac /proc/mounts)
  mount -t tmpfs none /tmp; mount -t tmpfs none /mnt
  exec env -i PATH="$PATH" HOME=/ setpriv --no-new-privs --inh-caps=-all --bounding-set=-all "$@"' "$folder" "$@"
