# A session in the cuno 0.8.0 post (docs/en/news/cuno-0-8-0.md), recorded
# with the 0.8.0 release itself: a build of 300 sources, with its progress line.
# Re-record on Linux (WSL) from the repository root, with the 0.8.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.8.0\linux (the
# x86_64-unknown-linux-musl archive), GCC installed:
#
#   vhs assets/news/cuno-0-8-0/progress.tape
#
# It writes assets/news/cuno-0-8-0/progress.webm.

Output assets/news/cuno-0-8-0/progress.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 230
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the Linux build of 0.8.0 natively in WSL, in a fresh directory on the
# Linux side (~/cuno-vhs) with a cuno home of its own, out of sight. The
# progress line is drawn only on a terminal, and a Windows program run
# through WSL interop does not get one.
Hide
Type `W=~/cuno-vhs/progress`
Enter
Type `H=~/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $H && export CUNO_HOME=$H PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.8.0/linux/cuno --color always "$@"; }`
Enter
Type `mkdir -p $W/src && cd $W && printf '[package]\nname = "game"\nversion = "0.1.0"\ncxx-std = "c++20"\n' > Cuno.toml`
Enter
Type `for i in $(seq 1 300); do printf '#include <algorithm>\n#include <map>\n#include <string>\n#include <vector>\nint part%d() { std::map<std::string, std::vector<int>> m; m["a"].push_back(%d); std::sort(m["a"].begin(), m["a"].end()); return (int)m.size(); }\n' $i $i > src/part$i.cpp; done`
Enter
Type `{ for i in $(seq 1 300); do printf 'int part%d();\n' $i; done; printf 'int main() { int s = 0;\n'; for i in $(seq 1 300); do printf '    s += part%d();\n' $i; done; printf '    return s == 300 ? 0 : 1;\n}\n'; } > src/main.cpp`
Enter
Type "clear"
Enter
Show

Type "cuno build"
Enter
Sleep 18s
