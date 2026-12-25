# A session in the cuno 0.7.0 post (docs/en/news/cuno-0-7-0.md), recorded
# with the 0.7.0 release itself: a benchmark measured.
# Re-record on Linux (WSL) from the repository root, with the 0.7.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.7.0, MSVC
# installed:
#
#   vhs assets/news/cuno-0-7-0/bench.tape
#
# It writes assets/news/cuno-0-7-0/bench.webm.

Output assets/news/cuno-0-7-0/bench.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 310
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.7.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/bench`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.7.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new calc >/dev/null 2>&1 && cd calc && mkdir -p tests benches"
Enter
Type `printf '#include <cuno/bench.h>\n#include <string>\n\ncuno_bench("build a string") {\n    cuno_bench_loop {\n        std::string s;\n        for (int i = 0; i < 100; ++i) s += "cuno";\n        cuno_bench_keep(s);\n    }\n}\n' > benches/strings.cpp`
Enter
Type "clear"
Enter
Show

Type "cuno bench"
Enter
Sleep 6s
