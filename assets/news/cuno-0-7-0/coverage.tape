# A session in the cuno 0.7.0 post (docs/en/news/cuno-0-7-0.md), recorded
# with the 0.7.0 release itself: the lines the tests ran, counted.
# Re-record on Linux (WSL) from the repository root, with the 0.7.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.7.0, MSVC
# installed:
#
#   vhs assets/news/cuno-0-7-0/coverage.tape
#
# It writes assets/news/cuno-0-7-0/coverage.webm.

Output assets/news/cuno-0-7-0/coverage.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 440
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.7.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/coverage`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.7.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new calc >/dev/null 2>&1 && cd calc && mkdir -p tests benches"
Enter
Type `printf '\n[profile.cov]\ninherits = "dev"\ncoverage = true\n' >> Cuno.toml`
Enter
Type "clear"
Enter
Show

Type "cuno test --profile cov"
Enter
Sleep 6s
