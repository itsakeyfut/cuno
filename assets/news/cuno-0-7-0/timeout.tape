# A session in the cuno 0.7.0 post (docs/en/news/cuno-0-7-0.md), recorded
# with the 0.7.0 release itself: a test that never ends stopped at its time limit.
# Re-record on Linux (WSL) from the repository root, with the 0.7.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.7.0, MSVC
# installed:
#
#   vhs assets/news/cuno-0-7-0/timeout.tape
#
# It writes assets/news/cuno-0-7-0/timeout.webm.

Output assets/news/cuno-0-7-0/timeout.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 610
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.7.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/timeout`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.7.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new calc >/dev/null 2>&1 && cd calc && mkdir -p tests benches"
Enter
Type `printf '#include <cuno/test.h>\n\ncuno_test("finishes") { cuno_check_eq(1 + 1, 2); }\n\ncuno_test("waits forever") {\n    for (;;) {}\n}\n' > tests/frame.cpp && cuno test --timeout 1 >/dev/null 2>&1`
Enter
Sleep 4s
Type "clear"
Enter
Show

Type "cuno test --timeout 2"
Enter
Sleep 6s
