#!/usr/bin/env bash
# Every action a workflow or a local action uses is pinned to a full
# commit SHA, or is a local action (./...): a tag can be moved to other
# code after it was reviewed, a commit cannot.
#
#   bash check-pinned-actions.sh [dir...]
#
# Prints each `uses:` line that is not pinned, as file:line, and exits 1
# if there is one. With no dir, checks .github/workflows and
# .github/actions under the repository root.
set -uo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
if [ "$#" -eq 0 ]; then
    set -- "$root/.github/workflows" "$root/.github/actions"
fi

bad=0
while IFS= read -r file; do
    # One file at a time, so a path's own `:` (a Windows drive) never
    # meets grep's `line:text`.
    while IFS= read -r hit; do
        line="${hit%%:*}"
        action="$(printf '%s' "${hit#*:}" | sed -E 's/^[[:space:]-]*uses:[[:space:]]*//; s/[[:space:]].*$//')"
        case "$action" in
            ./*) continue ;;
        esac
        if ! printf '%s' "$action" | grep -Eq '@[0-9a-f]{40}$'; then
            echo "$file:$line: $action is not pinned to a commit SHA"
            bad=1
        fi
    done < <(grep -nE '^[[:space:]-]*uses:' "$file")
done < <(find "$@" -type f \( -name '*.yml' -o -name '*.yaml' \) 2>/dev/null | sort)

exit "$bad"
