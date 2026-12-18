#include <cuno/test.h>

#include "counter.hpp"

// Each test makes its own Counter, so neither depends on which ran before
// it in the same process.
cuno_test("a new counter starts at zero") {
    Counter counter;
    cuno_check_eq(counter.total(), 0);
}

cuno_test("a counter adds what it is given") {
    Counter counter;
    counter.add(2);
    counter.add(3);
    cuno_check_eq(counter.total(), 5);
}
