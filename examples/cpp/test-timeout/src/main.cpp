#include <cstdio>

#include "retry.hpp"

int main() {
    int calls = 0;
    const int took = retry([&] { return ++calls == 2; });
    std::printf("succeeded on attempt %d\n", took);
    return 0;
}
