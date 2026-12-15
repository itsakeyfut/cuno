#include <catch2/catch_session.hpp>
#include <catch2/catch_test_macros.hpp>

namespace {

int add(int a, int b) { return a + b; }

} // namespace

TEST_CASE("add adds two numbers") { REQUIRE(add(1, 2) == 3); }

TEST_CASE("add is commutative") { REQUIRE(add(2, 5) == add(5, 2)); }

// Catch2 names the random seed it orders tests by, which differs on every
// run: this one fixes the seed and asks for the compact report, so what it
// prints is the same each time.
int main(int argc, char** argv) {
    const char* args[] = {argc > 0 ? argv[0] : "catch2-cpp", "--reporter", "compact", "--rng-seed",
                          "0"};
    return Catch::Session().run(5, args);
}
