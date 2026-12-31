# News

cuno releases and articles, newest first.

- ![cuno 0.9.0](../../../assets/news/thumbnail.svg) [cuno 0.9.0](cuno-0-9-0.md) 2026-12-31 `Release`\
  The checks that compilers, standard libraries, sanitizers and clang-tidy already have are now available with one line in `Cuno.toml`. Runtime hardening, ThreadSanitizer and coding rules chosen by name are new. `-v` shows why a step ran, and a failure shows the command that failed.
- ![cuno 0.8.0](../../../assets/news/thumbnail.svg) [cuno 0.8.0](cuno-0-8-0.md) 2026-12-27 `Release`\
  cuno's builds are now on a par with Ninja. I also explain why cuno does not use Ninja and has its own build engine instead. MSVC's incremental link, a choice of linker on Linux, a build progress display and builds at low priority have arrived too.
- ![cuno's build engine and Ninja](../../../assets/news/build-engine-and-ninja/engine.svg) [cuno's build engine and Ninja](build-engine-and-ninja.md) 2026-12-25 `Article`\
  A report from the middle of 0.8.0's development. I talk about what I tried to make cuno's engine as fast as Ninja, what got faster and what was lost in exchange, and what I dropped, along with the results of the experiments.
- ![cuno 0.7.0](../../../assets/news/thumbnail.svg) [cuno 0.7.0](cuno-0-7-0.md) 2026-12-18 `Release`\
  GoogleTest, Catch2 and doctest tests now run with `cuno test`, and tests now have a time limit. Sanitizers and coverage take one line in a profile, and `cuno bench` measures benchmarks too.
- ![cuno 0.6.0](../../../assets/news/thumbnail.svg) [cuno 0.6.0](cuno-0-6-0.md) 2026-12-15 `Release`\
  Workspaces that build several packages together have arrived, along with integration with Visual Studio and VS Code. Precompiled headers, unity builds, your own profiles and `[alias]` are available too.
- ![cuno 0.5.0](../../../assets/news/thumbnail.svg) [cuno 0.5.0](cuno-0-5-0.md) 2026-12-09 `Release`\
  At last, cuno runs on Linux and macOS just as it does on Windows. Five libraries have joined the recipe index: GLFW, Box2D, glm, stb and EnTT.
- ![cuno 0.4.0](../../../assets/news/thumbnail.svg) [cuno 0.4.0](cuno-0-4-0.md) 2026-12-06 `Release`\
  Existing C/C++ libraries are now usable with a single line: `cuno add`. Just `cuno add sdl3` and `cuno run`, and cuno builds SDL3 with CMake and runs it. The recipe index, license display, `cuno vendor` and custom rules have arrived too.
- ![cuno 0.3.0](../../../assets/news/thumbnail.svg) [cuno 0.3.0](cuno-0-3-0.md) 2026-12-01 `Release`\
  A package can now be a library and depend on other packages. A dependency can live in a local directory, in Git, or at a URL, and cuno looks up the hash itself and records it in `Cuno.lock`.
- ![cuno 0.2.0](../../../assets/news/thumbnail.svg) [cuno 0.2.0](cuno-0-2-0.md) 2026-11-29 `Release`\
  GCC joins MSVC and clang. cuno installs with one line of PowerShell, and `cuno self update` keeps cuno itself up to date. `cuno init` and `cuno toolchain` have arrived too.
- ![cuno 0.1.0](../../../assets/news/thumbnail.svg) [cuno 0.1.0](cuno-0-1-0.md) 2026-11-26 `Release`\
  The very first release of cuno. One `cuno.toml` takes C/C++ all the way through building, running, testing, formatting and static analysis. I also talk about why I am making cuno and what it is aiming for.
