# A session in the cuno 0.9.0 post (docs/en/news/cuno-0-9-0.md), recorded
# with the 0.9.0 release itself: [lint] rules = ["no-unsafe-functions"]
# makes cuno lint fail on a strcpy.
# Re-record on Linux (WSL) from the repository root, with the 0.9.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.9.0\linux (the
# x86_64-unknown-linux-musl archive), GCC and clang-tidy installed:
#
#   vhs assets/news/cuno-0-9-0/rules.tape
#
# It writes assets/news/cuno-0-9-0/rules.webm.

Output assets/news/cuno-0-9-0/rules.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 560
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the Linux build of 0.9.0 natively in WSL, in a fresh directory on the
# Linux side (~/cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=~/cuno-vhs/rules`
Enter
Type `H=~/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $H && export CUNO_HOME=$H PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.9.0/linux/cuno --color always "$@"; }`
Enter
Type `mkdir -p $W && cd $W && cuno new greet >/dev/null 2>&1 && cd greet && printf '\n[lint]\nrules = ["no-unsafe-functions"]\n' >> Cuno.toml`
Enter
Type `printf '#include <cstdio>\n#include <cstring>\n\nint main(int argc, char** argv) {\n    char name[16];\n    std::strcpy(name, argc > 1 ? argv[1] : "world");\n    std::printf("hello, %%s\\n", name);\n}\n' > src/main.cpp && cuno build -q`
Enter
Type "clear"
Enter
Show

Type "grep -A1 lint Cuno.toml"
Enter
Sleep 1500ms
Type "cuno lint"
Enter
Sleep 8s
