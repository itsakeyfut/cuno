# A session in the cuno 0.5.0 post (docs/en/news/cuno-0-5-0.md), recorded
# on Linux with the 0.5.0 release for Linux: a program using Box2D built and run, Box2D with it.
# Re-record on Linux (WSL) from the repository root, with the 0.5.0 release
# for x86_64 Linux unpacked at D:\dev\cuno-versions\0.5.0\linux, GCC,
# Clang and CMake installed, and network access:
#
#   vhs assets/news/cuno-0-5-0/run-box2d.tape
#
# It writes assets/news/cuno-0-5-0/run-box2d.webm.

Output assets/news/cuno-0-5-0/run-box2d.webm

Set Shell "bash"
Set FontSize 22
Set Width 1200
Set Height 300
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Run the 0.5.0 cuno for Linux in a fresh directory with a cuno home of its
# own, out of sight.
Hide
Type `W=/tmp/cuno-vhs/run-box2d; H=/tmp/cuno-vhs/.cuno; rm -rf $W $H && mkdir -p $W $H && export CUNO_HOME=$H && cd $W && export PS1='$ '`
Enter
Type `cuno() { /mnt/d/dev/cuno-versions/0.5.0/linux/cuno --color always "$@"; }`
Enter
Type "cuno new phys >/dev/null 2>&1 && cd phys"
Enter
Type `printf '#include <box2d/box2d.h>\n#include <cstdio>\n\nint main() {\n    b2WorldDef def = b2DefaultWorldDef();\n    def.gravity = {0.0f, -10.0f};\n    b2WorldId world = b2CreateWorld(&def);\n    b2BodyDef bodyDef = b2DefaultBodyDef();\n    bodyDef.type = b2_dynamicBody;\n    bodyDef.position = {0.0f, 10.0f};\n    b2BodyId body = b2CreateBody(world, &bodyDef);\n    b2Polygon box = b2MakeBox(0.5f, 0.5f);\n    b2ShapeDef shapeDef = b2DefaultShapeDef();\n    b2CreatePolygonShape(body, &shapeDef, &box);\n    for (int i = 0; i < 60; ++i) b2World_Step(world, 1.0f / 60.0f, 4);\n    std::printf("After one second the box is at y = %%.2f\\n", b2Body_GetPosition(body).y);\n    b2DestroyWorld(world);\n}\n' > src/main.cpp && cuno add box2d >/dev/null 2>&1`
Enter
Sleep 5s
Type "clear"
Enter
Show

Type "cuno run"
Enter
Sleep 18s
