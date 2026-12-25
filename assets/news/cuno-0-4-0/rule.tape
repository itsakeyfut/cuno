# A session in the cuno 0.4.0 post (docs/en/news/cuno-0-4-0.md), recorded
# with the 0.4.0 release itself: a custom rule compiling a shader during the build.
# Re-record on Linux (WSL) from the repository root, with the 0.4.0 release
# unpacked on the Windows side at D:\dev\cuno-versions\0.4.0, MSVC
# installed, the Vulkan SDK (glslc) on the PATH, and network access:
#
#   vhs assets/news/cuno-0-4-0/rule.tape
#
# It writes assets/news/cuno-0-4-0/rule.webm.

Output assets/news/cuno-0-4-0/rule.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 240
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.4.0 cuno.exe through WSL interop, in a fresh directory on the
# Windows side (D:\cuno-vhs) with a cuno home of its own, out of sight.
Hide
Type `W=/mnt/d/cuno-vhs/rule`
Enter
Type `H=/mnt/d/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H WSLENV=CUNO_HOME/p && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.4.0/cuno.exe --color always "$@"; }`
Enter
Type "cuno new shader >/dev/null 2>&1 && cd shader && mkdir shaders"
Enter
Type `printf '#version 450\nlayout(location = 0) out vec4 color;\nvoid main() { color = vec4(1.0); }\n' > shaders/fill.frag`
Enter
Type `printf '\n[[build.rule]]\ninputs  = ["shaders/*.frag"]\ncommand = ["glslc", "{in}", "-o", "{out}"]\noutputs = ["shaders/{stem}.spv"]\n' >> Cuno.toml`
Enter
Type "clear"
Enter
Show

Type "cuno build && ls target/debug/gen/shader/shaders/*.spv"
Enter
Sleep 4s
