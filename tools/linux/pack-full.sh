#!/bin/sh
# Packs FOLDER into OUT (.tar.zst), its duplicate files stored once: the prefixes and GE-Proton
# hold the same DLLs. The files are ordered by extension, name and size, so that copies are next
# to each other, inside zstd's 128 MB window (--long=27: the largest `tar xf` reads without an
# option). 2026-12-27, GE-Proton and three prefixes: 759 MB, 1875 MB as .tar.gz.
# Usage: tools/linux/pack-full.sh FOLDER OUT
set -e
out=$(realpath "$2")
cd "$(dirname "$1")"
name=$(basename "$1")
list=$(mktemp)
trap 'rm -f "$list"' EXIT
export LC_ALL=C
# the folders first, parents before their contents
find "$name" -type d | sort > "$list"
find "$name" ! -type d -printf '%f\t%s\t%p\n' \
    | awk -F'\t' '{ n = tolower($1); e = n; sub(/.*\./, "", e); print e "\t" n "\t" $2 "\t" $3 }' \
    | sort -t "$(printf '\t')" -k1,1 -k2,2 -k3,3n | cut -f4- >> "$list"
tar -cf "$out.tar" --owner=0 --group=0 --numeric-owner --no-recursion --no-unquote --verbatim-files-from -T "$list"
zstd -q -19 -T0 --long=27 --rm -f "$out.tar" -o "$out"
ls -l "$out"
