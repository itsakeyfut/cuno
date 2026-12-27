# A session in the cuno 0.8.0 post (docs/en/news/cuno-0-8-0.md), recorded
# with the 0.8.0 release itself: a package of C and C++, made and run.
# Re-record on Linux (WSL) from the repository root, with the 0.8.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.8.0, MSVC
# installed:
#
#   vhs assets/news/cuno-0-8-0/std.tape
#
# It writes assets/news/cuno-0-8-0/std.webm.

Output assets/news/cuno-0-8-0/std.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 460
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.8.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/std`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.8.0/cuno.exe --color always "$@"; }`
Enter
Type "clear"
Enter
Show

Type "cuno new mixed --std c17,c++20"
Enter
Sleep 1500ms
Type "cd mixed && cat Cuno.toml"
Enter
Sleep 1500ms
Type "cuno run"
Enter
Sleep 8s
