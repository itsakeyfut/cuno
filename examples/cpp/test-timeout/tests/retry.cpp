#include <cuno/test.h>

#include "retry.hpp"

cuno_test("retry stops at the first success") {
    int calls = 0;
    cuno_check_eq(retry([&] { return ++calls == 2; }), 2);
}

cuno_test("retry gives up after the last attempt") {
    cuno_check_eq(retry([] { return false; }), 0);
}
