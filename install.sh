#!/bin/sh
# Installs cuno from its GitHub releases:
#
#   curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
#
# It puts cuno in <cuno home>/bin, writes <cuno home>/env, which puts that
# directory on PATH, and has ~/.profile, ~/.bashrc and ~/.zshenv read it.
# See docs/en/specs/distribution.md, "Shell one-liner (Linux)". Runs on any
# POSIX sh.
#
# Options, for a saved copy or `curl ... | sh -s -- <options>`:
#   --version <x.y.z>   The version to install, x.y.z or a release candidate
#                       x.y.z-rc.n. The latest release when not given, which
#                       is never a candidate.
#   --releases <URL>    Where releases are fetched from: a company mirror, or
#                       a test's files. https:// or file:// only.

# Everything is in functions, called on the last line, so a download cut
# short under `curl | sh` runs nothing.

set -u

releases='https://github.com/itsakeyfut/cuno/releases'
version=''
tmp=''

err() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

cleanup() {
    if [ -n "$tmp" ]; then
        rm -rf "$tmp"
    fi
}

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --version)
                [ $# -ge 2 ] || err "--version needs a value"
                version="$2"
                shift 2
                ;;
            --releases)
                [ $# -ge 2 ] || err "--releases needs a value"
                releases="$2"
                shift 2
                ;;
            *)
                err "unknown option: $1 (expected --version <x.y.z> or --releases <URL>)"
                ;;
        esac
    done
}

# Every tool the install needs, from PATH, before anything is placed.
# sha256sum, or shasum -a 256 where there is none: the checksum is never
# skipped.
find_tools() {
    for tool in curl tar; do
        command -v "$tool" > /dev/null 2>&1 || err "$tool is not on PATH: install it with your distribution's packages"
    done
    if command -v sha256sum > /dev/null 2>&1; then
        sha256='sha256sum'
    elif command -v shasum > /dev/null 2>&1; then
        sha256='shasum'
    else
        err "neither sha256sum nor shasum is on PATH: install one with your distribution's packages"
    fi
}

# `CUNO_HOME` when set, which must be absolute as cuno requires, otherwise
# ~/.cuno (docs/en/specs/distribution.md, "cuno home directory"). Spelled
# exactly as cuno spells it, since `cuno self uninstall` removes the
# profile line only as `. "<home>/env"` with that spelling: `CUNO_HOME` as
# written, slashes and all, and `.cuno` joined to `HOME` with no second
# slash when `HOME` ends in one.
cuno_home() {
    if [ -n "${CUNO_HOME:-}" ]; then
        home="$CUNO_HOME"
        case "$home" in
            /*) ;;
            *) err "CUNO_HOME must be an absolute path: $home" ;;
        esac
    else
        [ -n "${HOME:-}" ] || err "HOME is not set"
        case "$HOME" in
            */) home="$HOME.cuno" ;;
            *) home="$HOME/.cuno" ;;
        esac
    fi
    # The home is written inside double quotes in env and in the profile
    # line, where these characters would change what the shell reads.
    case "$home" in
        *'"'* | *'$'* | *'`'* | *'\'* | *'
'*)
            err "the cuno home cannot hold \", \$, \`, \\ or a newline: $home"
            ;;
    esac
}

# Runs curl as cuno does: `-q` first, where alone curl reads it, so the
# user's .curlrc cannot turn off certificate checks or redirect the
# download; https only (file:// for a test's or a mirror's files), TLS 1.2
# at least, and the same limits on a connection that does not answer or a
# download that stalls. A failure names the URL and curl's own message.
fetch() {
    url="$1"
    shift
    if ! curl -q --proto '=https,file' --proto-redir '=https' --tlsv1.2 \
        --connect-timeout 30 --speed-limit 1 --speed-time 30 \
        "$@" "$url" 2> "$tmp/curl-err"; then
        why="$(grep '^curl: ' "$tmp/curl-err" | tail -n 1)"
        err "cannot download $url: $why"
    fi
}

# The SHA-256 of a file, as sha256sum prints it.
sum256() {
    if [ "$sha256" = sha256sum ]; then
        sha256sum "$1"
    else
        shasum -a 256 "$1"
    fi
}

# The latest version, from where `<releases>/latest` redirects to
# (.../releases/tag/v<x.y.z>), read from its Location header.
latest_version() {
    fetch "$releases/latest" -fsS -D "$tmp/headers" -o /dev/null
    location="$(tr -d '\r' < "$tmp/headers" | grep -i '^location:[[:space:]]*[^[:space:]]' | tail -n 1 |
        sed 's/^[^:]*:[[:space:]]*//; s/[[:space:]]*$//')"
    [ -n "$location" ] || err "$releases/latest did not redirect to a release"
    tag="${location##*/}"
    printf '%s\n' "$tag" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+' || err "the latest release's tag is not a version: $tag"
    version="${tag#v}"
}

# Downloads the release's tar.gz and checksum into $tmp, checks them, and
# unpacks cuno to $tmp/unpacked/cuno.
fetch_cuno() {
    tarball="cuno-$version-x86_64-unknown-linux-musl.tar.gz"
    base="$releases/download/v$version"
    fetch "$base/$tarball" -fsSL -o "$tmp/$tarball"
    fetch "$base/$tarball.sha256" -fsSL -o "$tmp/$tarball.sha256"
    want="$(sed -n '1s/^[[:space:]]*\([^[:space:]]*\).*/\1/p' "$tmp/$tarball.sha256" | tr 'A-F' 'a-f')"
    have="$(cd "$tmp" && sum256 "$tarball" | sed 's/[[:space:]].*//')"
    if [ -z "$want" ] || [ "$want" != "$have" ]; then
        err "$tarball does not match its checksum"
    fi
    mkdir "$tmp/unpacked"
    if ! tar -xzf "$tmp/$tarball" -C "$tmp/unpacked" cuno 2> /dev/null || [ ! -f "$tmp/unpacked/cuno" ]; then
        err "$tarball holds no cuno"
    fi
}

# The profile files that exist, each of which must be writable before
# anything is placed, so a failure there changes nothing.
find_profiles() {
    profiles=''
    for profile in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.zshenv"; do
        if [ -f "$profile" ]; then
            [ -w "$profile" ] || err "cannot write $profile"
            profiles="$profiles$profile
"
        fi
    done
}

# <home>/env: puts <home>/bin on PATH unless an entry already names it.
write_env() {
    printf '%s\n' \
        '#!/bin/sh' \
        "# Puts $bin on PATH unless it is already there." \
        'case ":${PATH}:" in' \
        "    *:\"$bin\":*) ;;" \
        "    *) export PATH=\"$bin:\$PATH\" ;;" \
        'esac' > "$tmp/env" || err "cannot write $tmp/env"
    mv -f "$tmp/env" "$home/env" || err "cannot write $home/env"
}

# Puts the unpacked cuno at $bin/cuno. It is copied beside the old one and
# renamed over it, so a failure leaves the old one as it was, and a running
# cuno keeps the file it was started from.
place_cuno() {
    new="$bin/.cuno.new.$$"
    if ! cp "$tmp/unpacked/cuno" "$new" || ! chmod 755 "$new" || ! mv -f "$new" "$bin/cuno"; then
        rm -f "$new"
        err "cannot write $bin/cuno"
    fi
}

# Adds the line reading env to each profile that exists, once: a profile
# already holding it is left alone. `cuno self uninstall` removes exactly
# this line.
add_profile_lines() {
    line=". \"$home/env\""
    if [ -z "$profiles" ]; then
        echo "None of ~/.profile, ~/.bashrc and ~/.zshenv exists; add this line to your shell's startup file:"
        echo "    $line"
        return
    fi
    printf '%s' "$profiles" | while IFS= read -r profile; do
        if grep -qxF "$line" "$profile"; then
            echo "$profile already reads $home/env"
        else
            # A last line with no newline would be joined to this one.
            if [ -n "$(tail -c 1 "$profile")" ]; then
                printf '\n' >> "$profile" || err "cannot write $profile"
            fi
            printf '%s\n' "$line" >> "$profile" || err "cannot write $profile"
            echo "Added $line to $profile"
        fi
    done || exit 1
}

main() {
    parse_args "$@"
    case "$releases" in
        https://* | file://*) ;;
        *) err "--releases must be an https:// or file:// URL: $releases" ;;
    esac
    while [ "${releases%/}" != "$releases" ]; do
        releases="${releases%/}"
    done
    find_tools
    cuno_home
    if [ -n "$version" ]; then
        case "$version" in
            *'
'*) err "--version must be x.y.z or x.y.z-rc.n: $version" ;;
        esac
        printf '%s\n' "$version" |
            grep -Eqx '(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?' ||
            err "--version must be x.y.z or x.y.z-rc.n: $version"
    fi
    [ -n "${HOME:-}" ] || err "HOME is not set"
    bin="$home/bin"
    if [ -e "$bin" ] && [ ! -d "$bin" ]; then
        err "$bin is not a directory"
    fi

    trap cleanup EXIT
    trap 'exit 1' HUP INT TERM
    tmp="$(mktemp -d "${TMPDIR:-/tmp}/cuno-install.XXXXXX")" || err "cannot create a temporary directory"

    if [ -z "$version" ]; then
        latest_version
    fi
    fetch_cuno
    find_profiles
    mkdir -p "$bin" || err "cannot create $bin"
    write_env
    place_cuno
    add_profile_lines
    echo "Installed cuno $version to $bin/cuno"
    echo 'Open a new terminal to use cuno.'
}

main "$@"
