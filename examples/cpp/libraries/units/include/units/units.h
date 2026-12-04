#pragma once

namespace units {

constexpr int cm_per_m = 100;

inline int to_cm(int meters) {
    return meters * cm_per_m;
}

} // namespace units
