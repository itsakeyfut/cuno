# A session in the cuno 0.5.0 post (docs/en/news/cuno-0-5-0.md), recorded
# on Linux with the 0.5.0 release for Linux: Box2D added from the recipe index.
# Re-record on Linux (WSL) from the repository root, with the 0.5.0 release
# for x86_64 Linux unpacked at D:\dev\cuno-versions\0.5.0\linux, GCC,
# Clang and CMake installed, and network access:
#
#   vhs assets/news/cuno-0-5-0/add-box2d.tape
#
# It writes assets/news/cuno-0-5-0/add-box2d.webm.

Output assets/news/cuno-0-5-0/add-box2d.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 260
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.5.0 cuno for Linux in a fresh directory with a cuno home of its
# own, out of sight.
Hide
Type `W=/tmp/cuno-vhs/add-box2d; H=/tmp/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.5.0/linux/cuno --color always "$@"; }`
Enter
Type "cuno new phys >/dev/null 2>&1 && cd phys"
Enter
Type "clear"
Enter
Show

Type "cuno add box2d"
Enter
Sleep 4s
