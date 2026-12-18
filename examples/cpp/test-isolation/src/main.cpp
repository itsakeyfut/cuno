#include <cstdio>

#include "counter.hpp"

int main() {
    Counter counter;
    counter.add(2);
    counter.add(3);
    std::printf("total: %d\n", counter.total());
    return 0;
}
