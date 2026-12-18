// An integration test: it uses the package the way main.cpp does, through
// its header, and is its own test executable.
#include <cuno/test.h>

#include "text.hpp"

cuno_test("trim keeps the spaces inside") {
    auto trimmed = trim("  one comfortable tool  ");
    cuno_require_eq(trimmed.size(), std::size_t{20});
    cuno_check_eq(trimmed, "one comfortable tool");
}
