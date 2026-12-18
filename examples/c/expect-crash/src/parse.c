#include "parse.h"

#include <stdio.h>
#include <stdlib.h>

int parse_length(const char *text) {
    if (text == NULL) {
        fputs("parse: null input\n", stderr);
        abort();
    }
    int n = 0;
    while (text[n] != '\0') {
        n++;
    }
    return n;
}

#include <cuno/test.h>

cuno_test("length of a word") { cuno_check_eq(parse_length("cuno"), 4); }

cuno_test("null input is refused") {
    cuno_expect_crash("parse: null input");
    parse_length(NULL);
}
