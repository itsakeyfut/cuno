#include <cstdio>

#include "ring.hpp"

int main() {
    Ring ring(2);
    ring.push(10);
    ring.push(20);
    ring.push(30);
    std::printf("sum of the last two: %d\n", ring.sum());
    return 0;
}
