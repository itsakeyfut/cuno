#!/bin/sh
# Installs cuno from its GitHub releases:
#
#   curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
#
# It puts cuno in <cuno home>/bin, writes <cuno home>/env, which puts that
# directory on PATH, and has ~/.profile, ~/.bashrc and ~/.zshenv read it.
# See docs/en/specs/distribution.md, "The shell one-liner (Linux and
# macOS)". Runs on any POSIX sh with the POSIX utilities, and needs besides
# them curl, tar (with gzip for -z), mktemp, and sha256sum or shasum.
#
# Options, for a saved copy or `curl ... | sh -s -- <options>`:
#   --version <x.y.z>   The version to install, x.y.z or a release candidate
#                       x.y.z-rc.n. The latest release when not given, which
#                       is never a candidate.
#   --releases <URL>    Where releases are fetched from: a company mirror, or
#                       a test's files. https:// or file:// only.

# Everything is in functions, called from a brace group at the end, so a
# download cut short under `curl | sh` runs nothing (see the last lines).

# `set -e` is left off on purpose: every step that can fail is checked
# where it runs, so the error names what failed, and `set -e` is silently
# ignored inside any function called from `if`, `!`, `&&` or `||`.
set -u

releases='https://github.com/itsakeyfut/cuno/releases'
version=''
tmp=''

# Every error goes through here. Some carry text from the server or from
# curl (a release's tag, curl's message), so control characters are
# replaced with `?` and no escape sequence reaches the terminal.
err() {
    printf 'error: %s\n' "$*" | tr '\001-\011\013-\037\177' '?' >&2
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

# Whether $1 is a version cuno releases: x.y.z or x.y.z-rc.n, numbers with
# no leading zero, n from 1 (docs/en/specs/distribution.md, "Versioning
# policy"). grep matches line by line, so a value holding a newline is
# refused before it can match on one of its lines.
is_version() {
    case "$1" in
        *'
'*) return 1 ;;
    esac
    printf '%s\n' "$1" |
        grep -Eqx '(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?'
}

# The tools the install needs that a system can lack: curl and tar, which
# minimal installs and containers often leave out, and sha256sum, or
# shasum -a 256 where there is none, so the checksum is never skipped.
# The rest (sed, grep, tr, cp, mv, ...) are in any POSIX system. Each is
# looked up on PATH before anything is downloaded or placed.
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

# Runs curl as cuno does (docs/en/specs/distribution.md, "Downloads"): `-q`
# first, where alone curl reads it, so the user's .curlrc cannot turn off
# certificate checks or redirect the download; https only (file:// for a
# test's or a mirror's files), TLS 1.2 at least, and the same limits on a
# connection that does not answer or a download that stalls. A failure
# names the URL and curl's own message.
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
# (.../releases/tag/v<x.y.z>), read from its Location header. The tag is
# held to the same rule as --version: it becomes part of every URL and
# file name that follows.
latest_version() {
    fetch "$releases/latest" -fsS -D "$tmp/headers" -o /dev/null
    location="$(tr -d '\r' < "$tmp/headers" | grep -i '^location:[[:space:]]*[^[:space:]]' | tail -n 1 |
        sed 's/^[^:]*:[[:space:]]*//; s/[[:space:]]*$//')"
    [ -n "$location" ] || err "$releases/latest did not redirect to a release"
    tag="${location##*/}"
    case "$tag" in
        v*) is_version "${tag#v}" ;;
        *) false ;;
    esac || err "the latest release's tag is not a version: $tag"
    version="${tag#v}"
}

# Downloads the release's tar.gz and checksum into $tmp, checks them, and
# unpacks cuno to $tmp/unpacked/cuno.
fetch_cuno() {
    # The archives released for a shell are x86_64 Linux's and arm64
    # macOS's; on anything else installing one would place a cuno that
    # cannot run.
    system="$(uname -s)"
    machine="$(uname -m)"
    case "$system $machine" in
        "Linux x86_64") target=x86_64-unknown-linux-musl ;;
        "Darwin arm64") target=aarch64-apple-darwin ;;
        *) err "cuno is released for x86_64 Linux and arm64 macOS, not $system $machine" ;;
    esac
    tarball="cuno-$version-$target.tar.gz"
    base="$releases/download/v$version"
    fetch "$base/$tarball" -fsSL -o "$tmp/$tarball"
    fetch "$base/$tarball.sha256" -fsSL -o "$tmp/$tarball.sha256"
    want="$(sed -n '1s/^[[:space:]]*\([^[:space:]]*\).*/\1/p' "$tmp/$tarball.sha256" | tr 'A-F' 'a-f')"
    have="$(cd "$tmp" && sum256 "$tarball" | sed 's/[[:space:]].*//')"
    if [ -z "$want" ] || [ "$want" != "$have" ]; then
        err "$tarball does not match its checksum"
    fi
    mkdir "$tmp/unpacked"
    if ! tar -xzf "$tmp/$tarball" -C "$tmp/unpacked" cuno 2> /dev/null; then
        err "$tarball holds no cuno"
    fi
    # A directory or a symbolic link named cuno is refused: -f follows a
    # link, so a link would pass it and be copied as whatever it points at
    # on this machine.
    if [ -L "$tmp/unpacked/cuno" ] || [ ! -f "$tmp/unpacked/cuno" ]; then
        err "cuno in $tarball is not a regular file"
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

# <home>/env: puts <home>/bin at the front of PATH unless an entry already
# names it. An empty or unset PATH gets no empty entry after it, which
# would mean the current directory.
write_env() {
    printf '%s\n' \
        '#!/bin/sh' \
        "# Puts $bin on PATH unless it is already there." \
        'case ":${PATH-}:" in' \
        "    *:\"$bin\":*) ;;" \
        "    *) export PATH=\"$bin\${PATH:+:\$PATH}\" ;;" \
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
    # The loop is the end of a pipeline, so it runs in a subshell, where
    # err's exit leaves only the loop: `|| exit 1` carries that failure
    # out to the script.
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
    # Each URL is the releases URL joined with `/`, so a trailing slash
    # would make `//` in the path, which a server or mirror need not read
    # as `/`. The home's trailing slashes are kept: see cuno_home.
    while [ "${releases%/}" != "$releases" ]; do
        releases="${releases%/}"
    done
    find_tools
    cuno_home
    if [ -n "$version" ]; then
        is_version "$version" || err "--version must be x.y.z or x.y.z-rc.n: $version"
    fi
    # Even with CUNO_HOME set, the profiles that read env are in HOME.
    [ -n "${HOME:-}" ] || err "HOME is not set"
    bin="$home/bin"
    if [ -e "$bin" ] && [ ! -d "$bin" ]; then
        err "$bin is not a directory"
    fi
    # mv onto a directory moves into it and succeeds, so a directory where
    # a file goes would be reported as installed with nothing in place.
    for file in "$bin/cuno" "$home/env"; do
        if [ -d "$file" ]; then
            err "$file is a directory"
        fi
    done

    trap cleanup EXIT
    # dash does not run the EXIT trap when a signal ends the script, so a
    # signal is turned into an exit, which does.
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

# The shell reads a brace group whole before running any of it, so a
# download cut short anywhere in these lines is a syntax error and runs
# nothing, where a bare last line cut to `main` would run main without
# its options. `exit` keeps anything after the group from running.
{
    main "$@"
    exit
}
# tmp
