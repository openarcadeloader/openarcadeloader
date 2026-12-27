#!/bin/sh
# The runner and the prefixes of the full Linux package (.github/workflows/release.yml), built
# from the launcher: OUT/wine-runners/<runner> (GE-Proton's release, gxvk) and, for each prefix
# with its own verbs, OUT/wine-prefix/<name>.base (a folder) + <name>.version, which the
# launcher copies to wine-prefix/<name> at the first start.
# Usage: tools/linux/package-prefixes.sh OUT   (run ./build.sh first; needs a display: xvfb-run)
#        tools/linux/package-prefixes.sh --key   (what the result depends on, hashed: CI's cache key)
set -e
cd "$(dirname "$0")/../.."
if [ "$1" = --key ]; then
    # the runner, the shared prefix's verbs, the code installing them (dotnet11 and dotnet48: a
    # single verb). A key too old is harmless: the launcher installs the verbs a prefix lacks
    {
        grep '^runner:' crates/launcher/src/defaults.yaml
        sed -n '/^prefix_tricks: \[/,/^\]/p' crates/launcher/src/defaults.yaml
        cat crates/launcher/src/wine/*.rs tools/linux/package-prefixes.sh
    } | sha256sum | cut -c1-16
    exit
fi
OUT=${1:?usage: $0 OUT | --key}
mkdir -p "$OUT/wine-runners" "$OUT/wine-prefix"
OUT=$(realpath "$OUT")
layer=$(mktemp)
trap 'rm -f "$layer"' EXIT
printf 'runners_dir: %s\n' "$OUT/wine-runners" > "$layer"
dist/arcade-loader install-runner puzzle-bobble --profile "$layer"
# NAME GAME: the prefix of a game using it (prepare installs its prefix_tricks)
build() {
    name=$1
    game=$2
    layer=$OUT/$name.yaml
    prefix=$OUT/wine-prefix/$name.base
    # started again after a failure: a finished prefix has its version
    [ -f "$OUT/wine-prefix/$name.version" ] && return 0
    rm -rf "$prefix"
    printf 'runners_dir: %s\nprefix: %s\n' "$OUT/wine-runners" "$prefix" > "$layer"
    dist/arcade-loader prepare "$game" --profile "$layer" > "$OUT/$name.log" 2>&1 || { echo "$name failed:"; cat "$OUT/$name.log"; return 1; }
    rm -f "$layer" "$OUT/$name.log" "$prefix/.wal-update-timestamp"
    date -u +%Y%m%d%H%M%S > "$OUT/wine-prefix/$name.version"
}
# side by side: each has its own wineserver and downloads
pids=
for p in "full puzzle-bobble" "dotnet11 redline-rampage" "dotnet48 veggie-blast"; do
    build $p &
    pids="$pids $!"
done
failed=0
for pid in $pids; do wait "$pid" || failed=1; done
[ "$failed" = 0 ]
du -sh "$OUT"/wine-runners/* "$OUT"/wine-prefix/*.base
