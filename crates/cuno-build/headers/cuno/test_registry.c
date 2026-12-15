/* cuno's test runtime without its main: what a test executable of another
   framework (GoogleTest, Catch2) links, so that the package's in-source
   tests, which it links with the package, register. They run in their own
   executable, under cuno's runtime. See docs/en/specs/testing.md,
   "Requirements for B". */
#define CUNO_TEST_NO_MAIN
#include "test_main.c"
