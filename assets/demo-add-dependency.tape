# The terminal session for adding SDL3 through its recipe and running it.
# Re-record on Linux (WSL) from the repository root, with cuno installed on
# the Windows side so the output shows MSVC:
#
#   vhs assets/demo-add-dependency.tape
#
# It writes assets/demo-add-dependency.gif.

Output assets/demo-add-dependency.gif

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
Type `W=$U/AppData/Local/Temp/cuno-vhs/demo-add-dependency && rm -rf $W && mkdir -p $W && cd $W && export PS1='$ '`
Enter

Type "cuno -q new game && cd game && rm src/calc.* && cp $R/assets/demo-add-dependency-main.cpp src/main.cpp && clear"
Enter
Sleep 3s
Show

Type "cuno add sdl3"
Enter
Sleep 4s
Type "tail -2 Cuno.toml"
Enter
Sleep 1.5s
# Building SDL3 takes about half a minute the first time and a second once
# it is cached: wait for the program's line rather than a fixed time.
Type "cuno run"
Enter
Wait+Screen@3m /Hello from SDL/
Sleep 3s
