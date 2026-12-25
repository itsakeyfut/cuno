# A session in the cuno 0.2.0 post (docs/en/news/cuno-0-2-0.md), recorded
# with the 0.2.0 release itself: a directory with its code already in src/ made a package.
# Re-record on Linux (WSL) from the repository root, with the 0.2.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.2.0, and MSVC,
# LLVM and MSYS2's UCRT64 GCC installed:
#
#   vhs assets/news/cuno-0-2-0/init.tape
#
# It writes assets/news/cuno-0-2-0/init.webm.

Output assets/news/cuno-0-2-0/init.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 170
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.2.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/init`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.2.0/cuno.exe --color always "$@"; }`
Enter
Type `mkdir -p game/src && cd game && echo '#include <cstdio>' > src/main.cpp && echo 'int main() { std::puts("Hello from my game"); }' >> src/main.cpp`
Enter
Type "clear"
Enter
Show

Type "cuno init"
Enter
Sleep 3s
