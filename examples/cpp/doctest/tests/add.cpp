#include <doctest/doctest.h>

#include <cuno/test.h>

#include "calc.hpp"

TEST_CASE("add adds two numbers") { CHECK(add(1, 2) == 3); }

TEST_CASE("add is commutative") { CHECK(add(2, 5) == add(5, 2)); }

// A cuno test in the same file: cuno runs it from a test executable of its
// own, beside doctest's tests.
cuno_test("add of zero keeps the other side") { cuno_check_eq(add(0, 4), 4); }
