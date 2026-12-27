#!/usr/bin/env bash
# Whether a failed CI run is to be rerun because GitHub never gave one of
# its jobs a runner (docs/en/specs/architecture.md, "Testing cuno itself").
#
# Reads the `jobs` array of GET /repos/{owner}/{repo}/actions/runs/{id}/jobs
# on stdin. Prints "rerun: <jobs>" and exits 0 when every job that did not
# succeed and was not skipped is either never acquired or `ci`, which fails
# because of them, and at least one was never acquired. Prints
# "leave: <reason>" and exits 1 otherwise. Input that is not an array of
# jobs, each with a name, a conclusion, a runner id and steps, exits 2.
# Job names are printed with control characters replaced, so a name cannot
# start a line the runner reads as a workflow command.
#
# A job was never acquired when it was cancelled with no runner and no step:
# a job cancelled after it started, as in a run superseded by a newer push,
# has a runner and steps.
set -uo pipefail

valid='type == "array" and length > 0 and all(.[]; type == "object"
    and (.name | type) == "string" and has("conclusion")
    and (.runner_id | type) == "number" and (.steps | type) == "array")'
if ! jobs=$(jq -c "if $valid then . else error(\"not jobs\") end" 2>/dev/null) || [ -z "$jobs" ]; then
    echo "leave: the input is not an array of jobs" >&2
    exit 2
fi
jobs=$(jq -c 'map(.name |= gsub("[\u0001-\u001f\u007f]"; " "))' <<< "$jobs")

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
