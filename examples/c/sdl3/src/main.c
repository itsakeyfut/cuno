#include <SDL3/SDL.h>
#include <stdio.h>

int main(void) {
    const int version = SDL_GetVersion();
    printf("SDL %d.%d.%d\n", SDL_VERSIONNUM_MAJOR(version), SDL_VERSIONNUM_MINOR(version),
           SDL_VERSIONNUM_MICRO(version));
    // The events subsystem needs no display, so this runs on a CI runner.
    if (!SDL_Init(SDL_INIT_EVENTS)) {
        printf("events: %s\n", SDL_GetError());
        return 1;
    }
    puts("events: ok");
    SDL_Quit();
    return 0;
}
