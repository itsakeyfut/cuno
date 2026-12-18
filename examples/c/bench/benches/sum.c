#include <cuno/bench.h>
#include <stdlib.h>

#include "sum.h"

cuno_bench("sum of 1000") {
    int *values = calloc(1000, sizeof *values); /* not measured */
    cuno_bench_loop { cuno_bench_keep(sum(values, 1000)); /* measured */ }
    free(values);
}
