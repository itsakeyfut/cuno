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

# release-version.sh: the branch, the version, whether its own tag is an
# unfinished run, and the tags as stdin.
version() {
    local branch="$1" ver="$2" unfinished="$3"; shift 3
    out="$(printf '%s\n' "$@" | bash "$here/release-version.sh" "$branch" "$ver" "$unfinished" 2>/dev/null)"
    echo "$out:$?"
}

expect "a first candidate" "candidate:0" "$(version release-0.2.0 0.2.0-rc.1 false v0.1.0)"
expect "the next candidate" "candidate:0" "$(version release-0.2.0 0.2.0-rc.2 false v0.1.0 v0.2.0-rc.1)"
expect "candidates compare as numbers" "candidate:0" \
    "$(version release-0.2.0 0.2.0-rc.10 false v0.2.0-rc.9 v0.2.0-rc.2)"
# rc.10 sorts below rc.9 as text, so this case fails when they are compared
# as text, as the one above cannot.
expect "the candidate after rc.10 is rc.11, not rc.10" "candidate:0" \
    "$(version release-0.2.0 0.2.0-rc.11 false v0.2.0-rc.10 v0.2.0-rc.9)"
expect "a skipped candidate number fails" ":1" "$(version release-0.2.0 0.2.0-rc.3 false v0.2.0-rc.1)"
expect "a first candidate other than rc.1 fails" ":1" "$(version release-0.2.0 0.2.0-rc.2 false v0.1.0)"
expect "a candidate released again fails" ":1" "$(version release-0.2.0 0.2.0-rc.1 false v0.2.0-rc.1)"
expect "an unfinished candidate is released again" "candidate:0" \
    "$(version release-0.2.0 0.2.0-rc.1 true v0.2.0-rc.1)"
expect "a candidate after its final fails" ":1" "$(version release-0.2.0 0.2.0-rc.3 false v0.2.0-rc.2 v0.2.0)"
expect "a candidate below a final of its line fails" ":1" \
    "$(version release-0.2.1 0.2.1-rc.1 false v0.2.2)"
expect "a final after its candidates is the latest" "latest:0" \
    "$(version release-0.2.0 0.2.0 false v0.1.0 v0.2.0-rc.1 v0.2.0-rc.2)"
expect "a final with no candidate fails" ":1" "$(version release-0.2.0 0.2.0 false v0.1.0)"
expect "another version's candidate does not count" ":1" "$(version release-0.2.0 0.2.0 false v0.2.1-rc.1)"
expect "a final released again fails" ":1" "$(version release-0.2.0 0.2.0 false v0.2.0-rc.1 v0.2.0)"
expect "an unfinished final is released again, still the latest" "latest:0" \
    "$(version release-0.2.0 0.2.0 true v0.1.0 v0.2.0-rc.1 v0.2.0)"
expect "an older line's patch is a final, not the latest" "final:0" \
    "$(version release-0.2.1 0.2.1 false v0.2.0 v0.3.0 v0.2.1-rc.1)"
expect "a patch above every final is the latest" "latest:0" \
    "$(version release-0.3.1 0.3.1 false v0.2.0 v0.3.0 v0.3.1-rc.1)"
expect "finals compare as numbers" "latest:0" \
    "$(version release-0.10.0 0.10.0 false v0.9.0 v0.10.0-rc.1)"
expect "a lower patch in its line fails" ":1" "$(version release-0.2.1 0.2.1 false v0.2.10 v0.2.1-rc.1)"
expect "a version not of its branch fails" ":1" "$(version release-0.2.0 0.2.1-rc.1 false)"
expect "a branch not named release-<x.y.z> fails" ":1" "$(version main 0.2.0-rc.1 false)"
expect "a branch of a short version fails" ":1" "$(version release-0.2 0.2.0-rc.1 false)"
expect "a branch with a suffix fails" ":1" "$(version release-0.2.0-hotfix 0.2.0-rc.1 false)"
expect "a pre-release other than rc fails" ":1" "$(version release-0.2.0 0.2.0-beta.1 false)"
expect "rc.0 fails" ":1" "$(version release-0.2.0 0.2.0-rc.0 false)"
expect "a leading zero fails" ":1" "$(version release-0.2.0 0.2.0-rc.01 false)"
expect "build metadata fails" ":1" "$(version release-0.2.0 0.2.0+b1 false)"
expect "0.0.0 is never released" ":1" "$(version release-0.0.0 0.0.0-rc.1 false)"
expect "a part of ten digits fails, before bash's arithmetic overflows" ":1" \
    "$(version release-0.2.0 0.2.0-rc.1234567890 false)"
expect "a version part of ten digits fails" ":1" "$(version release-1234567890.0.0 1234567890.0.0-rc.1 false)"
expect "a final tag with a part of ten digits stops the run" ":1" \
    "$(version release-0.2.0 0.2.0-rc.1 false v0.0.9999999999)"
expect "a candidate tag of ten digits stops the run" ":1" \
    "$(version release-0.2.0 0.2.0-rc.1 false v0.2.0-rc.9999999999)"
expect "a leading zero in a tag is another form, ignored" "candidate:0" \
    "$(version release-0.2.0 0.2.0-rc.1 false v0.02.0 v0.2.0-rc.01)"
expect "tags of other forms are ignored" "candidate:0" \
    "$(version release-0.2.0 0.2.0-rc.1 false vnext v1 v0.2.0-beta.1 v0.02.0 v0.3.0+b)"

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

## [0.0.8] - 2026-10-01
   
	

EOF

section() {
    out="$(bash "$here/changelog-section.sh" "$1" "$changelog" 2>/dev/null)"
    echo "$out:$?"
}

expect "a section is printed whole and alone" "$(printf '### Added\n\n- Two.'):0" "$(section 0.2.0)"
expect "the last section stops at the next heading" "- One.:0" "$(section 0.1.0)"
expect "a missing section fails" ":1" "$(section 0.3.0)"
expect "an empty section fails" ":1" "$(section 0.0.9)"
expect "a section of spaces and tabs is empty" ":1" "$(section 0.0.8)"
expect "a version is not matched by its prefix" ":1" "$(section 0.1)"

# release-same-as-candidate.sh, in a scratch repository: the candidates
# tagged, then a final commit changing what a case gives. The manifests
# carry the version as the real ones do, quoted, in more than one place.
same="$(mktemp -d)"
trap 'rm -f "$changelog"; rm -rf "$repo" "$ghstub" "$same"' EXIT
g() { git -C "$same" -c user.name=t -c user.email=t@t "$@"; }
manifests() {
    # A longer version that merely begins with a candidate's stays as it is.
    printf 'version = "%s"\nx = { version = "%s" }\ny = "0.2.0-rc.100"\n' "$1" "$1" > "$same/Cargo.toml"
    printf 'name = "x"\nversion = "%s"\n' "$1" > "$same/Cargo.lock"
}
g init -q
manifests 0.2.0-rc.2; printf 'c\n' > "$same/CHANGELOG.md"; printf 's\n' > "$same/src.rs"
g add -A; g commit -q -m rc2; g tag v0.2.0-rc.2
manifests 0.2.0-rc.10; printf 's2\n' > "$same/src.rs"; g commit -q -am rc10; g tag v0.2.0-rc.10
manifests 0.2.0; printf 'c2\n' > "$same/CHANGELOG.md"
g commit -q -am final
same_as() {
    (cd "$same" && bash "$here/release-same-as-candidate.sh" "$1" "$(git rev-parse HEAD)" 2>/dev/null)
    echo "exit $?"
}
expect "a final changing only the version and changelog passes, against the last candidate by number, its exact version rewritten; that candidate is named" \
    "$(printf 'v0.2.0-rc.10\nexit 0')" "$(same_as 0.2.0)"
same_bad="$(cd "$same" && bash "$here/release-same-as-candidate.sh" 0.2.0 0000000000000000000000000000000000000000 2>&1)"
expect "a commit not in the repository is named, not read as no difference" \
    "0000000000000000000000000000000000000000 is not a commit in this repository" "$same_bad"
printf 'dep = "1"\n' >> "$same/Cargo.toml"; g commit -q -am new-dependency
expect "a final adding to Cargo.toml after its last candidate fails" "exit 1" "$(same_as 0.2.0)"
g reset -q --hard HEAD~1
printf 'checksum = "abc"\n' >> "$same/Cargo.lock"; g commit -q -am new-lock
expect "a final changing Cargo.lock after its last candidate fails" "exit 1" "$(same_as 0.2.0)"
g reset -q --hard HEAD~1
printf 's3\n' > "$same/src.rs"; g commit -q -am late-fix
expect "a final with a change after its last candidate fails" "exit 1" "$(same_as 0.2.0)"
expect "a final with no candidate fails" "exit 1" "$(same_as 0.3.0)"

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
trap 'rm -f "$changelog"; rm -rf "$stubs" "$repo" "$ghstub" "$same"' EXIT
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
    "release edit v1.2.3 --draft=false --latest" | "release edit v1.2.3 --draft=false --latest=false" | \
        "release edit v1.2.3 --draft=false --prerelease")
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
# The exit code, then the log, one changing call per line. The kind is
# `latest` unless given.
publish() {
    local d="$1" kind="${2:-latest}"
    GH_STATE="$d" PATH="$stubs:$PATH" bash "$here/publish-release.sh" \
        v1.2.3 "$sha" owner/repo "$d/dist" "$d/notes.md" "$kind" > /dev/null 2> "$d/err"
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

d="$(fresh)"
expect "a candidate is published as a pre-release" \
    "$(printf 'exit 0\n%s\n%s\n%s' "$tag_here" "$create" "release edit v1.2.3 --draft=false --prerelease")" \
    "$(publish "$d" candidate)"

d="$(fresh)"
expect "an older line's final is published as not the latest" \
    "$(printf 'exit 0\n%s\n%s\n%s' "$tag_here" "$create" "release edit v1.2.3 --draft=false --latest=false")" \
    "$(publish "$d" final)"

d="$(fresh)"
expect "an unknown kind stops the run before the tag is made" "exit 1" "$(publish "$d" nightly)"

# check-pinned-actions.sh: the repository's own workflows, then one file of
# a single `uses:` line each.
pinned() {
    local dir
    dir="$(mktemp -d)"
    printf 'jobs:\n  a:\n    steps:\n      - uses: %s\n' "$1" > "$dir/w.yml"
    bash "$here/check-pinned-actions.sh" "$dir" > /dev/null 2>&1
    echo "$?"
    rm -rf "$dir"
}
bash "$here/check-pinned-actions.sh" > /dev/null 2>&1
expect "every action this repository uses is pinned" "0" "$?"
expect "an action pinned to a commit passes" "0" \
    "$(pinned 'actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9 # v6.1.0')"
expect "a local action passes" "0" "$(pinned './.github/actions/llvm')"
expect "an action pinned to a tag fails" "1" "$(pinned 'actions/checkout@v7')"
expect "an action pinned to a short commit fails" "1" "$(pinned 'actions/cache@55cc834')"
expect "an action pinned to nothing fails" "1" "$(pinned 'actions/checkout')"
expect "a quoted pin passes" "0" "$(pinned '"actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9"')"
expect "an image pinned by digest passes" "0" \
    "$(pinned "docker://alpine@sha256:$(printf 'a%.0s' $(seq 64))")"
expect "an image pinned by tag fails" "1" "$(pinned 'docker://alpine:3')"
expect "a local action outside .github/actions fails" "1" "$(pinned './elsewhere')"
# Forms of the key the first version of the check did not see.
flow() {
    local dir
    dir="$(mktemp -d)"
    printf 'jobs:\n  a:\n    steps:\n      %s\n' "$1" > "$dir/w.yml"
    bash "$here/check-pinned-actions.sh" "$dir" > /dev/null 2>&1
    echo "$?"
    rm -rf "$dir"
}
expect "a tag in a flow mapping fails" "1" "$(flow '- { uses: actions/checkout@v7 }')"
expect "a tag after another key in a flow mapping fails" "1" \
    "$(flow '- {name: x, uses: actions/checkout@v7}')"
expect "a tag under a quoted key fails" "1" "$(flow '- "uses": actions/checkout@v7')"
expect "a pin written in a comment does not stand in for a tag" "1" \
    "$(flow '- uses: actions/checkout@v7 # uses: actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9')"
expect "a local action climbing out of .github/actions fails" "1" \
    "$(flow '- uses: ./.github/actions/../../x')"
expect "a pin inside another value does not stand in for a tag" "1" \
    "$(flow '- {name: "reuses: a@55cc8345863c7cc4c66a329aec7e433d2d1c52a9", uses: actions/checkout@v7}')"
# release.yml: nothing in the job holding the credentials builds a tool
# from source (docs/en/specs/distribution.md, "Release process"):
# release-plz is its checked release binary, not release-plz/action, which
# installs it with cargo-binstall and its compile fallback.
release_yml="$here/../workflows/release.yml"
builds=$(grep -cE 'release-plz/action|cargo-binstall|cargo binstall|cargo install' "$release_yml")
expect "the release job installs no tool by building it" "0" "$builds"
expect "release-plz is checked against its SHA-256 before it runs" "1" \
    "$(grep -c 'sha256sum --check' "$release_yml")"
# And the check stops the step: it comes before the binary is extracted,
# and nothing lets a failed check go on.
check_line="$(grep -n 'sha256sum --check' "$release_yml" | cut -d: -f1)"
extract_line="$(grep -n 'tar -xzf' "$release_yml" | cut -d: -f1)"
expect "release-plz is checked before it is extracted" "yes" \
    "$([ -n "$check_line" ] && [ -n "$extract_line" ] && [ "$check_line" -lt "$extract_line" ] && echo yes || echo no)"
expect "a failed check is not let through" "0" \
    "$(grep 'sha256sum --check' "$release_yml" | grep -cE '\|\||; *true|set \+e')"
empty="$(mktemp -d)"
bash "$here/check-pinned-actions.sh" "$empty" > /dev/null 2>&1
expect "a directory with no workflow fails" "1" "$?"
bash "$here/check-pinned-actions.sh" "$empty/missing" > /dev/null 2>&1
expect "a missing directory fails" "1" "$?"
rm -rf "$empty"

# install.sh, run by sh (dash on Ubuntu) as a user would, against a fake
# release served from a directory through `--releases file://...`, with
# HOME, CUNO_HOME and TMPDIR in a scratch directory per case. 1.2.3 is a
# good release; 1.2.4 holds the same tar.gz under a checksum of other bytes.
install_sh_path="$here/../../install.sh"
inst_rel="$(mktemp -d)"
inst_stage="$(mktemp -d)"
touch "$inst_stage/README.md" "$inst_stage/LICENSE-MIT" "$inst_stage/LICENSE-APACHE"
for v in 1.2.3 1.2.4; do
    mkdir -p "$inst_rel/download/v$v"
    printf '#!/bin/sh\necho "fake cuno %s"\n' "$v" > "$inst_stage/cuno"
    chmod 755 "$inst_stage/cuno"
    tar -czf "$inst_rel/download/v$v/cuno-$v-x86_64-unknown-linux-musl.tar.gz" \
        -C "$inst_stage" cuno README.md LICENSE-MIT LICENSE-APACHE
    (cd "$inst_rel/download/v$v" && sha256sum "cuno-$v-x86_64-unknown-linux-musl.tar.gz" \
        > "cuno-$v-x86_64-unknown-linux-musl.tar.gz.sha256")
done
printf '%s  cuno-1.2.4-x86_64-unknown-linux-musl.tar.gz\n' "$(printf 'other' | sha256sum | cut -d' ' -f1)" \
    > "$inst_rel/download/v1.2.4/cuno-1.2.4-x86_64-unknown-linux-musl.tar.gz.sha256"
rm -rf "$inst_stage"
# A scratch directory: a home with a ~/.profile, and a ~/.bashrc whose last
# line has no newline; no ~/.zshenv.
inst_case() {
    local d
    d="$(mktemp -d)"
    mkdir "$d/home" "$d/tmp"
    printf 'export X=1\n' > "$d/home/.profile"
    printf 'alias x=y' > "$d/home/.bashrc"
    echo "$d"
}
# Runs install.sh in a scratch directory with the options given, its
# stdout and stderr kept there.
inst_run() {
    local d="$1"; shift
    HOME="$d/home" CUNO_HOME="$d/cuno" TMPDIR="$d/tmp" sh "$install_sh_path" "$@" > "$d/out" 2> "$d/err"
    echo "exit $?"
}
# What a scratch directory holds once a run has failed: no cuno, no env,
# the profiles as inst_case wrote them, and no temporary directory left.
inst_untouched() {
    local d="$1"
    [ ! -e "$d/cuno/bin/cuno" ] && [ ! -e "$d/cuno/env" ] &&
        [ "$(cat "$d/home/.profile")" = "export X=1" ] &&
        [ "$(cat "$d/home/.bashrc")" = "alias x=y" ] && [ ! -e "$d/home/.zshenv" ] &&
        [ -z "$(ls -A "$d/tmp")" ] && echo untouched || echo changed
}

d="$(inst_case)"
got="$(HOME="$d/home" CUNO_HOME="$d/cuno" TMPDIR="$d/tmp" \
    sh -s -- --version 1.2.3 --releases "file://$inst_rel/" < "$install_sh_path" > "$d/out" 2> "$d/err"; echo "exit $?")"
expect "install.sh piped to sh -s installs the version asked for" "exit 0" "$got"
expect "cuno is placed in <home>/bin" "fake cuno 1.2.3" "$("$d/cuno/bin/cuno" 2>&1)"
expect "env puts <home>/bin on PATH, once however often it is read" "$d/cuno/bin/cuno|$d/cuno/bin:/usr/bin:/bin" \
    "$(env -i PATH=/usr/bin:/bin sh -c '. "$1/env"; . "$1/env"; echo "$(command -v cuno)|$PATH"' sh "$d/cuno")"
expect "~/.profile reads env" "$(printf 'export X=1\n. "%s/env"' "$d/cuno")" "$(cat "$d/home/.profile")"
expect "a ~/.bashrc with no last newline reads env on a line of its own" \
    "$(printf 'alias x=y\n. "%s/env"' "$d/cuno")" "$(cat "$d/home/.bashrc")"
expect "a ~/.zshenv that does not exist is not made" "absent" "$([ -e "$d/home/.zshenv" ] && echo present || echo absent)"
expect "install.sh says what it did" \
    "$(printf 'Added . "%s/env" to %s/home/.profile\nAdded . "%s/env" to %s/home/.bashrc\nInstalled cuno 1.2.3 to %s/cuno/bin/cuno\nOpen a new terminal to use cuno.' \
        "$d/cuno" "$d" "$d/cuno" "$d" "$d")" "$(cat "$d/out")"
expect "the temporary directory is removed" "" "$(ls -A "$d/tmp")"
# Guards appending the profile line on every run: with that mutation each
# profile holds the line twice.
expect "install.sh run again succeeds" "exit 0" "$(inst_run "$d" --version 1.2.3 --releases "file://$inst_rel")"
expect "install.sh run again adds the line to no profile a second time" "1 1" \
    "$(grep -cxF ". \"$d/cuno/env\"" "$d/home/.profile") $(grep -cxF ". \"$d/cuno/env\"" "$d/home/.bashrc")"
# Guards skipping the checksum: with that mutation 1.2.4 is installed over
# 1.2.3. Then a fresh home, where it must place nothing at all.
expect "a tar.gz that does not match its checksum fails" "exit 1" \
    "$(inst_run "$d" --version 1.2.4 --releases "file://$inst_rel")"
expect "a checksum mismatch leaves the installed cuno as it was" "fake cuno 1.2.3" "$("$d/cuno/bin/cuno" 2>&1)"
expect "a checksum mismatch is named" \
    "error: cuno-1.2.4-x86_64-unknown-linux-musl.tar.gz does not match its checksum" "$(cat "$d/err")"
rm -rf "$d"
d="$(inst_case)"
expect "a checksum mismatch in a fresh home fails" "exit 1" "$(inst_run "$d" --version 1.2.4 --releases "file://$inst_rel")"
expect "a checksum mismatch places nothing and changes no profile" "untouched" "$(inst_untouched "$d")"
rm -rf "$d"
# Guards accepting any URL scheme: with that mutation curl is asked for an
# http:// URL and its own refusal is the error.
d="$(inst_case)"
expect "an http:// releases URL is refused" "exit 1" "$(inst_run "$d" --version 1.2.3 --releases "http://127.0.0.1:9/r")"
expect "an http:// releases URL is named" \
    "error: --releases must be an https:// or file:// URL: http://127.0.0.1:9/r" "$(cat "$d/err")"
expect "a refused releases URL places nothing" "untouched" "$(inst_untouched "$d")"
rm -rf "$d"
d="$(inst_case)"
expect "a relative CUNO_HOME is refused" "exit 1" \
    "$(HOME="$d/home" CUNO_HOME=rel TMPDIR="$d/tmp" sh "$install_sh_path" --version 1.2.3 --releases "file://$inst_rel" > "$d/out" 2> "$d/err"; echo "exit $?")"
expect "a relative CUNO_HOME is named" "error: CUNO_HOME must be an absolute path: rel" "$(cat "$d/err")"
rm -rf "$d"
# The profile line names the cuno home as cuno spells it, which is the only
# line `cuno self uninstall` removes: CUNO_HOME as written, trailing and
# doubled slashes kept; ~/.cuno joined with no second slash when HOME ends
# in one (as Rust's Path::join does). Guards normalising the home in
# install.sh: with trailing slashes stripped, or "$HOME/.cuno" written
# whatever HOME ends in, these lines differ.
d="$(inst_case)"
expect "a CUNO_HOME ending in / installs" "exit 0" \
    "$(HOME="$d/home" CUNO_HOME="$d//cuno/" TMPDIR="$d/tmp" sh "$install_sh_path" --version 1.2.3 --releases "file://$inst_rel" > "$d/out" 2> "$d/err"; echo "exit $?")"
expect "a CUNO_HOME ending in / is named in the profile line as written" \
    "$(printf 'export X=1\n. "%s//cuno//env"' "$d")" "$(cat "$d/home/.profile")"
rm -rf "$d"
d="$(inst_case)"
expect "a HOME ending in / installs to its .cuno" "exit 0" \
    "$(env -u CUNO_HOME HOME="$d/home/" TMPDIR="$d/tmp" sh "$install_sh_path" --version 1.2.3 --releases "file://$inst_rel" > "$d/out" 2> "$d/err"; echo "exit $?")"
expect "a HOME ending in / gives ~/.cuno with one slash in the profile line" \
    "$(printf 'export X=1\n. "%s/home/.cuno/env"' "$d")" "$(cat "$d/home/.profile")"
rm -rf "$d"
# Guards dropping the tool check: with no sha256sum or shasum on PATH, the
# missing tool is named before anything is downloaded.
d="$(inst_case)"
mkdir "$d/tools"
for t in curl tar gzip mktemp rm mkdir cp mv chmod grep sed tr tail cat cut; do
    ln -s "$(command -v "$t")" "$d/tools/$t"
done
expect "no sha256sum or shasum fails" "exit 1" \
    "$(PATH="$d/tools" HOME="$d/home" CUNO_HOME="$d/cuno" TMPDIR="$d/tmp" /bin/sh "$install_sh_path" --version 1.2.3 --releases "file://$inst_rel" > "$d/out" 2> "$d/err"; echo "exit $?")"
expect "no sha256sum or shasum is named" \
    "error: neither sha256sum nor shasum is on PATH: install one with your distribution's packages" "$(cat "$d/err")"
expect "no sha256sum or shasum places nothing" "untouched" "$(inst_untouched "$d")"
rm -rf "$d" "$inst_rel"

exit "$failed"
