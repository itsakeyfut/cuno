#!/usr/bin/env bash
# Whether a failed CI run is to be rerun because GitHub never gave one of
# its jobs a runner (docs/en/specs/architecture.md, "Testing cuno itself").
#
# Reads the `jobs` array of GET /repos/{owner}/{repo}/actions/runs/{id}/jobs
# on stdin. Prints "rerun: <jobs>" and exits 0 when every job that did not
# succeed (or was not skipped) is either never acquired or `ci`, which fails
# because of them, and at least one was never acquired. Prints
# "leave: <reason>" and exits 1 otherwise, and exits 2 on input it cannot
# read.
#
# A job was never acquired when it was cancelled with no runner and no step:
# a job cancelled after it started, as in a run superseded by a newer push,
# has a runner and steps.
set -uo pipefail

if ! jobs=$(jq -c 'if type == "array" then . else error("not an array") end' 2>/dev/null); then
    echo "leave: the jobs are not a JSON array" >&2
    exit 2
fi

unacquired=$(jq -r '[.[] | select(.conclusion == "cancelled" and .runner_id == 0 and (.steps | length) == 0) | .name] | join(", ")' <<< "$jobs")
others=$(jq -r '[.[] | select(.conclusion != "success" and .conclusion != "skipped")
    | select((.conclusion == "cancelled" and .runner_id == 0 and (.steps | length) == 0) | not)
    | select(.name != "ci")
    | "\(.name) (\(.conclusion))"] | join(", ")' <<< "$jobs")

if [ -n "$others" ]; then
    echo "leave: other jobs did not succeed: $others"
    exit 1
fi
if [ -z "$unacquired" ]; then
    echo "leave: no job went without a runner"
    exit 1
fi
echo "rerun: $unacquired"
