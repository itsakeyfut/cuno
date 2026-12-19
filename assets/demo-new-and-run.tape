# The terminal session shown in README.md and on the site's home page:
# creating a package and running it.
# Re-record on Linux (WSL) from the repository root, with cuno installed on
# the Windows side so the output shows MSVC:
#
#   vhs assets/demo-new-and-run.tape
#
# It writes assets/demo-new-and-run.gif (README) and
# assets/demo-new-and-run.webm (site).

Output assets/demo-new-and-run.gif
Output assets/demo-new-and-run.webm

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
Type `W=$U/AppData/Local/Temp/cuno-vhs/demo-new-and-run && rm -rf $W && mkdir -p $W && cd $W && export PS1='$ '`
Enter

Type "clear"
Enter
Show

Type "cuno new hello"
Enter
Sleep 1.5s
Type "cd hello"
Enter
Sleep 500ms
Type "cat Cuno.toml"
Enter
Sleep 2s
Type "cuno run"
Enter
Sleep 4s
