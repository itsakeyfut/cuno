# A session in the cuno 0.3.0 post (docs/en/news/cuno-0-3-0.md), recorded
# with the 0.3.0 release itself: the dependencies of a package.
# Re-record on Linux (WSL) from the repository root, with the 0.3.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.3.0, and MSVC
# installed:
#
#   vhs assets/news/cuno-0-3-0/tree.tape
#
# It writes assets/news/cuno-0-3-0/tree.webm.

Output assets/news/cuno-0-3-0/tree.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 170
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.3.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/tree`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.3.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new --lib mathlib >/dev/null 2>&1 && cuno new game >/dev/null 2>&1 && cd game && cuno add --path ../mathlib >/dev/null 2>&1"
Enter
Type "clear"
Enter
Show

Type "cuno tree"
Enter
Sleep 2s
