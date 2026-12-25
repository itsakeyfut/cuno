# A session in the cuno 0.3.0 post (docs/en/news/cuno-0-3-0.md), recorded
# with the 0.3.0 release itself: a package run with the library it depends on.
# Re-record on Linux (WSL) from the repository root, with the 0.3.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.3.0, and MSVC
# installed:
#
#   vhs assets/news/cuno-0-3-0/run.tape
#
# It writes assets/news/cuno-0-3-0/run.webm.

Output assets/news/cuno-0-3-0/run.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 240
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.3.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/run`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.3.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new --lib mathlib >/dev/null 2>&1 && cuno new game >/dev/null 2>&1 && cd game"
Enter
Type `printf '#include <cstdio>\n#include <mathlib/mathlib.h>\n\nint main() { std::printf("1 + 2 = %%d\\n", mathlib::add(1, 2)); }\n' > src/main.cpp`
Enter
Type "cuno add --path ../mathlib >/dev/null 2>&1"
Enter
Type "clear"
Enter
Show

Type "cuno run"
Enter
Sleep 6s
