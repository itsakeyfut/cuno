#include "grade.h"

char grade(int score) {
    if (score >= 90) {
        return 'A';
    }
    if (score >= 70) {
        return 'B';
    }
    return 'C';
}

#include <cuno/test.h>

cuno_test("high scores are an A") { cuno_check_eq(grade(95), 'A'); }

cuno_test("middle scores are a B") { cuno_check_eq(grade(75), 'B'); }
