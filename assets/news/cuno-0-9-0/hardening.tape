# A session in the cuno 0.9.0 post (docs/en/news/cuno-0-9-0.md), recorded
# with the 0.9.0 release itself: a project made by cuno new, whose
# hardening = "standard" stops a read past the end of a std::vector.
# Re-record on Linux (WSL) from the repository root, with the 0.9.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.9.0\linux (the
# x86_64-unknown-linux-musl archive), GCC installed:
#
#   vhs assets/news/cuno-0-9-0/hardening.tape
#
# It writes assets/news/cuno-0-9-0/hardening.webm.

Output assets/news/cuno-0-9-0/hardening.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 720
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the Linux build of 0.9.0 natively in WSL, in a fresh directory on the
# Linux side (~/cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=~/cuno-vhs/hardening`
Enter
Type `H=~/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $H && export CUNO_HOME=$H PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.9.0/linux/cuno --color always "$@"; }`
Enter
Type `mkdir -p $W && cd $W && cuno new scores >/dev/null 2>&1 && cd scores`
Enter
Type `printf '#include <cstdio>\n#include <vector>\n\nint main() {\n    std::vector<int> scores = {90, 75, 82};\n    for (int i = 0; i <= 3; ++i) {\n        std::printf("%%d\\n", scores[i]);\n    }\n}\n' > src/main.cpp && cuno build -q`
Enter
Type "clear"
Enter
Show

Type "grep -A1 build Cuno.toml"
Enter
Sleep 1500ms
Type "cat src/main.cpp"
Enter
Sleep 2s
Type "cuno run"
Enter
Sleep 5s
