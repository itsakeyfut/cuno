#include <SDL3/SDL.h>

#include <iostream>

int main() {
    const int version = SDL_GetVersion();
    std::cout << "SDL " << SDL_VERSIONNUM_MAJOR(version) << '.' << SDL_VERSIONNUM_MINOR(version)
              << '.' << SDL_VERSIONNUM_MICRO(version) << '\n';
    // The events subsystem needs no display, so this runs on a CI runner.
    if (!SDL_Init(SDL_INIT_EVENTS)) {
        std::cout << "events: " << SDL_GetError() << '\n';
        return 1;
    }
    std::cout << "events: ok\n";
    SDL_Quit();
    return 0;
}
