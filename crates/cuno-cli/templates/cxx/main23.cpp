#include <version>
#ifdef __cpp_lib_print
#include <print>
#else
#include <format>
#include <iostream>
#endif

#include "calc.h"

int main() {
#ifdef __cpp_lib_print
    std::println("1 + 2 = {}", add(1, 2));
#else
    std::cout << std::format("1 + 2 = {}\n", add(1, 2));
#endif
    return 0;
}
