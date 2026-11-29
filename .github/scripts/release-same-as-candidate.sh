#!/usr/bin/env bash
# Whether the final release <x.y.z> at <sha> is its last release candidate
# with only the version and the changelog changed: fails, naming the other
# files, when anything else differs, so a fix taken in after the last
# candidate never reaches a final release untried (docs/en/specs/
# distribution.md, "Release process"). Run in a checkout with the tags.
#
# Usage: release-same-as-candidate.sh <x.y.z> <sha>
set -euo pipefail
shopt -s inherit_errexit

release="${1:?the final version, x.y.z}"
sha="${2:?the commit being released}"

last="$(git tag -l "v$release-rc.*" | grep -E "^v$release-rc\\.[1-9][0-9]*\$" |
    sed "s/^v$release-rc\\.//" | sort -n | tail -1 || true)"
[ -n "$last" ] || { echo "the final release $release has no release candidate before it" >&2; exit 1; }

others="$(git diff --name-only "v$release-rc.$last" "$sha" |
    grep -v -x -e Cargo.toml -e Cargo.lock -e CHANGELOG.md || true)"
if [ -n "$others" ]; then
    echo "the final release $release differs from v$release-rc.$last beyond Cargo.toml, Cargo.lock and CHANGELOG.md:" >&2
    echo "$others" >&2
    exit 1
fi
