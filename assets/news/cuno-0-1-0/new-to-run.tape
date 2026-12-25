# The session in the cuno 0.1.0 post (docs/en/news/cuno-0-1-0.md): from
# `cuno new` to `cuno run`, recorded with the 0.1.0 release itself.
# Re-record on Linux (WSL) from the repository root, with the 0.1.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.1.0, so the output
# shows MSVC:
#
#   vhs assets/news/cuno-0-1-0/new-to-run.tape
#
# It writes assets/news/cuno-0-1-0/new-to-run.webm.

Output assets/news/cuno-0-1-0/new-to-run.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 720
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.1.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side with a cuno home of its own, out of sight.
Hide
Type `U=$(wslpath "$(cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r')"); W=$U/AppData/Local/Temp/cuno-vhs/cuno-0-1-0`
Enter
Type `rm -rf $W && mkdir -p $W/home && export CUNO_HOME=$W/home WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.1.0/cuno.exe --color always "$@"; }`
Enter
Type "clear"
Enter
Show

Type "cuno new mygame"
Enter
Sleep 1.5s
Type "cd mygame"
Enter
Sleep 500ms
Type "cat cuno.toml"
Enter
Sleep 2s
Type "cuno fmt"
Enter
Sleep 2s
Type "cuno lint"
Enter
Sleep 4s
Type "cuno test"
Enter
Sleep 5s
Type "cuno run"
Enter
Sleep 4s
