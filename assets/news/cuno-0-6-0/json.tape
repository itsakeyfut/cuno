# A session in the cuno 0.6.0 post (docs/en/news/cuno-0-6-0.md), recorded
# with the 0.6.0 release itself: a program using nlohmann/json from the recipe index.
# Re-record on Linux (WSL) from the repository root, with the 0.6.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.6.0, MSVC
# installed, and network access:
#
#   vhs assets/news/cuno-0-6-0/json.tape
#
# It writes assets/news/cuno-0-6-0/json.webm.

Output assets/news/cuno-0-6-0/json.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 350
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.6.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/json`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.6.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new config >/dev/null 2>&1 && cd config"
Enter
Type `printf '#include <cstdio>\n#include <nlohmann/json.hpp>\n\nint main() {\n    auto settings = nlohmann::json::parse(R"({"width": 1280, "height": 720, "vsync": true})");\n    std::printf("%%s\\n", settings.dump(2).c_str());\n}\n' > src/main.cpp && cuno add nlohmann_json >/dev/null 2>&1`
Enter
Sleep 4s
Type "clear"
Enter
Show

Type "cuno run"
Enter
Sleep 6s
