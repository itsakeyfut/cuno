#include <iostream>

#include <engine/engine.h>

int main() {
    std::cout << "game on engine " << engine::version() << " at " << engine::frames_per_second()
              << " fps\n";
    return 0;
}
