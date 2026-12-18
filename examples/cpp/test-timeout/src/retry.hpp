#pragma once

// How many attempts `retry` makes before giving up.
constexpr int max_attempts = 3;

// Calls `attempt` until it returns true, at most `max_attempts` times, and
// returns how many calls it took, or 0 if none succeeded.
template <typename F> int retry(F attempt) {
    for (int n = 1; n <= max_attempts; n++) {
        if (attempt()) {
            return n;
        }
    }
    return 0;
}
