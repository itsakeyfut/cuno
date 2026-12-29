# cuno 0.8.0

*2026-12-27* `Release`

![cuno 0.8.0](../../../assets/news/thumbnail.svg)

C/C++ builds already have Ninja, a fast and proven tool. So why does cuno not use Ninja, and have its own build engine instead?

0.8.0 is a release about build speed. Against Ninja running the same commands, no combination has cuno more than 3% slower in a clean build or a build after changing a header. In some cases, such as a build after changing a header with GCC, cuno is faster. cuno's builds are finally on a par with Ninja! On large projects with thousands of steps, though, a build with nothing changed, and in most cases a build after fixing one source, still take longer than with Ninja (the reason is below).

In this post, along with the measured results, I explain why cuno chose to have its own build engine. MSVC's incremental link, a choice of linker on Linux, a build progress display and builds at low priority have arrived too.

## Why not use Ninja

### Never reporting success with old code

The main reason is that when a build says "succeeded", I want to promise that the build is correct.

Ninja runs a step again when its command changed or when an input file is newer than the output. cuno records, for every step, the command, the compiler's identity, and the time, size and content hash of every file it read. If the command or the compiler differs, the step runs again. If a file's time or size differs, cuno reads its contents, and the step runs again if the hash differs too.

I built the same project with cuno and with Ninja 1.13.2, and tried the following two things.

| What I tried | cuno | Ninja |
|---|---|---|
| Rewrote a source and set its modification time one day back (the same state as a file restored from a backup) | Compiles again | Stays at `ninja: no work to do.`, and the old code runs |
| Put a header with the same name in a directory earlier in the search order | Compiles again | Stays at `ninja: no work to do.`, and the old code runs |

In both cases, Ninja reported that the build succeeded, but what ran was the old code. I consider a build that reports success with old code worse than a slow build.

cuno has cases it does not notice too (such as when only the contents change while the modification time and size stay the same). The detailed steps of the experiment, and the list of cases cuno misses, are in the guide "[The build engine](../guides/build-engine.md)".

### cuno alone can build

cuno runs as a single executable. Write a `Cuno.toml`, and cuno alone builds your package. CMake and Ninja are used only for libraries built with CMake (recipes), and cuno fetches them itself then, so you never install them separately. If the build were left to Ninja, every build would need Ninja.

### Knowing the project lets cuno skip work

Ninja only runs the steps in a `build.ninja` written by a generator (such as CMake), and does not know the shape of the project. cuno reads `Cuno.toml` itself, builds the steps itself, and keeps a record for every step.

That difference becomes a difference in the work that can be skipped. For a file whose time changed but whose contents are the same, cuno does not run the step again. If a fixed source still produces the same object as before, cuno skips the link. This is why, in the measurements below, cuno is faster than Ninja in a build after fixing one source with GCC on the generated projects.

### What it costs

Because there is more to check, a build with nothing changed takes about 1 second against Ninja's roughly 0.1 seconds when there are thousands of steps. That is because, for every step, cuno compares the state of the files it read against the record. I accept this gap in exchange for correctness.

## On a par with Ninja

From the compile and link commands that cuno builds, I wrote a `build.ninja` and had Ninja run exactly the same commands. Only the engine differs.

- **Projects**: Generated C++ projects with 1,000 and 5,000 sources, and Godot 4.8 (2,927 sources; only the compiles are measured)
- **Compilers**: MSVC 19.52 and clang 22.1.8 on Windows (clang-cl for Godot), GCC 13.3 on Linux (WSL). Ninja 1.13.2 (1.11.1 in WSL)
- **Machine**: AMD Ryzen 9 5950X (16 cores, 32 threads), 16 GB of memory, an NVMe SSD. 32 parallel jobs (16 for GCC on WSL). The time is measured from outside, taking the median of 3 to 5 runs

The percentage is cuno's time relative to Ninja's time; a minus means cuno is faster.

| Project | Compiler | Clean build | Build after changing a header | Build with nothing changed |
|---|---|---|---|---|
| 1,000 sources | MSVC | +2.7% | +1.0% | 0.12 s (Ninja 0.05 s) |
| 1,000 sources | clang | +1.2% | +1.4% | 0.18 s (Ninja 0.05 s) |
| 1,000 sources | GCC | −2.5% | −9.0% | 0.16 s (Ninja 0.03 s) |
| 5,000 sources | MSVC | −0.4% | +1.4% | 0.99 s (Ninja 0.08 s) |
| 5,000 sources | clang | +3.0% | +2.0% | 1.10 s (Ninja 0.10 s) |
| 5,000 sources | GCC | +0.4% | −10.8% | 0.85 s (Ninja 0.12 s) |
| Godot | MSVC | +2.4% | +1.4% | 1.16 s (Ninja 0.11 s) |
| Godot | clang-cl | −1.5% | +3.0% | 0.74 s (Ninja 0.13 s) |
| Godot | GCC | −0.7% | −0.3% | 1.13 s (Ninja 0.10 s) |

The time to build after adding one comment line at the end of a source is as follows.

| Project | Compiler | cuno | Ninja |
|---|---|---|---|
| 1,000 sources | MSVC | 1.02 s | 0.97 s |
| 1,000 sources | clang | 1.38 s | 1.23 s |
| 1,000 sources | GCC | 0.76 s | 3.02 s |
| 5,000 sources | MSVC | 2.02 s | 1.84 s |
| 5,000 sources | clang | 2.93 s | 2.63 s |
| 5,000 sources | GCC | 0.99 s | 16.66 s |
| Godot | MSVC | 2.15 s | 1.08 s |
| Godot | clang-cl | 2.28 s | 1.16 s |
| Godot | GCC | 2.27 s | 1.52 s |

- cuno is faster with GCC on the generated projects because, when only a comment is added, GCC writes a byte-for-byte identical object. cuno notices from the content hash and skips the link. For an edit that changes the contents, cuno links too.
- In a build after fixing one source, cuno was 0.05 to 0.3 seconds slower with MSVC and clang on the generated projects.
- On Godot, cuno was 0.75 to 1.1 seconds slower with every compiler. As with a build with nothing changed, this is the time spent comparing all 2,927 steps against their records ("What it costs" above).

When I measured the same way before starting the work on 0.8.0 (2026-12-14), with MSVC on 1,000 sources, a build with nothing changed took 2.35 seconds and a build after fixing one source took 3.47 seconds (0.12 seconds and 1.02 seconds in 0.8.0). What I tried and what I dropped are in the article "[cuno's build engine and Ninja](build-engine-and-ninja.md)".

## MSVC's incremental link

With MSVC, unoptimized debug executables now link incrementally ([`/INCREMENTAL`](https://learn.microsoft.com/en-us/cpp/build/reference/incremental-link-incrementally)). The linker rewrites the previous executable and replaces only the objects that changed. After fixing one source in a package of 5,000 sources, the link time went from 6.41 seconds to 1.29 seconds.

- It applies to executables (test executables included) with `debug-info = true` and `opt-level = 0`. The default `dev` profile meets these conditions.
- In the following cases, cuno links with `/INCREMENTAL:NO` as before: a DLL with `kind = "shared"`, an `opt-level` other than `0`, `lto = true`, a test with `coverage = true`, `"address"` in `sanitize`, or a non-empty `link-flags`.
- The linker creates an `.ilk` next to the executable, which it uses to replace what changed.
- If the contents of any `.lib` the link reads (dependencies, workspace members, recipes, `links` libraries) changed since the last link, cuno deletes the `.ilk` and has the linker do a full link. The linker judges changes in static libraries by their timestamps to the second, so it can miss a library rebuilt within the same second and produce a program with old code.
- clang-cl and clang on Windows link with lld. lld has no incremental link, so nothing changes for them.

## Linkers on Linux: `[build] linker`

With GCC and Clang on Linux, you can now choose the linker.

```toml
[build]
linker = "mold"   # default / mold / lld
```

<video src="../../../assets/news/cuno-0-8-0/linker.webm" autoplay loop muted playsinline></video>

| Value | Added to the link | Linker used |
|---|---|---|
| `"default"` (default) | Nothing | The driver's default linker (usually the system `ld`) |
| `"mold"` | `-fuse-ld=mold` | [mold](https://github.com/rui314/mold) |
| `"lld"` | `-fuse-ld=lld` | [LLD](https://lld.llvm.org/) |

In a build after fixing one source, linking with the system `ld` takes most of the time. In a package of 5,000 sources, 17.02 of GCC's 19.22 seconds and 12.91 of Clang's 14.65 seconds were the link. With mold they became 2.58 and 1.74 seconds, and with lld 2.98 and 1.74 seconds (Ubuntu 24.04, mold 2.30.0, lld 18.1.3).

- It applies to every link of that package (executables, `shared` libraries, test executables) and to the `shared` libraries of cuno-format dependencies. Profiles with LTO or sanitizers use the same linker. To change it per profile, write `[profile.<name>.build] linker`.
- cuno looks for the linker first in the driver's directory, then on `PATH`. If it is not found, it is an error before the build (exit code 3).

```text
error: linker = "mold" was chosen, but gcc cannot find ld.mold
help: install mold, or set linker = "default"
```

- `"mold"` with GCC before 12.1, GCC's `lto = true` combined with `"lld"` (lld cannot handle GCC's LTO, so a program without LTO would be made silently), and anything other than `"default"` in a build for a target other than Linux are also errors before the build. To use it only on Linux, write it in `[platform.linux.build]`.
- `cuno doctor` shows the chosen linker, as in `Using linker mold 2.30.0 (/usr/bin/ld.mold)`.
- An installed linker is not used automatically, because mold and lld do not always make the same program as GNU `ld` (for example, which definition is chosen when two static libraries have the same function can differ). Write it in `Cuno.toml`, and everyone who builds the project uses the same linker.
- Recipe links (dependencies built with CMake) are not changed.

For what `-fuse-ld` means, see [GCC's link options](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html).

## Using the machine during a build: `priority`

Build steps (compiling, linking, archiving, CMake for recipes, custom rule commands, and clang-tidy in `cuno lint`) now run at a lower priority than normal. Even when a build uses up the CPU, the OS runs the app you are working in first, so your editor and browser do not freeze. When nothing else is going on, the build uses up the CPU, so it is hardly any slower (64 seconds became 65 seconds for a clean build of 1,000 sources).

To go back to normal priority, add the following to the project's `.cuno/config.toml` or your user-level `~/.cuno/config.toml`. It is a per-machine setting, so writing it in `Cuno.toml` has no effect (cuno prints an `unknown key` warning).

```toml
[build]
priority = "normal"   # low / normal
```

For a single build, pass it as an argument.

```sh
cuno build --priority normal
```

| Value | Meaning |
|---|---|
| `"low"` (default) | Runs at [below normal (`BELOW_NORMAL_PRIORITY_CLASS`)](https://learn.microsoft.com/en-us/windows/win32/procthread/scheduling-priorities) on Windows, and at [nice value](https://man7.org/linux/man-pages/man2/nice.2.html) 10 on Linux and macOS |
| `"normal"` | Runs at normal priority |

- The `--priority` argument takes precedence over the setting. Any other value is an error (exit code 2 as an argument, exit code 3 in the settings).
- Programs started by `cuno run`, `cuno test` and `cuno bench` run at normal priority, so that a game's behavior and benchmark numbers are not affected by other work.
- Lowering the priority frees up only the CPU. When memory runs short, reduce the number of parallel jobs with `-j`.
- There is no priority higher than normal.

## Build progress

When you build in a terminal, the last line now shows the progress.

```text
    Building [===>                          ] 4/5004: sdl3 [build 120/340], box2d [configure]
    Building [=============>                ] 1234/5004: cuno-demo
```

<video src="../../../assets/news/cuno-0-8-0/progress.webm" autoplay loop muted playsinline></video>

- A bar, and the number of steps done / the total number of steps. Steps that were found up to date and not run count as done too. Because every step is counted, the total is fixed from the start, and the number done never goes back.
- After `: ` come the packages (dependencies included) whose steps are running right now. A recipe gets its stage (`configure`, `build 120/340` and so on).
- It is not shown until 0.5 seconds after the build starts, so a build that finishes quickly never flashes the line for an instant.
- It is not shown when not in a terminal (CI, redirection) or with `--quiet`. The rest of the output does not change.

## Packages that use both C and C++: `--std c17,c++20`

The `--std` option of `cuno new` and `cuno init` now takes one C standard and one C++ standard.

```sh
cuno new mixed --std c17,c++20
```

<video src="../../../assets/news/cuno-0-8-0/std.webm" autoplay loop muted playsinline></video>

```toml
[package]
name = "mixed"
version = "0.1.0"
cxx-std = "c++20"
c-std = "c17"
```

Both keys are written, and the package is C++. In the sample, `src/main.cpp` calls a C function (`src/calc.c`). The declaration in `src/calc.h` is wrapped in `extern "C"`, so it links without changes.

- There is only one way to write it, separated by `,`. Repeating `--std` or a space-separated list is not accepted.
- Different standards of the same language (`--std c17,c23`) are an error, and nothing is created.

## `cuno --version`

`cuno --version` now also shows the commit cuno was built from, its date and the target.

```text
cuno 0.8.0 (b04897b6c 2026-12-27 x86_64-pc-windows-msvc)
```

Even with the same version, you can tell apart a release binary, a `cargo install` from a later commit, and a local build. When you report a bug, it helps a lot if you include this line. The leading `cuno 0.8.0` form does not change, so scripts that read the version keep working.

## Other changes for speed

- **A file that gathers the records**: besides the per-step records, cuno gathers the records into one file per profile, `target/<profile>/.cuno-records`. A build with nothing changed answers from this file, without opening the per-step records one by one. The per-step records are the source of truth, and the gathered file is not used once it is found to be stale.
- **Remembering the cl.exe check**: the version read from cl.exe is remembered in the output directory, and cl.exe is not run again as long as its file has not changed. Visual Studio's installations are still checked every time, as before.
- **Reading file states without opening the files**: on Windows where [`GetFileInformationByName`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyname) is available (Windows 11 24H2, Windows Server 2025), cuno reads the time and size without opening the file. On Windows without it, cuno reads them the old way.
- **`compile_commands.json` is written alongside the build**: the first step starts sooner. Warnings about `compile_commands.json` now appear after the build output.
- **Recipes' CMake builds follow `-j`**: previously, they ignored `-j`, and the Ninja inside ran with its own default parallelism. Now they start once the other running steps have finished and take every job slot. No other step starts until they end.

## Fixes

- When a generated header was rewritten with the same time and size under another spelling of its path, its object could be left stale (MSVC lowercases paths, clang keeps the `#include` case, and there are 8.3 short names too).
- A file written under another spelling of its path could be judged by an old record.
- `cuno doctor` and `cuno toolchain list` at a workspace's root now choose each member's compiler, as the build does.
- Making the files for editors no longer looks for the rules' programs. IntelliSense's options are also quoted correctly.
- Executables and packages can no longer be named `bench` or `coverage`, because cuno makes directories of those names in the profile's directory. The refused names, with `gen`, `lib`, `obj` and `test`, now come from one list.

## Notes on upgrading

Most projects work as they are, without rewriting anything. Keep the following in mind.

- **If an executable or a package is named `bench` or `coverage`, rename it.** 0.8.0 refuses those names. An executable's name can be changed with `name` in `[[bin]]`.
- **The first build rebuilds everything.** When the cuno version changes, the records of the previous version are not used.
- **Builds run at low priority.** To build at normal priority as before, write `[build] priority = "normal"` in `.cuno/config.toml` or pass `--priority normal`.
- **An `.ilk` appears next to MSVC debug executables.** It is a file for the incremental link, and you may delete it (the next link just becomes a full link).

## What's next

In the next version, I will work on safety.

The checks that compilers, sanitizers and static analysis already have (treating warnings as errors, runtime hardening, sanitizers, static analysis) will be easy to set up from `Cuno.toml`. ThreadSanitizer (`sanitize = ["thread"]`) will be supported too, and I will also write down clearly what cuno's settings can and cannot catch.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.7.0...v0.8.0) lets you follow every commit and the PRs linked to it.
