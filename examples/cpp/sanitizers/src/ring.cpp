#include "ring.hpp"

Ring::Ring(std::size_t size) : values_(size, 0) {}

void Ring::push(int value) {
    values_[next_] = value;
    next_ = (next_ + 1) % values_.size();
}

int Ring::sum() const {
    int total = 0;
    for (int value : values_) {
        total += value;
    }
    return total;
}

#ifdef CUNO_TEST
#include <cuno/test.h>

cuno_test("the ring keeps the last values") {
    Ring ring(3);
    for (int value = 1; value <= 5; value++) {
        ring.push(value);
    }
    cuno_check_eq(ring.sum(), 3 + 4 + 5);
}
#endif
