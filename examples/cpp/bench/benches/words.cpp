#include <cuno/bench.h>

#include <string>

#include "words.hpp"

cuno_bench("count words in a short line") {
    const std::string line = "one comfortable tool for C and C++"; // not measured
    cuno_bench_loop {
        cuno_bench_keep(count_words(line)); // measured
    }
}

cuno_bench("count words in a long text") {
    std::string text;
    for (int i = 0; i < 1000; i++) {
        text += "word ";
    }
    cuno_bench_loop { cuno_bench_keep(count_words(text)); }
}
