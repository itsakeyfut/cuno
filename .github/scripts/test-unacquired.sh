#!/usr/bin/env bash
# Tests for unacquired.sh, from jobs recorded from real CI runs in
# fixtures/: run 52127813878 (Test (macos-15) never given a runner),
# 52130122450 (superseded by a newer push, its jobs cancelled after they
# started) and the run for the throwaway pull request #1144 (a failed test
# beside a macOS job never given a runner). Run by CI on every pull request.
#
# Mutations, each failing the case named:
# - count a cancelled job as never acquired whatever its runner and steps:
#   "jobs cancelled after they started are left"
# - let a failed job pass: "a failed test beside a job never given a runner
#   is left"
# - rerun with no job missing a runner: "a failed ci with no job missing a
#   runner is left"
# - drop the runner check, the steps check or the cancelled check alone: the
#   inline case for each fails
# - count a skipped job as a failure: "a skipped job beside one never given a
#   runner is rerun"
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

# unacquired.sh on stdin, as "<output>:<exit code>".
decide() {
    out="$(bash "$here/unacquired.sh" 2>&1)"
    echo "$out:$?"
}

expect "a macOS job never given a runner is rerun" \
    "rerun: Test (macos-15):0" "$(decide < "$here/fixtures/unacquired-rerun.json")"
expect "jobs cancelled after they started are left" \
    "leave: other jobs did not succeed: Test (macos-15) (cancelled), Test (windows-latest, examples) (cancelled), Test (windows-latest, project) (cancelled), Test (ubuntu-latest) (cancelled), Test (windows-latest, build) (cancelled):1" \
    "$(decide < "$here/fixtures/unacquired-started.json")"
expect "a failed test beside a job never given a runner is left" \
    "leave: other jobs did not succeed: Test (ubuntu-latest) (failure):1" \
    "$(decide < "$here/fixtures/unacquired-failed.json")"
expect "a failed ci with no job missing a runner is left" \
    "leave: no job went without a runner:1" \
    "$(decide <<< '[{"name":"fmt","conclusion":"success","runner_id":7,"steps":[{"name":"x","conclusion":"success"}]},{"name":"ci","conclusion":"failure","runner_id":8,"steps":[{"name":"y","conclusion":"failure"}]}]')"
# One job beside `ci`, as JSON: name, conclusion, runner id, step count.
job() {
    local steps="[]"
    [ "$4" -gt 0 ] && steps='[{"name":"s","conclusion":"cancelled"}]'
    printf '{"name":"%s","conclusion":"%s","runner_id":%s,"steps":%s}' "$1" "$2" "$3" "$steps"
}
ci='{"name":"ci","conclusion":"failure","runner_id":9,"steps":[{"name":"c","conclusion":"failure"}]}'
expect "a cancelled job that had a runner is left" \
    "leave: other jobs did not succeed: Test (cancelled):1" "$(decide <<< "[$(job Test cancelled 5 0),$ci]")"
expect "a cancelled job that ran steps is left" \
    "leave: other jobs did not succeed: Test (cancelled):1" "$(decide <<< "[$(job Test cancelled 0 1),$ci]")"
expect "a failed job with no runner is left" \
    "leave: other jobs did not succeed: Test (failure):1" "$(decide <<< "[$(job Test failure 0 0),$ci]")"
expect "a skipped job beside one never given a runner is rerun" \
    "rerun: Test:0" "$(decide <<< "[$(job Test cancelled 0 0),$(job lint skipped 0 0),$ci]")"
expect "a name's control characters are not printed" \
    "rerun: Test ::error::x:0" "$(decide <<< "[$(job 'Test\n::error::x' cancelled 0 0),$ci]")"
for input in '{"jobs":[]}' '[]' '' '[1]' '[{"name":"x"}]'; do
    expect "input that is not jobs is refused: $input" \
        "leave: the input is not an array of jobs:2" "$(decide <<< "$input")"
done

exit "$failed"
