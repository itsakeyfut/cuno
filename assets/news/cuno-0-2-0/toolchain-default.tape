# A session in the cuno 0.2.0 post (docs/en/news/cuno-0-2-0.md), recorded
# with the 0.2.0 release itself: choosing the compiler to use by default.
# Re-record on Linux (WSL) from the repository root, with the 0.2.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.2.0, and MSVC,
# LLVM and MSYS2's UCRT64 GCC installed:
#
#   vhs assets/news/cuno-0-2-0/toolchain-default.tape
#
# It writes assets/news/cuno-0-2-0/toolchain-default.webm.

Output assets/news/cuno-0-2-0/toolchain-default.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 200
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.2.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/toolchain-default`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.2.0/cuno.exe --color always "$@"; }`
Enter
Type "clear"
Enter
Show

Type "cuno toolchain default clang"
Enter
Sleep 3s
