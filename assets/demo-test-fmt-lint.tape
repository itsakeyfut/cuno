# The terminal session for testing, formatting and linting a package.
# Re-record on Linux (WSL) from the repository root, with cuno installed on
# the Windows side so the output shows MSVC:
#
#   vhs assets/demo-test-fmt-lint.tape
#
# It writes assets/demo-test-fmt-lint.gif.

Output assets/demo-test-fmt-lint.gif

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 640
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the Windows cuno.exe through WSL interop, in a fresh directory on the
# Windows side, out of sight.
Hide
Type `R=$PWD; U=$(wslpath "$(cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r')")`
Enter
Type `cuno() { "$U/.cuno/bin/cuno.exe" --color always "$@"; }`
Enter
Type `W=$U/AppData/Local/Temp/cuno-vhs/demo-test-fmt-lint && rm -rf $W && mkdir -p $W && cd $W && export PS1='$ '`
Enter

Type "cuno -q new hello && cd hello && cuno -q build && clear"
Enter
Sleep 5s
Show

Type "cuno test"
Enter
Sleep 4s
Type "cuno fmt"
Enter
Sleep 2s
Type "cuno lint"
Enter
Sleep 6s
