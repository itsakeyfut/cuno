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

last() {
    printf '%s\n' "$@" | bash "$here/last-release.sh"
}

expect "the newest x.y.z tag is the last release" "0.10.0" "$(last v0.1.0 v0.9.0 v0.10.0 v0.2.0)"
expect "tags that are not x.y.z are ignored" "0.1.0" "$(last vnext v1 v0.1.0 v0.2.0-rc.1 v0.3.0+b)"
expect "no release tag gives nothing" "" "$(last vnext other)"

changelog="$(mktemp)"
trap 'rm -f "$changelog"' EXIT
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
# directory per case and logs what it was asked to change. jq is required,
# by the script and the stub alike: without it the section fails rather than
# passing untested.
if ! command -v jq > /dev/null; then
    expect "jq is installed, to test publish-release.sh" "jq" "missing"
    exit 1
fi

stubs="$(mktemp -d)"
trap 'rm -f "$changelog"; rm -rf "$stubs"' EXIT
cat > "$stubs/gh" <<'STUB'
#!/usr/bin/env bash
# A stand-in for gh: the calls publish-release.sh makes, answered from
# $GH_STATE. Anything else fails, so a new call cannot go untested.
set -euo pipefail
s="$GH_STATE"
log() { echo "$*" >> "$s/log"; }
release() { cat "$s/release.json"; }
save() { jq "$1" "$s/release.json" > "$s/tmp" && mv "$s/tmp" "$s/release.json"; }
names() { for f in "$@"; do case "$f" in --*) ;; *) basename "$f" ;; esac; done; }
assets() {
    local list
    list="$( (names "$@"; [ -f "$s/extra-asset" ] && cat "$s/extra-asset") | jq -R . | jq -s 'map({name: .})')"
    echo "$list"
}
case "$1 $2" in
    "api repos/owner/repo/git/matching-refs/tags/v1.2.3")
        [ -f "$s/fail-refs" ] && { echo "HTTP 502" >&2; exit 1; }
        cat "$s/refs.json" 2>/dev/null || echo '[]' ;;
    "api repos/owner/repo/git/tags/"*)
        cat "$s/tag-${2##*/}" ;;
    "api repos/owner/repo/git/refs")
        sha="${6#sha=}"
        log "create-tag $sha"
        printf '[{"ref":"refs/tags/v1.2.3","object":{"type":"commit","sha":"%s"}}]' "$sha" > "$s/refs.json"
        echo '{}' ;;
    "release view")
        [ -f "$s/release.json" ] || exit 1
        case " $* " in
            *" -q "*) jq -r '.assets[].name' "$s/release.json" ;;
            *) release ;;
        esac ;;
    "release create")
        shift 3
        files=(); while [ $# -gt 0 ] && [[ "$1" != --* ]]; do files+=("$1"); shift; done
        log "create-release"
        printf '{"isDraft":true,"assets":%s}' "$(assets "${files[@]}")" > "$s/release.json" ;;
    "release upload")
        shift 3
        log "upload"
        save ".assets += $(assets "$@")" ;;
    "release delete-asset")
        log "delete-asset $4"
        save "del(.assets[] | select(.name == \"$4\"))" ;;
    "release edit")
        if [ "$4" = "--draft=false" ]; then log "publish"; save '.isDraft = false'; else log "edit-notes"; fi ;;
    *)
        echo "stub gh: unexpected call: $*" >&2; exit 2 ;;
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
# The exit code, then the log, one call per line.
publish() {
    local d="$1"
    GH_STATE="$d" PATH="$stubs:$PATH" bash "$here/publish-release.sh" \
        v1.2.3 "$sha" owner/repo "$d/dist" "$d/notes.md" > /dev/null 2> "$d/err"
    echo "exit $?"
    cat "$d/log"
}
final() { jq -c '{isDraft, assets: [.assets[].name] | sort}' "$1/release.json" 2>/dev/null || echo none; }
published='{"isDraft":false,"assets":["cuno.zip","cuno.zip.sha256","install.ps1"]}'

d="$(fresh)"
expect "no tag: tagged here, drafted with the files, published" \
    "$(printf 'exit 0\ncreate-tag %s\ncreate-release\npublish' "$sha")" "$(publish "$d")"
expect "no tag: the release holds exactly the files" "$published" "$(final "$d")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
expect "a tag at this commit is kept" "$(printf 'exit 0\ncreate-release\npublish')" "$(publish "$d")"

d="$(fresh)"; ref tag abcdef > "$d/refs.json"; echo "$sha" > "$d/tag-abcdef"
expect "an annotated tag of this commit is accepted" "$(printf 'exit 0\ncreate-release\npublish')" "$(publish "$d")"

d="$(fresh)"; ref commit "$other" > "$d/refs.json"
expect "a tag at another commit stops the run, releasing nothing" "exit 1" "$(publish "$d")"
expect "a tag at another commit is named" "v1.2.3 points at $other, not $sha" "$(cat "$d/err")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
echo '{"isDraft":true,"assets":[{"name":"old.zip"}]}' > "$d/release.json"
expect "a draft is emptied, filled, given its notes and published" \
    "$(printf 'exit 0\ndelete-asset old.zip\nupload\nedit-notes\npublish')" "$(publish "$d")"
expect "a draft ends with exactly the files" "$published" "$(final "$d")"

d="$(fresh)"; ref commit "$sha" > "$d/refs.json"
echo '{"isDraft":false,"assets":[{"name":"old.zip"}]}' > "$d/release.json"
expect "a published release stops the run and is not touched" "exit 1" "$(publish "$d")"
expect "a published release stays as it was" '{"isDraft":false,"assets":["old.zip"]}' "$(final "$d")"

d="$(fresh)"; touch "$d/fail-refs"
expect "a failed tag lookup stops the run before anything is made" "exit 1" "$(publish "$d")"

d="$(fresh)"; echo stray.txt > "$d/extra-asset"
expect "a draft holding a file not in dist/ is not published" \
    "$(printf 'exit 1\ncreate-tag %s\ncreate-release' "$sha")" "$(publish "$d")"
expect "that draft stays a draft" "true" "$(jq -r .isDraft "$d/release.json")"

exit "$failed"
