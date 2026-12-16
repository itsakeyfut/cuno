#include "text.hpp"

namespace {

// Not visible outside this file, and still tested below.
bool is_space(char c) { return c == ' ' || c == '\t' || c == '\n' || c == '\r'; }

} // namespace

std::string trim(std::string_view text) {
    while (!text.empty() && is_space(text.front())) {
        text.remove_prefix(1);
    }
    while (!text.empty() && is_space(text.back())) {
        text.remove_suffix(1);
    }
    return std::string(text);
}

// Unit tests sit beside the code they check, and are compiled only by
// `cuno test`, which defines CUNO_TEST.
#ifdef CUNO_TEST
#include <cuno/test.h>

cuno_test("is_space knows tabs and newlines") {
    cuno_check(is_space('\t'));
    cuno_check(is_space('\n'));
    cuno_check_false(is_space('x'));
}

cuno_test("trim of only spaces is empty") { cuno_check(trim("   ").empty()); }
#endif
