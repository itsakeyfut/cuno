#include <stdio.h>

#include "sum.h"

int main(void) {
    const int values[] = {1, 2, 3};
    printf("sum: %ld\n", sum(values, 3));
    return 0;
}
