# cuno 0.5.0

*2026-12-09 · Release*

![cuno 0.5.0](../../../assets/news/thumbnail.svg)

At last, cuno steps outside Windows! From 0.5.0, cuno runs on **Linux** and **macOS** exactly the way it does on Windows.

Building, running, testing, formatting, static analysis. Dependency libraries and recipes too. Everything you could do on Windows up to 0.4.0, you can now do on Linux and macOS. On Linux cuno uses GCC and Clang; on macOS, Apple Clang and LLVM's Clang.

## On Linux

On Linux, what you do stays the same.

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run.webm" autoplay loop muted playsinline></video>

cuno finds GCC and Clang on Linux and picks the one to use by default. Just as on Windows, you can check what it found with `cuno toolchain list`.

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-5-0/toolchain-list.webm" autoplay loop muted playsinline></video>

The Linux build of cuno is a single statically linked binary. It runs as is on any distribution.

## On macOS

On macOS (Apple Silicon), you can use Xcode's Apple Clang and LLVM's Clang. Dependency libraries, recipes and installed libraries all work the same way as on Linux and Windows.

## Install with one line

On Linux and macOS, you can install cuno with one line in your shell.

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Just as on Windows, the download is checked against the release's SHA-256 before it is put in place.

- **Where it goes**: cuno is installed in `~/.cuno/bin` (`%USERPROFILE%\.cuno\bin` on Windows).
- **`PATH`**: the installer creates a small script, `~/.cuno/env`, and adds one line that reads it to whichever of `~/.profile`, `~/.bashrc` and `~/.zshenv` exist. Open a new terminal and `cuno` is ready to use.
- **Installing somewhere else**: set `CUNO_HOME` before installing, and cuno goes there.
- **Updating and removing**: updating is just `cuno self update`, and removing is just `cuno self uninstall`.

On macOS, only Apple Silicon (arm64) is supported.

## Five libraries in the recipe index

Five libraries that come up all the time in game development have joined the recipe index.

- **GLFW**: windows and input
- **Box2D**: a 2D physics engine
- **glm**: mathematics for graphics
- **stb**: a collection of single-file libraries, for loading images and more
- **EnTT**: an entity component system

Header-only libraries such as glm, stb and EnTT can now be handled by recipes too. Box2D, for example, looks like this.

```sh
cuno add box2d
```

<video src="../../../assets/news/cuno-0-5-0/add-box2d.webm" autoplay loop muted playsinline></video>

```cpp
#include <box2d/box2d.h>
#include <cstdio>

int main() {
    b2WorldDef def = b2DefaultWorldDef();
    def.gravity = {0.0f, -10.0f};
    b2WorldId world = b2CreateWorld(&def);

    b2BodyDef bodyDef = b2DefaultBodyDef();
    bodyDef.type = b2_dynamicBody;
    bodyDef.position = {0.0f, 10.0f};
    b2BodyId body = b2CreateBody(world, &bodyDef);
    b2Polygon box = b2MakeBox(0.5f, 0.5f);
    b2ShapeDef shapeDef = b2DefaultShapeDef();
    b2CreatePolygonShape(body, &shapeDef, &box);

    for (int i = 0; i < 60; ++i) b2World_Step(world, 1.0f / 60.0f, 4);
    std::printf("After one second the box is at y = %.2f\n", b2Body_GetPosition(body).y);
    b2DestroyWorld(world);
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run-box2d.webm" autoplay loop muted playsinline></video>

This drops a box from a height of 10 and prints its position one second later. The recording above was made on Linux, but the same code runs as is on Windows and macOS too.

Recipes now look for releases in the upstream tags. `cuno add <name>` picks the newest release within the major version cuno has verified. When you choose a version yourself, cuno checks right then that the version exists upstream. Fetching and building a recipe's source now shows its progress on a single line.

## Other changes

- Writing a library's file name (such as `ssl.lib` or `libssl.so`) in `links` is now an error with every compiler, and the error suggests the name to write instead.
- `cuno new`, `cuno init` and `cuno vendor` run git with the variables a git hook sets (such as `GIT_DIR`) removed. Each package now gets a repository of its own.
- When another cuno is using the cuno home, cuno shows that it is waiting, and reports an error if it waits too long.
- The test headers build without warnings even under strict GCC and Clang warning settings.

## What's next

In the next version, I will make everyday development even more comfortable.

- **IDE integration**: `cuno ide vs` and `cuno ide vscode` will let you open your project straight in Visual Studio or VS Code and debug it there. `cuno metadata` will hand project information to other tools.
- **Faster builds**: a build cache, precompiled headers and unity builds will make builds faster.
- **Profile inheritance and `[alias]`**: you will be able to create your own profiles with `inherits` and give aliases to the commands you use often.
- **Workspaces**: you will be able to build several packages, such as engine, game and editor, together.

The goal is to be able to debug a cuno project in the Visual Studio debugger, and to build several packages together in a workspace.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.4.0...v0.5.0) lets you follow every commit and the PRs linked to it.
