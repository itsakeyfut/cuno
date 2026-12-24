# cuno 0.4.0

*2026-12-06 · Release*

![cuno 0.4.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to add a library like SDL3 with a single line, without wrestling with CMake? With 0.4.0, you can!

This release is a big milestone for cuno. With 0.3.0 you could depend on packages in cuno's format, but almost none of the C/C++ libraries out there know anything about cuno. In 0.4.0 I made **those existing libraries usable with a single line: `cuno add`**.

```sh
cuno add sdl3
```

<video src="../../../assets/news/cuno-0-4-0/add-sdl3.webm" autoplay loop muted playsinline></video>

That's it. Fetching the SDL source, building it with CMake, setting up the include path and the library, putting the DLL next to the executable: cuno does all of it.

## From `cuno add sdl3` to `cuno run`

Once you have added SDL3, you just write your code as usual.

```cpp
#include <SDL3/SDL.h>
#include <cstdio>

int main(int, char**) {
    const int v = SDL_GetVersion();
    std::printf("Hello from SDL %d.%d.%d\n", SDL_VERSIONNUM_MAJOR(v), SDL_VERSIONNUM_MINOR(v), SDL_VERSIONNUM_MICRO(v));
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-4-0/run-sdl3.webm" autoplay loop muted playsinline></video>

On the first `cuno run`, cuno fetches CMake and Ninja and builds SDL3 from the upstream release. You do not need to install CMake yourself. The built SDL3 is kept in the cuno home, and is reused by your other projects and even after `cuno clean`. From the second run on, only your own code is compiled.

The goal I set in the "What's next" section of 0.3.0 was "to get a project that uses SDL3 running with nothing more than `cuno add sdl3` and `cuno run`". It has come true here.

## Recipe index

`cuno add sdl3` works because cuno ships with a **recipe index**. A recipe says where to fetch a library from and how to build it.

```toml
name = "sdl3"
kind = "shared"
build-system = "cmake"
license = "Zlib"
links = ["SDL3"]

[[version]]
version = "3.4.22"
url = "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22.tar.gz"
sha256 = "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427"
```

The fetched source is checked against the recipe's SHA-256 before it is built. In `Cuno.toml` you write only the name and the version; there is no need to write the URL to fetch from or how to build it.

0.4.0 ships two recipes: SDL3 and the Vulkan SDK. I will keep adding more, little by little. If you want to write your own recipes, you can also point cuno at a local index with `[index] path` in your user `config.toml`.

## Using installed libraries

Some things, like the Vulkan SDK, are usually installed with an installer. For libraries like that, `system = true` lets you use the copy that is already installed.

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

cuno finds the install location from `VULKAN_SDK` and uses its headers and libraries. If the recipe offers features, you can also choose them with `features`.

## Licenses in plain sight

If you use a library, you want to know its license too. `cuno tree` lists the license of each dependency.

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-4-0/tree.webm" autoplay loop muted playsinline></video>

cuno warns you when you are about to link an LGPL library statically, when you use a GPL library, and when a license cannot be read.

## `cuno vendor`

`cuno vendor` places the dependencies' source inside your repository (`vendor/`). Builds after that use the source in `vendor/` and do not rely on the network. Whether it is because of your company's network or for a project meant to last a long time, you can keep all of your dependencies at hand.

## Custom rules

When you make a game, steps that make something from a source, such as compiling shaders, always come up sooner or later. You can now write those steps in `Cuno.toml` with `[[build.rule]]`.

```toml
[[build.rule]]
inputs  = ["shaders/*.frag"]
command = ["glslc", "{in}", "-o", "{out}"]
outputs = ["shaders/{stem}.spv"]
```

<video src="../../../assets/news/cuno-0-4-0/rule.webm" autoplay loop muted playsinline></video>

A rule runs again only when a file it read has changed. If a rule makes C/C++ source, that source is compiled together with the package. So that unknown programs do not run on their own, the rules of a dependency package run only when you allow them with `allow-build = true`.

## Language standards move to `c-std` and `cxx-std`

I dropped `lang` and `edition` from `Cuno.toml`; you now write a standard for each language.

```toml
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

Even in a package that mixes C and C++, you can state each standard clearly. You can create a package with `cuno new --std` to choose the standard and `cuno new --compiler` to choose the compiler. **If your `Cuno.toml` has `lang` and `edition`, rewrite them as `c-std` and `cxx-std`.**

## Other changes

- A `Compiling` line is now shown when dependency packages are compiled, too.
- Headers of recipe libraries are treated as system headers. A warning inside a library will not stop your build.
- When a program crashes, `cuno run` and `cuno test` show what its exit code means.
- `[lint.check-options]` lets you pass options to clang-tidy checks.
- Invisible characters and characters that change text direction in cuno's messages are shown escaped. Dependency URLs that contain credentials are rejected.

## What's next

In the next version, cuno finally steps outside Windows.

- **Linux and macOS support**: the same workflow will run on Linux and macOS too, including the distribution of cuno itself.
- **Cross-compilation**: with `--target`, you will be able to build for Android and WebAssembly from Windows.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.3.0...v0.4.0) lets you follow every commit and the PRs linked to it.
