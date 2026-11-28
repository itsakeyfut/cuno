#!/usr/bin/env bash
# Tests for the release scripts, run by CI on every pull request, so what
# decides a release is proven before a release depends on it.
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
failed=0

expect() {
    local what="$1" want="$2" got="$3"
    if [ "$want" = "$got" ]; then
        echo "ok    $what"
    else
        echo "FAIL  $what"
        echo "      want: $(printf '%q' "$want")"
        echo "      got:  $(printf '%q' "$got")"
        failed=1
    fi
}

version() {
    out="$(bash "$here/release-version.sh" "$@" 2>/dev/null)"
    echo "$out:$?"
}

expect "the first release is released" "release:0" "$(version 0.1.0 '')"
expect "0.0.0 is never released" "skip:0" "$(version 0.0.0 '')"
expect "an unchanged version is skipped" "skip:0" "$(version 0.1.0 0.1.0)"
expect "a higher version is released" "release:0" "$(version 0.2.0 0.1.0)"
expect "versions compare as numbers" "release:0" "$(version 0.10.0 0.9.0)"
expect "a higher major beats a higher minor" "release:0" "$(version 1.0.0 0.99.0)"
expect "a lower version fails" ":1" "$(version 0.1.0 0.2.0)"
expect "a lower patch fails" ":1" "$(version 0.2.1 0.2.10)"
expect "a pre-release is not a release version" ":1" "$(version 0.2.0-rc.1 0.1.0)"
expect "build metadata is not a release version" ":1" "$(version 0.2.0+b1 0.1.0)"

expect "an unfinished equal version is released again" "release:0" "$(version 0.2.0 0.2.0 true)"
expect "a finished equal version is skipped" "skip:0" "$(version 0.2.0 0.2.0 false)"
expect "an unfinished release never allows a lower version" ":1" "$(version 0.1.0 0.2.0 true)"
expect "0.0.0 is never released, unfinished or not" "skip:0" "$(version 0.0.0 0.0.0 true)"

# release-unfinished.sh, in a scratch repository with a commit per case and a
# stub gh answering `release view` from $GH_RELEASE: `none`, `draft`,
# `published` or `fail`.
repo="$(mktemp -d)"
ghstub="$(mktemp -d)"
trap 'rm -rf "$repo" "$ghstub"' EXIT
cat > "$ghstub/gh" <<'STUB'
#!/usr/bin/env bash
[ "$*" = "release view v1.2.3 -R owner/repo --json isDraft -q .isDraft" ] || { echo "stub gh: unexpected call: $*" >&2; exit 2; }
case "$GH_RELEASE" in
    none) echo "release not found" >&2; exit 1 ;;
    draft) echo true ;;
    noisy-draft) echo "warning: a newer gh is available" >&2; echo true ;;
    published) echo false ;;
    fail) echo "HTTP 502: Bad Gateway" >&2; exit 1 ;;
esac
STUB
chmod +x "$ghstub/gh"
git -C "$repo" init -q
git -C "$repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m one
first="$(git -C "$repo" rev-parse HEAD)"
git -C "$repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m two
second="$(git -C "$repo" rev-parse HEAD)"

unfinished() {
    local release="$1" sha="$2" out
    out="$(cd "$repo" && GH_RELEASE="$release" PATH="$ghstub:$PATH" \
        bash "$here/release-unfinished.sh" v1.2.3 "$sha" owner/repo 2>/dev/null)"
    echo "$out:$?"
}

expect "no tag: not unfinished" "false:0" "$(unfinished none "$second")"
outside="$(cd "$ghstub" && GH_RELEASE=none PATH="$ghstub:$PATH" bash "$here/release-unfinished.sh" v1.2.3 "$second" owner/repo 2>/dev/null)"
expect "outside a repository: stops rather than guessing" "stopped" "$outside$([ $? -ne 0 ] && echo stopped)"
git -C "$repo" tag v1.2.3 "$first"
expect "a tag at another commit: not unfinished" "false:0" "$(unfinished none "$second")"
git -C "$repo" tag -d -q v1.2.3 2>/dev/null || git -C "$repo" tag -d v1.2.3 > /dev/null
git -C "$repo" tag v1.2.3 "$second"
expect "a tag here and no release: unfinished" "true:0" "$(unfinished none "$second")"
expect "a tag here and a draft: unfinished" "true:0" "$(unfinished draft "$second")"
expect "a warning on a successful lookup is not the answer" "true:0" "$(unfinished noisy-draft "$second")"
expect "a tag here and a published release: finished" "false:0" "$(unfinished published "$second")"
expect "a failed release lookup stops the run" ":1" "$(unfinished fail "$second")"
git -C "$repo" tag -d v1.2.3 > /dev/null
git -C "$repo" -c user.name=t -c user.email=t@t tag -a -m annotated v1.2.3 "$second"
expect "an annotated tag here counts as here" "true:0" "$(unfinished none "$second")"

last() {
    printf '%s\n' "$@" | bash "$here/last-release.sh"
}

expect "the newest x.y.z tag is the last release" "0.10.0" "$(last v0.1.0 v0.9.0 v0.10.0 v0.2.0)"
expect "tags that are not x.y.z are ignored" "0.1.0" "$(last vnext v1 v0.1.0 v0.2.0-rc.1 v0.3.0+b)"
expect "no release tag gives nothing" "" "$(last vnext other)"

changelog="$(mktemp)"
trap 'rm -f "$changelog"; rm -rf "$repo" "$ghstub"' EXIT
cat > "$changelog" <<'EOF'
# Changelog

## [Unreleased]

## [0.2.0] - 2026-12-01

### Added

- Two.

## [0.1.0] - 2026-11-30

- One.

## [0.0.9] - 2026-11-01

EOF

section() {
    out="$(bash "$here/changelog-section.sh" "$1" "$changelog" 2>/dev/null)"
    echo "$out:$?"
}

expect "a section is printed whole and alone" "$(printf '### Added\n\n- Two.'):0" "$(section 0.2.0)"
expect "the last section stops at the next heading" "- One.:0" "$(section 0.1.0)"
expect "a missing section fails" ":1" "$(section 0.3.0)"
expect "an empty section fails" ":1" "$(section 0.0.9)"
expect "a version is not matched by its prefix" ":1" "$(section 0.1)"

# publish-release.sh, against a stub `gh` that answers from a state
# directory per case. The stub checks each call's arguments as the script
# should give them, and logs every call that changes something in full, so
# a dropped flag, a wrong tag or a missing notes file changes the log a case
# expects. jq is required, by the script and the stub alike: without it the
# section fails rather than passing untested.
if ! command -v jq > /dev/null; then
    expect "jq is installed, to test publish-release.sh" "jq" "missing"
    exit 1
fi

stubs="$(mktemp -d)"
trap 'rm -f "$changelog"; rm -rf "$stubs" "$repo" "$ghstub"' EXIT
cat > "$stubs/gh" <<'STUB'
#!/usr/bin/env bash
# A stand-in for gh: the calls publish-release.sh makes, answered from
# $GH_STATE. A call in any other form fails, so a new or changed call
# cannot go untested. Markers in $GH_STATE make one call misbehave.
set -euo pipefail
s="$GH_STATE"
args="$*"
# Logged with the case's directory written as D, so a case can spell it.
log() { echo "${args//$s/D}" >> "$s/log"; }
bad() { echo "stub gh: unexpected call: $args" >&2; exit 2; }
save() { jq "$1" "$s/release.json" > "$s/tmp" && mv "$s/tmp" "$s/release.json"; }
# Asset objects for the files given, and any stray one a case adds.
assets() {
    { for f in "$@"; do basename "$f"; done; [ -f "$s/extra-asset" ] && cat "$s/extra-asset"; } |
        jq -R . | jq -s 'map({name: .})'
}
refs_at() { printf '[{"ref":"refs/tags/v1.2.3","object":{"type":"commit","sha":"%s"}}]' "$1"; }
case "$args" in
    "api repos/owner/repo/git/matching-refs/tags/v1.2.3")
        [ -f "$s/fail-refs" ] && { echo "HTTP 502" >&2; exit 1; }
        cat "$s/refs.json" 2>/dev/null || echo '[]' ;;
    "api repos/owner/repo/git/tags/"*" -q .object.sha")
        cat "$s/tag-$(basename "$2")" ;;
    "api repos/owner/repo/git/refs -f ref=refs/tags/v1.2.3 -f sha="*)
        log
        [ -f "$s/create-tag-lost" ] || refs_at "${6#sha=}" > "$s/refs.json"
        echo '{}' ;;
    "release view v1.2.3 --json isDraft,assets")
        [ -f "$s/fail-view" ] && { echo "HTTP 502: Bad Gateway" >&2; exit 1; }
        [ -f "$s/release.json" ] || { echo "release not found" >&2; exit 1; }
        cat "$s/release.json" ;;
    "release view v1.2.3 --json assets -q .assets[].name")
        # Newest first, as a listing may give them: the script sorts.
        jq -r '.assets[].name' "$s/release.json" | sort -r ;;
    "release create v1.2.3 "*" --draft --verify-tag --title v1.2.3 --notes-file "*)
        log
        files=(); for a in "${@:4}"; do [[ "$a" == --* ]] && break; files+=("$a"); done
        printf '{"isDraft":true,"assets":%s}' "$(assets "${files[@]}")" > "$s/release.json" ;;
    "release upload v1.2.3 "*)
        log
        save ".assets += $(assets "${@:4}")" ;;
    "release delete-asset v1.2.3 "*" --yes")
        log
        save "del(.assets[] | select(.name == \"$4\"))" ;;
    "release edit v1.2.3 --notes-file "*" --title v1.2.3")
        log ;;
    "release edit v1.2.3 --draft=false --latest")
        log
        save '.isDraft = false'
        [ -f "$s/moved-after-publish" ] && refs_at "$(cat "$s/moved-after-publish")" > "$s/refs.json"
        true ;;
    *) bad ;;
esac
STUB
chmod +x "$stubs/gh"

sha=1111111111111111111111111111111111111111
other=2222222222222222222222222222222222222222
# A fresh state, the release's files and notes; prints the state directory.
fresh() {
    local d; d="$(mktemp -d "$stubs/case.XXXX")"
    mkdir "$d/dist"
    touch "$d/dist/cuno.zip" "$d/dist/cuno.zip.sha256" "$d/dist/install.ps1"
    echo notes > "$d/notes.md"
    : > "$d/log"
    echo "$d"
}
ref() { printf '[{"ref":"refs/tags/v1.2.3","object":{"type":"%s","sha":"%s"}}]' "$1" "$2"; }
# The exit code, then the log, one changing call per line.
publish() {
    local d="$1"
    GH_STATE="$d" PATH="$stubs:$PATH" bash "$here/publish-release.sh" \
        v1.2.3 "$sha" owner/repo "$d/dist" "$d/notes.md" > /dev/null 2> "$d/err"
    echo "exit $?"
    cat "$d/log"
}
final() { jq -c '{isDraft, assets: [.assets[].name] | sort}' "$1/release.json" 2>/dev/null || echo none; }
files="D/dist/cuno.zip D/dist/cuno.zip.sha256 D/dist/install.ps1"
tag_here="api repos/owner/repo/git/refs -f ref=refs/tags/v1.2.3 -f sha=$sha"
create="release create v1.2.3 $files --draft --verify-tag --title v1.2.3 --notes-file D/notes.md"
publish_it="release edit v1.2.3 --draft=false --latest"
published='{"isDraft":false,"assets":["cuno.zip","cuno.zip.sha256","install.ps1"]}'

d="$(fresh)"
expect "no tag: tagged here, drafted with the files and notes, published" \
    "$(printf 'exit 0\n%s\n%s\n%s' "$tag_here" "$create" "$publish_it")" "$(publish "$d")"
expect "no tag: the release holds exactly the files" "$published" "$(final "$d")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
expect "a tag at this commit is kept" "$(printf 'exit 0\n%s\n%s' "$create" "$publish_it")" "$(publish "$d")"

d="$(fresh)"; ref tag abcdef > "$d/refs.json"; echo "$sha" > "$d/tag-abcdef"
expect "an annotated tag of this commit is accepted" \
    "$(printf 'exit 0\n%s\n%s' "$create" "$publish_it")" "$(publish "$d")"

d="$(fresh)"
printf '[{"ref":"refs/tags/v1.2.30","object":{"type":"commit","sha":"%s"}}]' "$other" > "$d/refs.json"
expect "a tag whose name only begins with this one's is not taken for it" \
    "$(printf 'exit 0\napi repos/owner/repo/git/refs -f ref=refs/tags/v1.2.3 -f sha=%s\n%s\n%s' "$sha" "$create" "$publish_it")" \
    "$(publish "$d")"

d="$(fresh)"; ref commit "$other" > "$d/refs.json"
expect "a tag at another commit stops the run, releasing nothing" "exit 1" "$(publish "$d")"
expect "a tag at another commit is named" "v1.2.3 points at $other, not $sha" "$(cat "$d/err")"

d="$(fresh)"; touch "$d/create-tag-lost"
expect "a tag that does not take stops the run" "$(printf 'exit 1\n%s' "$tag_here")" "$(publish "$d")"
expect "a tag that does not take is named" "v1.2.3 points at nothing, not $sha" "$(cat "$d/err")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
echo '{"isDraft":true,"assets":[{"name":"old.zip"},{"name":"old notes.txt"}]}' > "$d/release.json"
expect "a draft is emptied, filled, given its notes and published" \
    "$(printf 'exit 0\n%s\n%s\n%s\n%s\n%s' \
        "release delete-asset v1.2.3 old.zip --yes" \
        "release delete-asset v1.2.3 old notes.txt --yes" \
        "release upload v1.2.3 $files" \
        "release edit v1.2.3 --notes-file D/notes.md --title v1.2.3" \
        "$publish_it")" "$(publish "$d")"
expect "a draft ends with exactly the files" "$published" "$(final "$d")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
echo '{"isDraft":false,"assets":[{"name":"old.zip"}]}' > "$d/release.json"
expect "a published release stops the run and is not touched" "exit 1" "$(publish "$d")"
expect "a published release stays as it was" '{"isDraft":false,"assets":["old.zip"]}' "$(final "$d")"
expect "a published release is named" \
    "v1.2.3 is already published; nothing is changed, look at it by hand" "$(cat "$d/err")"

d="$(fresh)"; touch "$d/fail-refs"
expect "a failed tag lookup stops the run before anything is made" "exit 1" "$(publish "$d")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"; touch "$d/fail-view"
expect "a failed release lookup stops the run, creating nothing" "exit 1" "$(publish "$d")"
expect "a failed release lookup is named" \
    "could not look up release v1.2.3: HTTP 502: Bad Gateway" "$(cat "$d/err")"

d="$(fresh)"; rm "$d/dist/"*
expect "an empty dist/ stops the run before the tag is made" "exit 1" "$(publish "$d")"
expect "an empty dist/ is named" "$d/dist holds no files to attach" "$(cat "$d/err")"

d="$(fresh)"; echo stray.txt > "$d/extra-asset"
expect "a draft holding a file not in dist/ is not published" \
    "$(printf 'exit 1\n%s\n%s' "$tag_here" "$create")" "$(publish "$d")"
expect "that draft stays a draft" "true" "$(jq -r .isDraft "$d/release.json")"
expect "the files that differ are named" \
    "draft v1.2.3 holds [$(printf 'cuno.zip\ncuno.zip.sha256\ninstall.ps1\nstray.txt')], not [$(printf 'cuno.zip\ncuno.zip.sha256\ninstall.ps1')]" \
    "$(cat "$d/err")"

d="$(fresh)"; echo "$other" > "$d/moved-after-publish"
expect "a tag moved once the release is public fails the run" \
    "$(printf 'exit 1\n%s\n%s\n%s' "$tag_here" "$create" "$publish_it")" "$(publish "$d")"
expect "a tag moved once public is named" "v1.2.3 points at $other, not $sha" "$(cat "$d/err")"

exit "$failed"
