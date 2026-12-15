// doctest's main, apart from its implementation (cuno/doctest_impl.cpp):
// what the doctest executable of a file under tests/ links, and the one
// that runs the file's cuno tests does not. See docs/en/specs/testing.md,
// "Requirements for B".
#include <doctest/doctest.h>

int main(int argc, char** argv) { return doctest::Context(argc, argv).run(); }
