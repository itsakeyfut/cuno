# A session in the cuno 0.4.0 post (docs/en/news/cuno-0-4-0.md), recorded
# with the 0.4.0 release itself: a program using SDL3 built and run, SDL3 with it.
# Re-record on Linux (WSL) from the repository root, with the 0.4.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.4.0, MSVC
# installed, and network access:
#
#   vhs assets/news/cuno-0-4-0/run-sdl3.tape
#
# It writes assets/news/cuno-0-4-0/run-sdl3.webm.

Output assets/news/cuno-0-4-0/run-sdl3.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 300
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.4.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/run-sdl3`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.4.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new game >/dev/null 2>&1 && cd game"
Enter
Type "cuno add sdl3 >/dev/null 2>&1"
Enter
Sleep 8s
Type `printf '#include <SDL3/SDL.h>\n#include <cstdio>\n\nint main(int, char**) {\n    const int v = SDL_GetVersion();\n    std::printf("Hello from SDL %%d.%%d.%%d\\n", SDL_VERSIONNUM_MAJOR(v), SDL_VERSIONNUM_MINOR(v), SDL_VERSIONNUM_MICRO(v));\n}\n' > src/main.cpp`
Enter
Type "clear"
Enter
Show

Type "cuno run"
Enter
Sleep 34s
