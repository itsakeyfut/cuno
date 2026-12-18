#include <catch2/catch_test_macros.hpp>

#include <cuno/test.h>

#include "calc.hpp"

TEST_CASE("add adds two numbers") { REQUIRE(add(1, 2) == 3); }

TEST_CASE("add is commutative") { REQUIRE(add(2, 5) == add(5, 2)); }

// A cuno test in the same file: cuno runs it from a test executable of its
// own, beside the framework's tests.
cuno_test("add of zero keeps the other side") { cuno_check_eq(add(0, 4), 4); }
