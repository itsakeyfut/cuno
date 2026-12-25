# A session in the cuno 0.7.0 post (docs/en/news/cuno-0-7-0.md), recorded
# with the 0.7.0 release itself: a GoogleTest suite run by cuno test.
# Re-record on Linux (WSL) from the repository root, with the 0.7.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.7.0, MSVC
# installed, and network access:
#
#   vhs assets/news/cuno-0-7-0/googletest.tape
#
# It writes assets/news/cuno-0-7-0/googletest.webm.

Output assets/news/cuno-0-7-0/googletest.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 820
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.7.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/googletest`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.7.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new calc >/dev/null 2>&1 && cd calc && mkdir -p tests benches"
Enter
Type `printf '\n[test]\nframework = "googletest"\n' >> Cuno.toml && printf '#include <gtest/gtest.h>\n#include "../src/calc.h"\n\nTEST(Calc, Adds) { EXPECT_EQ(add(1, 2), 3); }\nTEST(Calc, AddsNegatives) { EXPECT_EQ(add(-1, 1), 0); }\n' > tests/calc_gtest.cpp`
Enter
Type "clear"
Enter
Show

Type "cuno test"
Enter
Sleep 24s
