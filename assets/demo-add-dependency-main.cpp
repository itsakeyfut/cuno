#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>

int main(int, char**) {
    if (!SDL_Init(SDL_INIT_VIDEO)) return 1;
    SDL_Log("Hello from SDL %d", SDL_GetVersion());
    SDL_Quit();
    return 0;
}
