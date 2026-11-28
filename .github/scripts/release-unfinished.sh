#!/usr/bin/env bash
# Whether the release <tag> is unfinished: prints `true` when the tag exists
# at <sha> and its GitHub release is not published (none yet, or a draft),
# `false` when the tag is missing, points elsewhere, or its release is
# published. A re-run of the release job after a partial failure then
# finishes the release (release-version.sh, publish-release.sh) rather than
# skipping it. A lookup that fails stops the run: neither answer is guessed.
#
# Needs bash 4.4 or later, git (run in a checkout with the tags), and `gh`
# (authenticated through GH_TOKEN) on PATH.
#
# Usage: release-unfinished.sh <tag> <sha>
set -euo pipefail
shopt -s inherit_errexit

tag="${1:?the tag, v<version>}"
sha="${2:?the commit being released}"

# The commit the tag names, whether it is lightweight or annotated.
at="$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}" || true)"
if [ "$at" != "$sha" ]; then
    echo false
    exit 0
fi

# `gh release view` finds a draft too, and fails with exactly
# "release not found" when there is neither.
if draft="$(gh release view "$tag" --json isDraft -q .isDraft 2>&1)"; then
    if [ "$draft" = true ]; then echo true; else echo false; fi
elif [[ "$draft" == *"release not found"* ]]; then
    echo true
else
    echo "could not look up release $tag: $draft" >&2
    exit 1
fi
