# The build engine

This page explains how cuno's build engine differs from Ninja, when the two give different results, and how fast cuno builds, using experiments and measurements.

cuno has its own build engine and builds without Ninja or CMake ([Build specification](../specs/build.md#build-engine)). It aims to be as fast as Ninja running the same commands, and never to report success when the program is built from stale code.

## Differences from Ninja

Both engines look at what changed since the last build to decide which steps to run again. They decide in different ways.

| | Ninja | cuno |
|---|---|---|
| What it reads | A `build.ninja` written by a generator such as CMake | `Cuno.toml`, from which it plans the steps itself |
| When a step runs again | An input file is newer than the output | The recorded command or the contents of a recorded file differ |
| What it records | The step's command and its header dependencies | The step's command, the compiler's identity, the time, size and content hash of every file the step read, and the files of the same name in every directory that could be searched |

When a file's time or size differs from the record, cuno reads the file, and runs the step again if its hash differs too ([Build specification](../specs/build.md#deciding-what-changed)). As a result:

- cuno notices an edit whose modification time was set back. It checks whether the time differs from the record, not whether it is newer than the output.
- cuno does not rebuild when a file is only saved again with the same contents.
- When a source changes but the object file it compiles to does not (adding a comment with GCC, for example), cuno recompiles it and skips the link.
- cuno rebuilds when a header of the same name appears in a directory searched earlier.

## An experiment

The same project was built with cuno 0.8.0-rc.2 and Ninja 1.13.2, using MSVC. Both compile with the same flags and search the include directories `inc_a` and then `inc_b`. `main.cpp` includes `"msg.h"` and prints `MSG`. At first, only `inc_b/msg.h` exists.

```cpp
#include <iostream>
#include "msg.h"
int main() { std::cout << "A " << MSG << "\n"; }
```

After the first build, both print `A from inc_b`.

### An edit with an older modification time

We changed `"A "` to `"B "` in `main.cpp` and set its modification time one day back. A file restored from a backup, or copied with its timestamp preserved, is in this state.

| | Next build | Program output |
|---|---|---|
| cuno | Recompiles `main.cpp` | `B from inc_b` (correct) |
| Ninja | `ninja: no work to do.` | `A from inc_b` (stale) |

### A header of the same name

Next, we added a `msg.h` with a different `MSG` to `inc_a`, which is searched first.

| | Next build | Program output |
|---|---|---|
| cuno | Recompiles `main.cpp` | `B from inc_a` (correct) |
| Ninja | `ninja: no work to do.` | `A from inc_b` (stale) |

After its output is deleted and it builds again, Ninja also prints `B from inc_a`. In both cases Ninja reported a successful build, but the program that ran was built from stale code.

## Cases cuno misses

cuno also misses some changes. In these cases it reports success with stale code. The main ones are:

- A file's contents change while its modification time and size stay the same. A person editing a file does not cause this, but a tool or a test that rewrites a file quickly can.
- A header that `__has_include` did not find is created later.
- A header was included by a name that leaves a search directory with `..` (such as `#include "../common/x.h"`), and a header of the same name is created in a directory searched earlier.
- A file is added to the compiler's own include directories.
- The file system's timestamps are coarser than 2 seconds, several machines build the same tree over a shared folder, or the clock is set back.
- On Linux, only a system library that `lib-dirs` does not find (such as `libm`) is updated.
- With MSVC's incremental linking, a library linked by `#pragma comment(lib, "...")` in a source is rebuilt outside cuno within the same second as the previous link ([Build specification](../specs/build.md#incremental-linking)).
- The program of a custom rule's command itself (such as `glslc`) is replaced ([Build specification](../specs/build.md#custom-rules)).

The reasons are in the [Build specification](../specs/build.md#deciding-what-changed) and the sections linked from each item. If you run into one of these cases, run `cuno clean` and build again.

## Speed

### Measurement method

- **Same commands**: a `build.ninja` is written from the compile and link commands cuno planned, so Ninja runs exactly the same commands. Only the engine differs. Every run also compares how many steps each ran, and any difference is explained.
- **Projects**: generated C++ projects with 1,000 and 5,000 sources (every source reads one heavy header, and half of the sources read one more shared header), and Godot 4.8 (2,927 sources). For Godot, only compilation is measured; linking is not included.
- **Compilers**: MSVC 19.52 and clang 22.1.8 on Windows (clang-cl for Godot), and GCC 13.3 on Linux (WSL). Ninja on WSL is 1.11.1.
- **Machine**: AMD Ryzen 9 5950X (16 cores, 32 threads), 16 GB of memory, NVMe SSD. Nothing else was running, and the number of parallel jobs was 32 (16 for GCC on WSL). Each build was timed from outside the tool, and the median of 3 to 5 runs is shown.

### A build after editing one source

The time to build after appending a comment line to one source, measured with cuno 0.8.0-rc.2.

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

- With MSVC and clang, cuno was 0.05 to 0.3 seconds slower on the generated projects. cuno and Ninja each run one compile and one link.
- With GCC on the generated projects, cuno was faster. When only a comment is added, GCC writes a byte-for-byte identical object file. cuno sees this from the content hash and skips the link, so cuno runs one step and Ninja two. For an edit that changes the contents, cuno runs the link too.
- On Godot, cuno was 0.75 to 1.1 seconds slower. This is the time spent checking each of the 2,927 steps against its record to see whether it is up to date.

### Clean builds, builds after changing a header, and builds with nothing changed

Measured during the development of 0.8.0 (2026-12-22 to 23). The percentages are cuno's time relative to Ninja's; a negative value means cuno is faster. In "Header changed", one header read by half of the sources is changed (`core/typedefs.h` for Godot).

| Project | Compiler | Clean build | Header changed | Nothing changed |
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

Clean builds were within 3% of Ninja in every combination. Builds after changing a header were at most 3% slower, and faster than Ninja with GCC. A build with nothing changed takes about 1 second when there are thousands of steps, against about 0.1 seconds for Ninja.

How these measurements came about, and what was tried and dropped, are described in the article "[cuno's build engine and Ninja](../news/build-engine-and-ninja.md)".
