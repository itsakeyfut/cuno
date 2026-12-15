// doctest's implementation, without its main: what both executables of a
// file under tests/ link under `[test] framework = "doctest"`, doctest
// being a single header. See docs/en/specs/testing.md, "Requirements for B".
#define DOCTEST_CONFIG_IMPLEMENT
#include <doctest/doctest.h>
