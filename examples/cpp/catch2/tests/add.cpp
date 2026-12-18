#include <catch2/catch_test_macros.hpp>

#include "calc.hpp"

TEST_CASE("add adds two numbers") { REQUIRE(add(1, 2) == 3); }

TEST_CASE("add is commutative") { REQUIRE(add(2, 5) == add(5, 2)); }
