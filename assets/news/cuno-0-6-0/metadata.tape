# A session in the cuno 0.6.0 post (docs/en/news/cuno-0-6-0.md), recorded
# with the 0.6.0 release itself: the start of what cuno metadata describes.
# Re-record on Linux (WSL) from the repository root, with the 0.6.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.6.0, MSVC
# installed:
#
#   vhs assets/news/cuno-0-6-0/metadata.tape
#
# It writes assets/news/cuno-0-6-0/metadata.webm.

Output assets/news/cuno-0-6-0/metadata.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 470
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.6.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/metadata`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.6.0/cuno.exe --color always "$@"; }`
Enter
Type `printf '[workspace]\nmembers = ["engine", "game"]\n\n[workspace.package]\nversion = "0.1.0"\ncxx-std = "c++20"\n' > Cuno.toml && cuno new --lib engine >/dev/null 2>&1 && cuno new game >/dev/null 2>&1`
Enter
Type `printf '\n[dependencies]\nengine = { path = "../engine" }\n' >> game/Cuno.toml && printf '#include <cstdio>\n#include <engine/engine.h>\n\nint main() { std::printf("1 + 2 = %%d\\n", engine::add(1, 2)); }\n' > game/src/main.cpp`
Enter
Type "cuno build >/dev/null 2>&1"
Enter
Sleep 5s
Type "clear"
Enter
Show

Type "cuno metadata | head -14"
Enter
Sleep 3s
