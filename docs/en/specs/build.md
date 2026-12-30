# Build

This page defines how cuno builds: the build engine, incremental builds and how changes are detected, how the settings in `Cuno.toml` map to each compiler's flags, custom build steps, output and the output directory, and profiles. The [Configuration files specification](manifest.md) is the source of truth for the exact item names of each setting (the examples on this page are an overview).

## Build engine

**cuno has its own build engine**. It works standalone and does not require Ninja / CMake.

A choice between it and Ninja is not adopted.

- Reason: we judged that it is not worth the behavioral drift between two paths, plus the testing and maintenance burden.

**Build graph construction and execution are separated**.

- Reason: so that compile_commands.json is produced from the graph without executing it. We think that a Ninja backend, if one is ever added, could be produced from the same graph.

## Incremental and parallel builds

Header dependencies are obtained from `-MD`-style dependency files for GCC / Clang, and from `/sourceDependencies` (JSON output; VS 16.7 or later) for MSVC. clang-cl uses clang's `-MD` too, through `/clang:`.

- Reason: clang-cl does not use `/showIncludes` because a file read by `#embed` does not appear in its output, so a change to it would be missed (it does appear in a `-MD` dependency file).
- Reason: MSVC does not use `/showIncludes` because on the Japanese edition of Visual Studio the output is in Japanese (「メモ: インクルード ファイル:」), making it language-dependent.

Only what has changed is recompiled. Compilation runs in parallel.

### Parallelism and priority

The number of steps run at once (the number of parallel jobs) is set by `-j` or `[build] jobs` ([Configuration files specification](manifest.md)), and defaults to the number of CPU cores.

A recipe's CMake build (`cmake --build`, including the install) uses all of the parallel slots. It starts only after every other running step has finished, and no other step starts until it finishes. CMake is given `--parallel <jobs>`. The configure step uses one slot, like any other step.

- Reason: without the number of jobs, the Ninja inside the recipe runs with its own default (the number of logical processors plus 2) and exceeds the number set by `-j`. If two recipes run at once, it is twice that. Using all of the slots keeps the recipe's work and the other steps together within `-j`.
- `--parallel <jobs>` is not part of the command used to decide whether a step changed. Changing only `-j` does not rebuild a recipe.

The build steps (compiling, linking, archiving, a recipe's CMake, a custom rule's commands, and clang-tidy in `cuno lint`) run at a lower priority than normal. On Windows this is "below normal" (`BELOW_NORMAL_PRIORITY_CLASS`); on Linux and macOS it is a nice value of 10. On every OS, if cuno already runs at a lower priority than that, the steps keep that priority. If the OS refuses to change the priority, the steps run at cuno's own priority, and the build does not stop. The user's programs that `cuno run`, `cuno test` and `cuno bench` run, run at normal priority.

- To build at normal priority, pass `--priority normal` or set `[build] priority = "normal"`. The argument takes precedence over the setting. The only values are `low` (the default) and `normal`; any other value is an error (exit code 2 as a usage error for the argument, exit code 3 for the setting).
- Reason: users often do other work while a build runs. Even when the build uses all of the CPU, the OS runs the application being used first, so it does not stall. When the user is doing nothing else, the build uses all of the CPU, so it is barely slower (a clean build of 1,000 sources went from 64 seconds to 65).
- Reason (the user's programs are not lowered): so that benchmark measurements and the behaviour of a game do not depend on other work.
- Priority yields only the CPU; it does not prevent running out of memory. In that case, reduce the number of parallel jobs.
- No priority above normal is offered.
  - Reason: raised, the build would run before the application the user is working in and stall it. On Linux and macOS, raising a process above normal needs administrator rights.

On Windows, the build's steps (the same ones as above) that are running when cuno ends, and the programs they start, end with cuno. This holds when cuno is killed from Task Manager or with `Stop-Process` too. It holds for the other tools cuno starts, such as probes, too.

- Reason: a compiler left running kept its output open, so the next build could not write it and failed (cl's `C1083 ... Permission denied`). A compiler left running that writes its output later can also overwrite what the next build made with old content (#1122).
- Programs that a finished step left running are not ended. Examples are the `mspdbsrv.exe` that cl starts when `[build.msvc] flags` has `/Zi`, and a compiler cache's server.
  - Reason: these are shared with other steps and with other builds running at the same time. Ending them each time cuno ends would make another build that uses them fail (cl's `C1090` for `mspdbsrv.exe`).
  - If a step that was running when cuno was killed started one, it ends too, and another build that shares it may fail.
- The user's program that `cuno run` runs is not included, and keeps running when cuno ends. The tests `cuno test` runs already end with cuno, through a job object for each test.
- When a step cannot be tied to cuno (a job object cannot be made, for example), this is not an error, and the step runs untied.
- On Linux and macOS, the build's steps run in cuno's process group. The terminal's Ctrl+C, Ctrl+Z and Ctrl+\ reach cuno and the steps, as before. `SIGTERM` and `SIGHUP`, which reach cuno alone, are passed on to the steps by cuno before it exits.
  - When cuno leads its process group (run from a shell), they are sent to that group. They reach the steps and the programs those started, and a Ninja passes them on to what it started.
  - Otherwise (run from inside a script, for example) the group is the parent's, so it is not signalled, and they are sent to the running steps alone. Programs the steps started may be left.
  - Reason: an IDE's stop button and `kill` send `SIGTERM` to cuno alone, so cuno alone ended and the compiler (GCC's `cc1plus`, for example) was left running (#1171). Moving the steps into process groups of their own would, among other things, keep the terminal's Ctrl+C from reaching a Ninja, leave a step that reads the terminal (an ssh passphrase prompt, for example) stopped forever, and keep Ctrl+Z from pausing the build, so they are not moved.
  - When cuno is ended with `SIGKILL`, it can do nothing, so the steps that were running are left running.

### Deciding what changed

For each step (compiling one source, linking one executable), cuno records the following, as of when the step last succeeded.

- The command line
- Each input's modification time, size and content hash

The command line recorded is the arguments, the compiler's location and version, and the environment variables `INCLUDE` / `LIB` / `LIBPATH` that cuno builds. The flags that make Clang and GCC color their output ([Commands specification](commands.md#format)) are not part of it.

- Reason: the environment variables are included because when the Windows SDK or the MSVC toolset is updated, the headers and libraries read change while the arguments stay the same.

On GCC, the location, size and modification time of each runtime file linked into every program (those of `crt2.o`, `libmingw32.a`, `libmingwex.a`, `libgcc.a`, `libgcc_eh.a`, `libstdc++.a`, `libstdc++exp.a`, `libwinpthread.a` and `libucrt.a` that are found in GCC's library directories) are also part of the command line.

- Reason: MSYS2 updates them without changing GCC's version.

On Linux Clang, the list of Clang's own include directories ("Which names" below) is also part of the command line.

- Reason: installing a newer libstdc++ changes the directories Clang searches (from `/usr/include/c++/13` to `/usr/include/c++/14`) and the standard headers it reads, with Clang's version and the arguments unchanged.

The inputs recorded are, for a compile, the source and every header it read (the header dependencies above). For a link, they are the object files, the dependencies' library files ([Dependencies specification](dependencies.md#building-together-with-dependencies)) and the libraries of `links` found in `lib-dirs`.

A library found in `lib-dirs` is the first library file found, searching `lib-dirs` in order. The names looked for in each directory, and their order, are as follows.

| OS and compiler | Names looked for (in this order) |
|---|---|
| MSVC and Clang on Windows | `<lib>.lib` |
| GCC on Windows | The order its `ld` searches: `lib<lib>.dll.a`, `<lib>.dll.a`, `lib<lib>.a`, `<lib>.lib`, `lib<lib>.lib`, `lib<lib>.dll`, `<lib>.dll`. `-Wl,--verbose` shows this order |
| Linux (any compiler) | `lib<lib>.so`, `lib<lib>.a`, the order in which `ld` and lld search for `-l<lib>` |

On Windows, those not found (system libraries such as `kernel32`) are identified by `LIB` above (on GCC, where they ship with GCC, by the compiler's version and the runtime files above). On Linux, those not found (system libraries such as `libm`) are not identified yet. When only a system library is updated, nothing is relinked.

The next build runs only the steps for which one of these holds.

- There is no record, or the output is missing
- The command line differs from the record (a setting, the compiler or the profile changed)
- An input's modification time or size differs from the record, and its content hash differs too
- A file with the same name as a header or library it read has newly appeared in another place that is searched (below)

**Same-named files appearing**: when a file with the same name appears in a place the search reaches earlier, the next compile reads that one instead. Recording only the files read would miss this and report success with the old code. So for each step, cuno checks the following.

**Where it looks**: for a compile, `include-dirs`, the default include paths (below), and the directories holding the source and the headers it read (because `#include "..."` searches from the directory of the including file). The compiler's own directories (`INCLUDE`, and the directory of the headers bundled with Clang and clang-cl on Windows, `lib/clang/<major version>/include`) are not included. For a link, `lib-dirs`.

The directory of the bundled headers is `lib/clang/<major version>/include` beside the `bin` that holds the compiler; when it is not there, cuno asks Clang (`-print-resource-dir`).

- Reason: on Windows, asking takes tens of milliseconds each time, and it would be paid on every build. The LLVM distributions of the Clang versions cuno supports (17 and later; [Toolchain specification](toolchain.md#minimum-compiler-versions)) use this layout, and asking only when it does not match means the location is never mistaken.

**Which names**: for each file read, the following names.

- Its path relative to the directory of `include-dirs`, of the default include paths or of `INCLUDE` that holds it (`sub/cfg.h` for `#include "sub/cfg.h"`).
- On GCC, GCC's own include directories ([Toolchain specification](toolchain.md#mingw-gcc)) are used in place of `INCLUDE`. On Linux Clang too, Clang's own include directories (those Clang lists for `-E -v -x c++`, as GCC does) are used.
- For a file in the directory of the headers bundled with Clang and clang-cl on Windows, its path relative to that directory.
- For a file where the compiler is installed (the parent of the `bin` that holds the compiler) and under none of these (libc++'s headers for a Linux Clang given `-stdlib=libc++`, for example), its file name. Where the compiler is installed is not left out of the places checked: `include-dirs` under it are checked too.
- A header found only in the including file's directory is not checked. `#include "..."` searches there first, so no place is searched ahead of it.
- For a link, the library file names above for every name in `links` (including one not found in `lib-dirs` and read from the system).

If any combination of these places and names that did not exist when the record was made now exists, the step runs. One that already existed then (one later in the search order, which was not read) does not count as a change. But if one of them was modified at or after the time the step started (see below), the step is not recorded, as with an input (whether the compiler saw it before or after it was made cannot be told).

- Reason: the search order differs between compilers. Checking every place that may be searched, without reproducing the order, and looking only at what differs from the time of the record misses nothing on any compiler, and does not rerun a step every time because of an unrelated file of the same name. The only extra runs come when a file with the same name as a header or library read newly appears in a place later in the search order.

An input whose modification time or size alone differs, with the same hash, is unchanged, and its record is updated.

A step that fails is not recorded. The next build always runs it.

Nor is a step recorded when one of its inputs was modified while it ran (whether the compiler read it before or after the change cannot be told). The next build runs it.

**The time a step started** is measured on the file system's clock. Just before a step starts, cuno creates a new empty file (`<output>.cuno-start`) beside the step's output and takes the earlier of that file's modification time and the clock of cuno's process at that moment as the time the step started. An input modified at or after this time is treated as modified while the step ran. When this file cannot be created, or its modification time is 2 seconds or more behind the process's clock, the start is measured on the clock of cuno's process, and an input modified at or after 2 seconds before it is treated as modified while the step ran, whatever the sub-second part of its modification time.

- Reason: an input's modification time is stamped by the file system's clock, which ticks differently from the clock cuno's process reads. A file saved just after the start can carry a time earlier than the start as the process's clock measures it (by a few milliseconds to a dozen or so on Windows). Comparing two times stamped by the same file system's clock does not confuse the two ticks. With the process's clock and a 2-second margin, any input saved less than 2 seconds before the start keeps the step from being recorded, so a step compiled by the build right after an edit is compiled again by the next build (#871).
- Reason (taking the earlier): when the output directory is on a volume whose clock differs from the inputs' (a network share, for example) and that clock runs ahead, the file's modification time alone mistakes an edit made while the step ran for one made before the start, and the stale result is judged up to date. When the process's clock is earlier, the comparison uses it, and the mistake is not made. Conversely, when that clock is far behind, every input looks modified while the step ran and everything is silently compiled again on every build, so the file is not used when it is 2 seconds or more behind.

An input whose modification time has a sub-second part of exactly 0 is taken to be on a file system with a coarse clock (2-second units on FAT), and is treated as modified while the step ran if it was modified at or after 2 seconds before the time the step started.

- Reason: when an input is on a file system with a coarse clock, other than the one holding the file the start was measured by, its time is truncated, and a file saved just after the start looks earlier than the start. A sub-second part of exactly 0 also comes from a tool that sets times in whole seconds. The margin is not needed there, and costs only compiling once more on the next build.

An input that cuno itself finished writing earlier in the same build, before the step started (such as the objects a link reads, or a source or header a custom rule generated), is not treated as modified while the step ran.

- Reason: cuno finishes writing it before the step starts, so it cannot race a user's edit.

**Deciding by the state at the start of the build**: to decide whether a step runs, the modification time and size of an input are checked only once per file in a build, and that build's decisions use those values. If an input is edited during a build, that build still decides by the state at its start, and the edit is found as a change by the next build (the record holds the state at the start). A file cuno writes during the same build (an object, or a header a custom rule generates) is written before any step that reads it is judged, since a step is judged only once the steps it waits for are done, so it is judged by its value as written.

- Reason: checking the modification time of every input for each step made a build with nothing changed check the same headers as many times as there are steps, and the more parallel it ran, the slower it got (#868). An edit during a build that is not picked up by that build is always picked up by the next, so the build never keeps reporting success with stale code.

When a step that ran is recorded, the modification time and size of its inputs are checked again, and if any differs from what the build first saw, the step is not recorded. It runs in the next build. The outputs of the steps it waited for are not checked again (cuno finished writing them before the step started, so they do not race a user's edit).

- Reason: the record holds the state at the start of the build, so when an input is edited during the build and changed back while the step runs, the step read the edited content but the record is of the original. In the next build the modification time differs but the content's hash matches the record, so the stale object was taken as up to date (#1121). Only the inputs of steps that ran are checked again, so a build with nothing changed is as fast as before.

A step is also not recorded when one of its inputs is dated after the moment the step finishes and is recorded (in the future), since its time cannot tell whether it was modified while the step ran. Every build runs that step until that input's time has passed.

Each build then prints the following warning once per file. `<path>` is relative to the project root; a file outside it is given as an absolute path.

```text
warning: <path> is dated in the future, so what reads it is built again on every build until then
```

When one step read several files dated in the future, each of them is reported. A same-named file in a place the search could look ("Same-named files appearing" above) whose modification time is in the future is treated the same way, with the same warning. The exit code does not change.

- Reason: future times come from a clock that ran ahead (and was corrected later), archives or checkouts extracted with their times, network shares whose clock runs ahead, and the like. With a future time, the time cannot tell whether the input was edited while the step ran, so recording the step could report success with the old code. Running it again instead of recording it keeps the result correct, and the warning says why (fixing the time, with `touch` for example, stops it).

The output of a successful step (warnings the compiler printed, for example) is also kept with its record, and a step that is up to date and does not run shows that output as is ([Commands specification](commands.md#format)). Nothing is kept for a step that printed nothing.

`cuno check` steps (checking one source) are judged the same way. A check produces no output, so when it succeeds cuno puts an empty file in place of the output. Like the records, this file is internal to cuno.

Reason:

- Judging only whether an input is newer than its output misses a file put back with an older modification time (restored from a backup, for example), and reports success with the old code. Comparing with the recorded values catches a time that went backwards too.
- Hashing everything on every build would read the standard and Windows headers (thousands of files) even when nothing changed. Inputs whose time and size match are not read.
- What it misses is the following, and then it reports success with the old code.
  - A file whose content changed while its modification time and size stayed the same. The modification time stays the same only when, after the record, the file is rewritten to the same size within one tick of the modification time (see the reason for the 2-second margin above), which never happens through a person's editing. It can happen when a tool or a test rewrites a file quickly.
  - A header that `__has_include` did not find, created later. No file was read, so there is no name to check.
  - A header read through a name that leaves a search directory with `..`, such as `#include "../common/x.h"`, when a same-named header is created where the search finds it first. The names checked are relative paths inside a search directory; a name with `..` is not checked.
  - A file added later to the compiler's own directories (`INCLUDE`, or the directory of the headers that ship with Clang). These are not among the places checked. An update of the toolset or the SDK changes the value of `INCLUDE`, and an update of Clang changes the compiler's version, so either shows up as a different command line.
  - A file read by inline assembly's `.incbin` is changed. It does not appear in the compiler's dependency file, so it is not recorded as an input. To embed a file's content in the program, use `#embed` (MSVC's cl does not support it) or a [custom rule](#custom-rules) that generates a source or header from the file, and its changes are picked up.

The records are kept inside the output directory (`target/<profile name>/`). Their format is cuno's own and not meant for users to read. A record from another cuno version, or one that cannot be read, is treated as absent (the step runs).

**The file that collects the records**: besides the per-step records, cuno keeps a file that collects them, `.cuno-records`, in the profile's directory (`target/<profile name>/`). It is read once when a build starts, and written at the end only when it gains contents a later build can use (written to a temporary file, then put in place). The per-step records are what is correct; the collected file only saves the work of reading them. A collected file that cannot be read, or that comes from another cuno version, is treated as absent.

- For each step, it holds the contents of that step's record, a stamp (the modification time and size of the record's file, taken just before its contents were read), and the time it was read (the start time of the build that read it). The build's start time is measured with the file system's clock: at the very start of the build, cuno creates `.cuno-records-start` anew and takes its modification time. When it cannot be created, the collected file is not used.
- When deciding a step, cuno uses the collected file's contents only when the modification time and size of that step's record file equal the stamp, and the stamp's time is at least 2 seconds before the time it was read. Otherwise it reads the per-step record.
- When writing, cuno keeps the steps decided in that build, plus those from other builds (`test`, members not selected with `-p`, dependency recipes) whose stamp still matches the record's file.
- Reason: in a build that does nothing, reading and parsing the per-step records one by one takes a large share of the time (70–100 ms with 1,000 sources). Most of a record is the same paths and times repeated, so writing each only once cuts the amount read to about a thirtieth.
- Reason (stamp): when a step runs, its record file is deleted first and written anew when it finishes, so its modification time changes. If an interrupted build, or another build running at the same time, has rewritten a record, the old contents in the collected file are not used. Using an output's modification time as the stamp would miss a rewrite of an output written with its time preserved (an archive extracted with its times, and so on), and report success with stale code.
- Reason (2 seconds): on a file system with a coarse clock (FAT32 counts in 2-second ticks), a record rewritten within the same tick keeps the same modification time. If the stamp is at least 2 seconds old when the record is read, any later rewrite falls into a different tick. The time it was read is measured as the start time of the build that read it, not the time it was written, because a slow build running at the same time can later write contents it read before the record was rewritten within the tick. Until 2 seconds after a build that ran steps, a build with nothing to do also reads the per-step records and does not write the collected file (it would gain nothing usable). The first build after that writes it, and after that it settles.
- What this misses: a file system whose modification times are coarser than 2 seconds; several machines building the same tree over a shared folder without a shared cache of file state; and a clock set back. On a file system whose modification times do not move at all, the stamp is never earlier than the time it was read, so the collected file is not used.

With `-v`, for each step that runs, the first point where it differs from its record is shown before its `Running` line, as a status line `Dirty <output>: <reason>` (`<output>` is the path of the step's output, relative to where the build runs; paths are shown as the step read them, not replaced by where a link leads). Nothing is shown for a step decided up to date. The reason is the very branch at which the decision found the step not up to date, and is one of the following.

| Reason | Shown as |
|---|---|
| No record that can be read (a first build, a failure last time, an input rewritten while the step ran, a record not kept because of a file dated in the future) | `no record of an earlier build` |
| The command line (the compiler's location and version included), or the environment that affects the compiler, differs | `the command changed (the compiler, its arguments or its environment)` |
| The output, or a file made with it, is missing | `` `<path>` is missing `` |
| An input that was read has other contents | `` `<path>` changed `` |
| An input read before cannot be read | `` `<path>` cannot be read `` |
| A file of the same name appeared in a place searched for a file that was read (earlier or later in the search; "Same-named files appearing") | `` `<path>` appeared where a file the step read is searched for `` |

- Reason: when more, or less, is rebuilt than expected, the user has no other way to find out why than to delete `target/`. A reason worked out apart from the decision could disagree with it, so the value the decision returns is shown as it is.

## Default include paths

Include paths that cuno always adds, separately from `include-dirs` in `Cuno.toml`.

| Path | Reason |
|---|---|
| `src/` | So that headers of the package body can be referenced like `#include "calc.h"` |
| The rules' generated-files directory (only when the package has rules) | So that headers made by rules can be referenced ([Custom rules](#custom-rules)). It comes after `src/`, so when both have the same name, the one in `src/` is found |
| `include/` | The public headers of a `[lib]` package (`[lib] public-headers`; [Project layout specification](project-layout.md#libraries)) |
| Generated-files directories of dependencies whose rules ran | So that headers made by dependencies' rules can be referenced ("A dependency's rules" under [Custom rules](#custom-rules)). For each dependency, it is placed right before that dependency's public header directories. This is the same order as the dependency's own compile (`src/`, the generated-files directory, then the public headers), so even when a header of the same name is in both, the dependency and the package using it find the same one |
| Public header directories of dependencies | So that the headers of dependencies (dependencies of dependencies included) can be referenced ([Dependencies specification](dependencies.md#building-together-with-dependencies)) |
| Bundled header location (`<cuno home>/include/<cuno version>/`) | **Always added, even in normal builds**, so that writing `#include <cuno/test.h>` without wrapping it in `#ifdef CUNO_TEST` does not break the normal build |

## Settings and flags

How the settings in `Cuno.toml`, and the flags cuno always adds, become each compiler's arguments. The flag mappings are written only here; other documents link to this section.

`clang` is the GNU-style Clang (targeting `x86_64-pc-windows-msvc` on Windows; on Linux, the compiler's default, and cuno passes no `--target`; [Toolchain specification](toolchain.md#linux)). `GCC` is, on Windows, MinGW-w64 GCC (targeting `x86_64-w64-mingw32`; [Toolchain specification](toolchain.md#mingw-gcc)).

Every mapping was checked with the real cl, clang-cl, clang and GCC.

### Always-on flags

| When | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| Always | `/nologo` `/utf-8` | `/nologo` `/utf-8` `--target=x86_64-pc-windows-msvc` | `--target=x86_64-pc-windows-msvc` | `-pipe` ([Toolchain specification](toolchain.md#mingw-gcc)) |
| For C++ | `/Zc:__cplusplus` | `/Zc:__cplusplus` | — | — |
| Build / `check` | `/c` / `/c` (the same as the build; see below) | `/c` / `/Zs` | `-c` / `-fsyntax-only` | `-c` / `-c` (the same as the build; see below) |
| Language (per source) | `/TC` / `/TP` | `/TC` / `/TP` | `-x c` / `-x c++` | `-x c` / `-x c++` |
| Object file (when building) | `/Fo<obj>` | `/Fo<obj>` | `-o <obj>` | `-o <obj>` |
| Header dependencies (when building and for `check`) | `/sourceDependencies <file>` | `/clang:-MD /clang:-MF<file>` | `-MD -MF <file>` | `-MD -MF <file>` |

`--target=x86_64-pc-windows-msvc` is added on Windows only. On Linux no `--target` is added, and the compiler builds for its default target ([Toolchain specification](toolchain.md#linux)).

The header dependency file `<file>` is the object file with its extension replaced by `.json` (MSVC) or `.d` (clang-cl, clang, GCC). `check` uses the same name too.

- Reason: so that `check`, which produces no object file, also avoids rechecking unchanged sources by the same mechanism.

MSVC's and GCC's `check` run the build's own compile (the same command, the same object file) without linking. The objects and records it produces are the build's own, so the build that follows only links.

- Reason: MSVC's `/Zs` does not emit the diagnostics raised during code generation. For example, C4716 for a function that returns no value, under the default settings, and C4700 and C4701 for uninitialized variables and C4715 for a function with a path that returns no value, under `warnings-as-errors`, fail a build but do not appear with `/Zs`. With `/Zs`, `check` would report success and the build would then fail. clang-cl's `/Zs` and clang's `-fsyntax-only` do emit them, so there `check` stays fast and does no code generation.
  - GCC is the same, for the same reason. Diagnostics such as out-of-bounds array accesses (`-Warray-bounds`) and buffer overflows (`-Wstringop-overflow`) are raised during optimization, so they do not appear with `-fsyntax-only`, and only the build with `-O2`, `-Wall` and `warnings-as-errors` fails.
- Cost: MSVC's and GCC's `check` are slower than `/Zs` and `-fsyntax-only`, since they do code generation. But the objects it produces are not thrown away; the build uses them, so the build after a `check` does not repeat the same work.

The flags of this table (the language, the source, the object file and the header dependencies) come after `[build.<compiler>] flags`. cuno reads the dependency file, so cuno's win over a user's `-MF` and the like. When a dependency file holds several rules (a user's `-MP`, for example), only the first is read.

### Compiling

| Setting | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| `cxx-std` `c++17` / `c++20` / `c++23` | `/std:c++17` / `/std:c++20` / `/std:c++23` (cl 19.52 or later) | `/std:c++17` / `/std:c++20` / `/clang:-std=c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23` (GCC 11 or later) |
| `c-std` `c11` / `c17` / `c23` | `/std:c11` / `/std:c17` / `/std:clatest` (cl 19.37 or later) | `/std:c11` / `/std:c17` / `/clang:-std=c2x` | `-std=c11` / `-std=c17` / `-std=c2x` | `-std=c11` / `-std=c17` / `-std=c2x` |
| `warnings` `default` / `all` / `pedantic` | None / `/W4` / `/W4 /permissive-` | None / `/W4` / `/W4 -Wpedantic` | None / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` | None / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `/WX` | `/WX` | `-Werror` | `-Werror` |
| `defines`, test builds (`CUNO_TEST`) | `/D<define>` | `/D<define>` | `-D<define>` | `-D<define>` |
| A C file of a test build (a value per file; [Testing specification](testing.md#common-rules)) | `/DCUNO_TEST_UNIT=<value>` (just before the source) | — | — | — |
| Include paths (`src/`, the rules' generated-files directory, the public header directories of `[lib]`, for each dependency, the generated-files directory of a dependency whose rules ran and that dependency's public header directories ([Dependencies specification](dependencies.md#building-together-with-dependencies)), the bundled header location, `include-dirs`, in that order) | `/I<dir>` | `/I<dir>` | `-I<dir>` | `-I<dir>` |
| The public header directories of a library from the recipe index (as system headers, after the include paths above; with `exceptions` or `rtti` set to `false`, among the include paths above instead; [Dependencies specification](dependencies.md#building-together-with-dependencies)) | `/external:I<dir>` (with `/external:W0` once when there is any) | `/external:I<dir>` (likewise) | `-isystem<dir>` | `-isystem<dir>` |
| `runtime` `dynamic` / `static` (Windows only; see below) | `/MD` / `/MT` | `/MD` / `/MT` | `-fms-runtime-lib=dll` / `-fms-runtime-lib=static` | None (given when linking; see below) |
| The sources of a `[lib] kind = "shared"` package (Linux only; [Project layout specification](project-layout.md#libraries)) | — | — | `-fPIC -fvisibility=hidden` | `-fPIC -fvisibility=hidden` |
| The sources of a `[lib] kind = "static"` package (Linux only) | — | — | `-fPIC` | `-fPIC` |
| `exceptions` (C++) `true` / `false` | `/EHsc` / `/we4530 /D_HAS_EXCEPTIONS=0` | `/EHsc` / `/D_HAS_EXCEPTIONS=0` | None / `-fno-exceptions -D_HAS_EXCEPTIONS=0` | None / `-fno-exceptions` |
| `rtti = false` (C++) | `/GR- /we4541` | `/GR- -Werror=rtti` | `-fno-rtti` | `-fno-rtti` |
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `/Od` / `/O2` / `/O2` / `/O2` / `/O1` | Same as MSVC | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `/Z7` | `/Z7` | `-g` | `-g` |
| `debug-assertions = false` | `/DNDEBUG` | `/DNDEBUG` | `-DNDEBUG` | `-DNDEBUG` |
| `lto = true` | `/GL` | `-flto` | `-flto` | `-flto -ffat-lto-objects` |
| `[build.<compiler>] flags` | After the flags made from settings, as given | After the flags made from settings, as given | After the flags made from settings, as given | After the flags made from settings, as given |

On Linux, no compiler gets the `runtime` row's arguments when compiling. `runtime = "static"` links GCC's runtime and the C++ standard library in, at the link ("Linking" below).

- Reason: `-fms-runtime-lib` chooses MSVC's C runtime, which means nothing to Clang on Linux. Given it, Clang warns `argument unused during compilation`, and with `warnings-as-errors` every compile fails (checked with Clang 18 on Ubuntu 24.04). On Linux, whether the runtime is linked in is decided at the link, not when compiling ("Linking" below).

The sources of a `[lib] kind = "shared"` package (the body, the entry files and the tests; the body is also used for the executables and tests) are compiled on Linux with `-fPIC -fvisibility=hidden`. They come right after the `runtime` row.

- Reason: `-fPIC` is needed by objects that go into a `.so`. `-fvisibility=hidden` makes only what `<NAME>_API` marks public ([Project layout specification](project-layout.md#libraries)).

The sources of a `[lib] kind = "static"` package are compiled on Linux with `-fPIC` too (at the same place; without `-fvisibility=hidden`).

- Reason: a static library may be linked into the `.so` of a shared library that depends on it. When objects that are not position-independent (including Ubuntu's GCC and Clang default, `-fPIE`) use global data, the `.so` fails to link with `relocation R_X86_64_PC32 against symbol ... can not be used when making a shared object; recompile with -fPIC` (checked with GCC 13 on Ubuntu 24.04). Where the library will be linked in is not known when it is built, so the flag is always given. `-fvisibility=hidden` is not given because a static library marks nothing public with `<NAME>_API` (it is empty), and hiding would make it unreachable to the users of a `.so` that links it in.

### Hardening

`hardening = "standard"` ([Configuration files specification](manifest.md#build)) gives the following to the compiles of the sources of the root package and of the dependencies cuno builds with it (path dependencies, workspace members). The link and the builds of recipes are not changed.

| Check | MSVC, clang-cl, clang on Windows (MSVC STL) | GCC, clang on Linux (libstdc++) | Apple Clang, clang on macOS (libc++) |
|---|---|---|---|
| The standard library's bounds checks (C++) | `_MSVC_STL_HARDENING=1` | `_GLIBCXX_ASSERTIONS` | `_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST` |
| `_FORTIFY_SOURCE` | none | `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3` | the same |
| Stack protection | none for cl and clang-cl (`/GS` is on by default); `-fstack-protector-strong` for clang on Windows | `-fstack-protector-strong` | the same |

- The standard library's column is chosen by the standard library the target uses. clang on Windows (the MSVC target) uses the MSVC STL, and MinGW's GCC uses libstdc++. C sources are not given the standard library's define.
- The MSVC STL's hardening exists from Visual Studio 2022 17.14 (MSVC toolset 14.44, cl 19.44). With an older toolset, `hardening = "standard"` is an error (exit code 3), when writing `compile_commands.json` too.

  ```text
  error: `hardening = "standard"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is <version>
  help: use Visual Studio 2022 17.14 or later, or set hardening = "none"
  ```

  - Reason: an older STL ignores the define silently, and a build without the checks succeeds.
- The root's value is used, not the dependency's `hardening`.
  - Reason: of the standard library's inline functions, only one copy is linked into a program. If only a dependency is hardened, in a build without optimization the linker keeps the root's copy without the checks, and even an out-of-bounds access inside the dependency does not stop the program (seen with MSVC, clang-cl and clang).
- When a package defines that standard library's macro (`_MSVC_STL_HARDENING` and the like) itself in `defines` or `flags`, cuno gives none, and its value stands.
- `_FORTIFY_SOURCE` is given only to an optimized build (`opt-level` other than `0`).
  - Reason: it does not work in a build without optimization, and glibc warns `_FORTIFY_SOURCE requires compiling with optimization (-O)`, which fails the build under `warnings-as-errors`.
  - `-U` comes first because a distribution's GCC may define it by default, and defining it again is a warning, which fails the build under `warnings-as-errors`.
  - The level is the highest, `3`. Ubuntu 24.04's GCC already defines `3` by default for an optimized build, so a lower level would weaken the check.
  - When a package defines `_FORTIFY_SOURCE` itself in `defines` or `flags` (`-U` included), cuno gives none, and its value stands.
  - MinGW's GCC before 12 does not support level `3`. MinGW's headers then warn that level `2` is used, which presumably fails the build under `warnings-as-errors` (read in the headers only, not run).
- clang on Windows (the GNU-style driver), unlike cl and clang-cl, does not protect the stack by default (seen with clang 22).
- In a profile whose `sanitize` holds `"address"`, `_FORTIFY_SOURCE` is not given.
  - Reason: AddressSanitizer checks the same functions itself. With both, which of them reports differs by compiler.
- MSVC's `/sdl` is not given.
  - Reason: `/sdl` makes the warnings on deprecated functions (`strcpy` and the like) errors, so compiling stops on MSVC alone. Only checks at run time are added, and the result of compiling is not changed. Not using unsafe functions is checked by lint's `no-unsafe-functions` rule ([Development tools specification](dev-tools.md#rules)).
- How a program a check catches stops differs by compiler. In a test, each fails like any other crash.
  - The MSVC STL's bounds checks: `__fastfail` with cl (exit code `0xC0000409`), and `__builtin_verbose_trap` with clang-cl and clang (`0xC000001D`, illegal instruction).
  - libstdc++'s bounds checks, `_FORTIFY_SOURCE` and stack protection: `abort` (`0xC0000409` with MinGW on Windows).
- libc++'s `_LIBCPP_HARDENING_MODE` exists from libc++ 18, and an older libc++ ignores it silently. Not verified on macOS.

### Sanitizers

A profile's `sanitize` ([Configuration files specification](manifest.md#profilename)) becomes the following arguments. They are given both when compiling and when linking (with MSVC, only when compiling: `link.exe` chooses the AddressSanitizer libraries from the objects; the differences in linking are below the table).

| Compiler | `"address"` | `"undefined"` | `"thread"` |
|---|---|---|---|
| MSVC | `/fsanitize=address /Oi /wd5072` | Error (exit code 3) | Error (exit code 3) |
| clang-cl | `-fsanitize=address` | `-fsanitize=undefined` | Error (exit code 3) |
| clang (Windows) | `-fsanitize=address` | `-fsanitize=undefined` | Error (exit code 3) |
| GCC (Windows, MinGW) | Error (exit code 3) | Error (exit code 3) | Error (exit code 3) |
| GCC and Clang (Linux), Apple Clang | `-fsanitize=address` | `-fsanitize=undefined` | `-fsanitize=thread` |

- When several are listed, they are combined into one argument (`-fsanitize=address,undefined`, `-fsanitize=undefined,thread`).
- When `"undefined"` is among them, `-fno-sanitize-recover=undefined` is given too (to compiles and to links through a driver, and to a recipe's CMake). UndefinedBehaviorSanitizer stops the program at its first report.
  - Reason: by default UndefinedBehaviorSanitizer goes on after a report, so a test with undefined behavior was reported passed, and since a passing test's output is not shown, its report was not seen either (#1162). Stopped as AddressSanitizer stops, the test fails like any other crash and the report is in its output. It is not a run-time environment variable (`UBSAN_OPTIONS=halt_on_error=1`), so that the program stops the same way when run outside cuno.
  - Reason (links too): under LTO, GCC emits most of the checks (signed integer overflow among them) at link time and follows the link's setting. Without it on the link, those checks report and go on (seen with GCC 13 on Ubuntu 24.04). Clang decides when compiling, and is unchanged by it.
- `"address"` and `"thread"` cannot be listed together. With every compiler, this is an error (exit code 3) before building.

  ```text
  error: `sanitize` in profile `tsan` cannot hold both "address" and "thread"
  help: use one of them in this profile, and the other in a profile of its own
  ```

  - Reason: no compiler can put these two into one program (clang stops with `invalid argument '-fsanitize=address' not allowed with '-fsanitize=thread'`, GCC with `-fsanitize=thread is incompatible with -fsanitize=address`). The error names the setting before the compiler's error would.
- On Windows clang and clang-cl, `"undefined"` alone with the C runtime's DLL (`runtime = "dynamic"`, the default) is an error (exit code 3) when the package or a dependency has C++ code. LLVM's C++ runtime for UndefinedBehaviorSanitizer exists only for the static C runtime, so it cannot be linked (`/failifmismatch`). It can be used with `runtime = "static"`, or with `"address"` listed too (the AddressSanitizer DLL includes UndefinedBehaviorSanitizer).
- MSVC's `/Oi`: cl's AddressSanitizer checks a `memcpy` over overlapping ranges (`memcpy-param-overlap`) only when it treats `memcpy` as an intrinsic. `/Od` (`opt-level = 0`) does not, so it is added. It does not change how a correct program behaves.
- MSVC's `/wd5072`: using AddressSanitizer without debug information (`debug-info = false`) makes cl emit warning C5072, which fails the build under `warnings-as-errors`. The warning is suppressed so that the build the configuration asks for succeeds. Reports then show no line, only the location inside the executable.
- Differences in linking:
  - clang-cl also adds the same `/MD` or `/MT` (`runtime`) to the link as to compiling, because the driver chooses the AddressSanitizer library that matches the specified C runtime, and the one for the static C runtime when none is specified.
  - clang on Windows, with `runtime = "dynamic"` and `"address"`, does not give `-fsanitize=address` to the link and passes the AddressSanitizer libraries by name instead (`clang_rt.asan_dynamic-x86_64.lib` and `-Wl,-wholearchive:clang_rt.asan_dynamic_runtime_thunk-x86_64.lib`, from the same directory as the runtime library below), because the driver ignores `-fms-runtime-lib`, chooses the one for the static C runtime, and the link then collides with objects compiled for the DLL C runtime (`duplicate symbol: malloc` and the like).
- The error text names the compiler and the value.

  ```text
  error: msvc does not support `sanitize = ["undefined"]` in profile `asan`
  help: use clang or clang-cl for "undefined", or remove it from the profile
  ```

  - Reason: MSVC has no UndefinedBehaviorSanitizer. MinGW's GCC does not ship the AddressSanitizer or UndefinedBehaviorSanitizer runtime libraries (checked with GCC 16.2: the link fails with undefined `__asan_*`). No compiler on Windows has ThreadSanitizer (clang 22 and clang-cl 22 stop with `unsupported option '-fsanitize=thread' for target 'x86_64-pc-windows-msvc'`). Building without them silently would let a result without sanitizers be mistaken for a checked one.
- When `"thread"` is refused, the help points to clang or GCC on Linux, or Apple Clang on macOS (`help: use clang or gcc on Linux, or Apple Clang on macOS, for "thread", or remove it from the profile`).
- GCC's ThreadSanitizer on Linux, depending on the kernel, stops at program startup with `FATAL: ThreadSanitizer: unexpected memory mapping` (seen with GCC 13 on Ubuntu 24.04 under the WSL kernel; clang 18 worked). cuno does not change the environment the program starts in, and that program or test is reported as failed. Use clang or GCC 15 or later, or start the program under `setarch -R` (GCC 15's ThreadSanitizer restarts the program without address randomisation in this case; GCC 14 and earlier do not).
- On Windows, the AddressSanitizer runtime library (DLL) is put at the front of the `PATH` of the programs that `cuno run` and `cuno test` start. With MSVC, that is the directory of `cl.exe`; with clang-cl and clang, LLVM's `lib/clang/<version>/lib/windows` (the one holding `clang_rt.asan_dynamic-x86_64.dll`).
  - Reason: without it, the program ends at startup because the DLL is missing (`0xC0000135`). Users are not made to set `PATH` by hand.
  - When it is not found, a `warning:` says so (as things are, that program will not start). For a combination whose sanitizer settings the compiler refuses (`"address"` with MinGW's GCC, for example), it is not looked for, and only the refusal's error is shown.
  - Even with `runtime = "static"`, a program built with AddressSanitizer uses this DLL (with every compiler).
- With clang on Linux, the sanitizer (AddressSanitizer, UndefinedBehaviorSanitizer, ThreadSanitizer) runtime library is used as a shared library when it can be. `-shared-libsan` is added to every link: cuno's programs, tests and `shared` libraries, and the links of recipes built with CMake. The runtime library's directory is written into RUNPATH (`-Xlinker -rpath -Xlinker <directory>`, a form that does not split a path containing a comma; recipes get it as one CMake `SHELL:` item).
  - When it can be used: the directory that clang reports for `-print-runtime-dir` holds the shared library of the runtime library the profile uses, and `readelf -rW` shows, in that file, a relocation of the function that reads that sanitizer's default options. For AddressSanitizer and UndefinedBehaviorSanitizer, these are `libclang_rt.asan-x86_64.so` (or `libclang_rt.asan.so`) and `__asan_default_options`; for ThreadSanitizer, `libclang_rt.tsan-x86_64.so` (or `libclang_rt.tsan.so`) and `__tsan_default_options`. UndefinedBehaviorSanitizer alone links `libclang_rt.ubsan_standalone`, but AddressSanitizer's answer stands for it (as it has since the shared runtime library was first used). When any of these is missing (including when there is no `readelf`), the static runtime library is used as before.
  - ThreadSanitizer is not shared with `runtime = "static"`; the static runtime library is used. The shared ThreadSanitizer relies on the C runtime's shared libraries for its unwinder (`_Unwind_Backtrace`), which a static C runtime hides, so the link fails (seen with clang 18).
  - Reason (for making it shared): by default, clang links the runtime library statically into executables only, not into shared libraries. So a shared library that rejects undefined symbols in its own link (SDL3, which passes `-Wl,--no-undefined`, and the like) cannot be linked. With the shared runtime library, the libraries and the program use the same one, and they link (GCC works this way from the start). Making only the libraries shared stops with `Your application is linked against incompatible ASan runtimes.`, so it is added to every link. Because the directory is written into RUNPATH, the program also runs when started without `cuno run`, and from a debugger. The helper programs that a recipe runs during its build get the same RUNPATH.
  - Reason (for checking): a runtime library linked with `-Wl,-Bsymbolic-functions` (Ubuntu's LLVM packages before 19.1.6, including clang 18 on Ubuntu 24.04) ignores the `__asan_default_options` and `__ubsan_default_options` that the program defines. Made shared, a program set to stop at the first error keeps running and ends with exit code 0 (reported as success, and wrong). A runtime library without that relocation is one that ignores them, so it is not used. clang is asked for the location so that, even through a wrapper (ccache and the like) or a symbolic link, it points to the same runtime library that the driver links.
  - Cost: when LLVM is upgraded to a new major version and the old directory is removed, earlier builds stop at startup because the runtime library is not found (rebuilding fixes this). With `LD_PRELOAD`, AddressSanitizer stops with `ASan runtime does not come first in initial library list` (the same as for programs built with GCC). A shared library loaded into a host built with the static runtime library (a game engine built with clang's default sanitizer setup, and the like) stops with `Your application is linked against incompatible ASan runtimes.`.
- Dependencies are given the same sanitizers. Path dependencies and workspace members are built with the root's profile, and dependencies that a recipe builds with CMake with the root profile's `sanitize` ([Dependencies specification](dependencies.md#building)).
- Code can tell whether a sanitizer is enabled: for AddressSanitizer, `__has_feature(address_sanitizer)` (Clang) and `__SANITIZE_ADDRESS__` (MSVC, GCC); for ThreadSanitizer, `__has_feature(thread_sanitizer)` (Clang) and `__SANITIZE_THREAD__` (GCC). Code with its own memory allocator can use these to choose whether to use `ASAN_POISON_MEMORY_REGION` and the like.
- Every row was checked with real cl 19.52, clang-cl 22, clang 22 and MinGW GCC 16.2 (on Linux, GCC 13 and Clang 18 on Ubuntu 24.04).

### Building a library

A `[lib]` package ([Project layout specification](project-layout.md#libraries)) makes the following from the objects of its package body. `header-only` makes nothing.

| Setting | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| Tool that makes `static` | `lib.exe` in the same directory as cl (`/NOLOGO /OUT:<file>`) | `llvm-lib` in the same directory as clang-cl (`/OUT:<file>`) | `llvm-lib` in the same directory as clang (`/OUT:<file>`; on Linux, `llvm-ar` in the same directory as clang (`rcs <file>`; see below)) | `ar` in the same directory as GCC (`rcs <file>`) |
| `static` file | `<name>.lib` | `<name>.lib` | `<name>.lib` (on Linux, `lib<name>.a`) | `lib<name>.a` |
| `shared` link | `/LD`, `/Fe:<dll>` and `/link /IMPLIB:<import>` to the same driver as for linking (with `debug-info`, also `/PDB:<pdb>`) | `/LD`, `/Fe:<dll>` and `/link /IMPLIB:<import>` to the same driver as for linking (with `debug-info`, also `/PDB:<pdb>`) | `-shared`, `-o <dll>`, `-Xlinker /implib:<import>` (with `debug-info`, also `-Xlinker /pdb:<pdb>`) | `-shared`, `-o <dll>`, `-Xlinker --out-implib -Xlinker <import>` |
| `shared` files | `<name>.dll`, the import library `<name>.lib`, and `<name>.pdb` | `<name>.dll`, the import library `<name>.lib`, and `<name>.pdb` | `<name>.dll`, the import library `<name>.lib`, and `<name>.pdb` | `<name>.dll` and the import library `lib<name>.dll.a` |
| `<NAME>_API` (exported from `shared`) | `/D<NAME>_API=__declspec(dllexport)` | `/D<NAME>_API=__declspec(dllexport)` | `-D<NAME>_API=__declspec(dllexport)` | `-D<NAME>_API=__declspec(dllexport)` |
| `<NAME>_API` (`static`, `header-only`) | `/D<NAME>_API=` | `/D<NAME>_API=` | `-D<NAME>_API=` | `-D<NAME>_API=` |

Reason: `clang` builds with the same ABI as MSVC (`--target=x86_64-pc-windows-msvc`), so its libraries take MSVC's format too. `llvm-lib` ships with LLVM, so no other tool is required.

On Linux, `shared` is linked by both clang and GCC with `-shared`, `-o <so>`, `-Wl,-soname,lib<name>.so` and `-Wl,-rpath,$ORIGIN` (where the `subsystem` row of "Linking" below would go). There is no import library and no PDB. `<NAME>_API` is `-D<NAME>_API=__attribute__((visibility("default")))` both for exporting and for importing (`static` and `header-only` are empty, as on Windows).

- Reason: `-soname` is needed because a dependent links the `.so` by its path (there is no import library). Without a SONAME, GNU `ld` writes that path (`target/debug/libm.so`) into the executable's `DT_NEEDED`, and the loader then reads it from the current directory and ignores `$ORIGIN`. The program starts from the project root (where `cuno run` and `cuno test` start it), but elsewhere fails to start or loads an old `.so` found at that path. With a SONAME, `DT_NEEDED` is the bare `libm.so`, and `$ORIGIN` finds it (checked with GCC 13 on Ubuntu 24.04).
- Reason: the `.so` gets `-rpath` because when a `.so` uses another `.so`, the loader looks for it with the RUNPATH of the `.so` that uses it (an executable's RUNPATH applies only to what the executable itself uses directly). Shared dependencies all sit in the same directory, so `$ORIGIN` finds them.

On Linux, `clang` makes GCC's format (`lib<name>.a`) and uses the `llvm-ar` in the same directory as clang. Its name carries over clang's version suffix (`llvm-ar-22` for `clang-22`; for `/usr/lib/llvm-22/bin/clang`, the `llvm-ar` in that directory). Only when that `llvm-ar` is not there is the `ar` in the same directory as clang used, and when that is not there either, `ar` on `PATH`.

- Reason: binutils' `ar` indexes LTO objects with the LLVM plugin the system has in `/usr/lib/bfd-plugins`. When that plugin is from an older version than the selected Clang, symbols drop out of the index and the link fails with `undefined reference` (checked on Ubuntu 24.04, archiving Clang 22 LTO objects with an `ar` using the Clang 18 plugin). `llvm-ar` reads them with that Clang's own LLVM. Linux's LLVM may install `llvm-ar` only under a versioned name (`llvm-ar-18`), and `/usr/lib/llvm-22/bin` has no `ar`, so the name is made from clang's, falling back to `ar` when it is not there.

On macOS, `static` makes `lib<name>.a` with `rcs <file>`. Apple Clang uses the `ar` in the same directory as clang; LLVM Clang uses the same order as on Linux (the `llvm-ar` in the same directory as clang, then the `ar` in that directory, then `ar` on `PATH`; macOS does not look for versioned names, so the name stays `llvm-ar`). `shared` is `lib<name>.dylib`, linked with `-shared`, `-o <dylib>`, `-Wl,-install_name,@rpath/lib<name>.dylib` and `-Wl,-rpath,@loader_path` (where the `subsystem` row of "Linking" below would go). `<NAME>_API` is as on Linux.

- Reason: with an install name under `@rpath/`, a dependent looks for the library with its own rpath. The library can be made without deciding where the dependents are (it can be loaded by dependents placed elsewhere, such as test executables).

Linking `shared` uses the same settings as linking an executable (`links`, `lib-dirs`, `debug-info`, `lto`, and so on). Neither `subsystem` nor the import-library row of "Linking" below is used.

The step that makes a library is recorded like every other step, and is not run again while its input objects and command line are unchanged ([Incremental and parallel builds](#incremental-and-parallel-builds)). When it runs again, the previous `static` file, and a `shared` library's import library, are removed first. A `shared` library is made again when either the DLL or the import library is missing.

- Reason: `ar` adds to a file that already exists, so the objects of a removed source would stay in the library. cl makes no import library for a DLL that exports nothing, so a previous one left there would be taken for this DLL's.

Arguments that carry a path go to the GNU-style drivers with `-Xlinker`, not `-Wl,` (`-Wl,` splits at commas).

An executable of a `kind = "shared"` package links a body that exports, so as it is, it would make an import library of the executable's name (with link.exe, an `.exp` too), which link.exe announces every time. The import-library row of the "Linking" table below stops it. Other packages do not get it.

- Reason: lld (clang, clang-cl) lets `/NOIMPLIB` win over a later `/IMPLIB:`, silently. Always passing it would make a `/IMPLIB` in `link-flags`, written for an executable that exports an API for plugins, silently do nothing on the clang drivers alone. For a `shared` package's executables, this does happen on the clang drivers.

link.exe reports, on every DLL it links, that it made the import library and the `.exp`, in one line in the console's language. When the link succeeds, that line is not shown (it is told by holding both file names).

- Reason: it records cuno's own bookkeeping, not anything about the user's code.

The tool used is the one in the same directory as the selected compiler's driver (only when the `llvm-ar` of LLVM clang on Linux or macOS is not there is it looked for in the order above). When it is not there, the step fails and names the program it could not run (as any other step does).

With `lto = true` the library is made with the same tool and arguments (checked with MSVC, clang-cl, clang and GCC: a library made from LTO objects, and an executable linked with it that runs).

- Reason: with GCC, `ar` suffices rather than `gcc-ar` because the LTO objects also hold ordinary code through `-ffat-lto-objects` (`lto` in "Compiling" above).

The objects are passed in the path order of the package body's sources.

The definition of `<NAME>_API` comes after `defines`.

### Linking

Linking goes through the compiler driver (so that each driver adds the C runtime and other libraries itself).

GCC's driver is `g++` for a package with C++ sources or a package that links a dependency's library holding C++, static or shared (and the `runtime` row is then the C++ one too), and `gcc` for any other, C-only package (only `g++` adds the C++ standard library). A dependency's library holds C++ when it is the `[lib]` of a cuno package with C++ sources, or a recipe's library built with CMake (recipes do not declare a language, so every one is taken to possibly hold C++). That `g++` is the one in the same directory as `gcc`, its name with `gcc` read `g++` (`g++-13` for `gcc-13`, `g++.exe` for `gcc.exe`; `g++` when the name does not start with `gcc`).

- Reason: shared dependencies count too because the C++ standard library a library links itself is not enough. On Linux, clang's sanitizer runtime is linked statically into the program only, and its C++ part (the replacement `operator new` and `delete`, and UndefinedBehaviorSanitizer's C++ checks) comes in only with the C++ driver. With the C driver, a `new[]` freed with `delete` inside the library goes unreported, the run succeeds, and `cuno test` passes the test (GCC reports it). With UndefinedBehaviorSanitizer, the runtime symbols used by the library's C++ checks are not found, and the program's link fails. The rule is the same for every compiler and profile so that combinations nobody has checked cannot miss errors the same way. A C-only program then also gets the C++ standard library, but only the dependency's library uses it, so the behaviour does not change.
- Reason: the version suffix is kept because an unversioned `g++` may be another version of GCC, which could link a C++ standard library other than the one the compile used.

Linux clang likewise links C++ with the `clang++` in the same directory as clang (its name with `clang` read `clang++`: `clang++-18` for `clang-18`). Windows clang stays `clang`, since the objects name MSVC's standard library themselves.

| Setting | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| Always | `/nologo` | `/nologo` | `--target=x86_64-pc-windows-msvc` | — |
| Linker | `link.exe` (arguments after `/link`) | `-fuse-ld=lld`, `lld-link` (arguments after `/link`) | `-fuse-ld=lld` on Windows (on Linux, [The linker on Linux](#the-linker-on-linux)) | GCC's `ld` (not specified; on Linux, [The linker on Linux](#the-linker-on-linux)) |
| Output | `/Fe:<exe>` | `/Fe:<exe>` | `-o <exe>` | `-o <exe>` |
| `links` | `<lib>.lib` | `<lib>.lib` | `-l<lib>` | `-l<lib>` |
| `lib-dirs` | `/LIBPATH:<dir>` | `/LIBPATH:<dir>` | `-L<dir>` | `-L<dir>` |
| `subsystem = "console"` (Windows only) | `/SUBSYSTEM:CONSOLE` | `/SUBSYSTEM:CONSOLE` | `-Wl,/subsystem:console` | `-mconsole` |
| The import library of a `kind = "shared"` package's executable (right after the `subsystem` arguments; Windows only) | `/NOIMPLIB /NOEXP` | `/NOIMPLIB` | `-Wl,/noimplib` | None (`ld` makes one only when asked) |
| `subsystem = "windows"` (Windows only) | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `-Wl,/subsystem:windows -Wl,/entry:mainCRTStartup` | `-mwindows` |
| `runtime` `dynamic` / `static` | None (given when compiling) | None (given when compiling) | None (given when compiling) | Both: for C, `-static-libgcc -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic`; for C++, `-static-libgcc -static-libstdc++ -Wl,-Bstatic -lstdc++ -lwinpthread -Wl,-Bdynamic` (from GCC 14, `-lstdc++exp` before `-lstdc++`) |
| `debug-info = true` | `/DEBUG /INCREMENTAL:NO` (with `opt-level = 0`, `/DEBUG /INCREMENTAL`; [Incremental linking](#incremental-linking)) | `/DEBUG` | `-g` | `-g` |
| `lto = true` | `/LTCG` | `-flto`, `/opt:lldlto=<n>` | `-flto -Wl,/opt:lldlto=<n>` (on Linux, `-flto -O<n>`) | `-flto=auto` |
| `link-flags` | Last after `/link`, as given | Last after `/link`, as given | Last, each as `-Xlinker <flag>` | Last, each as `-Xlinker <flag>` |

`<n>` is `opt-level` (`0` / `1` / `2` / `3`; `"s"` is `2`).

`--target=x86_64-pc-windows-msvc` is added on Windows only, as for compiling.

On Linux, with `runtime = "static"`, GCC and Clang alike get `-static-libgcc`, and for C++ also `-static-libstdc++`, linking GCC's runtime and the C++ standard library into the executable and into a `shared` package's `.so`. glibc stays shared. With `dynamic` nothing is added (the driver's defaults are kept).

- Reason: as with `static` on Windows, so that the program runs where the same version of the runtime is not installed. A fully static link that takes glibc in is not made, since things like host name lookup stop working.

On Linux, the arguments of the Windows-only rows (`subsystem`, the import library, `/opt:lldlto`) are not given. The linker is decided by [The linker on Linux](#the-linker-on-linux). `subsystem` means nothing on Linux and does nothing with either value.

Instead, an executable gets `-Wl,-rpath,$ORIGIN` and a test executable `-Wl,-rpath,$ORIGIN/../../..`, as one argument, where the `subsystem` row would go (no shell is involved, so `$ORIGIN` reaches `ld` as written). Both name the profile's directory (where a `shared` `.so` is placed; [Output](#output)).

- Reason: test executables are in `test/<package name>/bin/`, not beside the `.so`. Naming the same directory relative to `$ORIGIN` lets `cuno test` start the tests without adding an environment variable, and a test started outside cuno loads the same `.so`.

Linux links (executables and a `shared` `.so`) also get `-Wl,--enable-new-dtags`, so the rpath is written as RUNPATH.

- Reason: GNU `ld` defaults to the older RPATH, and distributions sometimes change that (Ubuntu uses RUNPATH). RPATH is searched before `LD_LIBRARY_PATH`, so users cannot swap in a different library at run time, and it also applies when the libraries it loads load others in turn. This keeps the search the same on every distribution.

On macOS, as on Linux, the arguments of the Windows-only rows are not given. The linker is the driver's default (Apple's `ld`); `-fuse-ld` is not specified. An executable gets `-Wl,-rpath,@executable_path` and a test executable `-Wl,-rpath,@executable_path/../../..`, as one argument, where the `subsystem` row would go. As `$ORIGIN` does on Linux, both name the profile's directory.

On macOS, `runtime = "static"` is an error (exit code 3). Both the C runtime and the C++ standard library (libc++) are the OS's shared libraries, and there is no way to link them in. To choose per OS, write it in `[platform.<OS>.build]`.

```text
error: `runtime = "static"` is not available on macOS
help: set runtime = "dynamic" for macOS, in [platform.macos.build] to keep "static" elsewhere
```

- Reason: a setting that cannot be carried out as written is not silently turned into a shared link.
- Writing `compile_commands.json` (`cuno lint`, and a build writing it) is the same error. `cuno ide` writes no `compile_commands.json` and makes no such check (a build from the project it writes gets this error from `cuno build`).
  - Reason: no file is written that describes a setting that cannot be built. As with sanitizers ("Sanitizers" above) and the precompiled header, the checks before a build that a package's settings decide are the same for the build and for `compile_commands.json`.

With Clang's LTO on macOS, `<n>` is passed as `-Wl,-mllvm,-O<n>`.

- Reason: the macOS driver passes `-O<n>` as is to Apple's `ld`, but `ld` does not pass it on to LTO (libLTO), and the link-time optimization level is `2`. `ld` passes the arguments of `-mllvm` to libLTO.

With Clang on macOS, when `debug-info = true` and `lto = true`, the link is given `-Xlinker -object_path_lto -Xlinker <intermediate directory>/<output file name>.lto.o` (for a `dev` build of package `hello`'s executable, `target/debug/obj/hello/hello.lto.o`. As with other arguments that carry a path, `-Wl,` is not used: `-Wl,` splits at commas, so a path containing a comma would be broken apart). The object LTO produces is kept in `target/`, and the executable's debug info points to it.

- Reason: without it, Apple's `ld` writes the LTO object to a temporary file (`/tmp/lto.o`) and deletes it after the link. The debug info then points to a file that is gone, and `lldb` cannot stop at source lines (checked with Apple Clang 21 and LLVM's Clang 23). The driver adds this itself only when its inputs include sources, but cuno's link inputs are objects only.
- No `.dSYM` is made with `dsymutil`. As without LTO (where the debug info points to the `.o` files in `target/`), the debug info stays in `target/`. Likewise, removing `target/` removes the debug info too.

With Linux Clang's LTO, `<n>` is passed to the linking driver as `-O<n>`. The driver hands it to the LTO plugin (`-plugin-opt=O<n>`), which makes it the link-time optimization level; without it, the level is `2`. The link uses the system's `ld` and Clang's LTO plugin (`LLVMgold.so`) rather than lld (checked with Clang 18 on Ubuntu 24.04).

#### Incremental linking

With MSVC, the link of an executable (a test executable included) with `debug-info = true` and `opt-level = 0` gets `/INCREMENTAL`, so that the linker rewrites the previous executable. The linker writes a `.ilk`, which it uses to replace only the objects that changed, beside the executable.

- Reason: in a build after one source is edited, the link takes most of the time. For a package of 5,000 sources, the link took 6.41 of the build's 7.54 seconds, and 1.29 seconds with `/INCREMENTAL` (cl 19.52; #875).
- clang-cl and clang on Windows link with lld. lld has no incremental linking, so nothing changes for them.

It stays `/INCREMENTAL:NO` when any of the following holds.

- The link of a `kind = "shared"` package's DLL. cuno removes the import library before each link ([Building a library](#building-a-library)), so the linker takes the exports to have changed and falls back to a normal link. A DLL's link also gets `/ILK:` naming a file beside its PDB (`lib/<name>.ilk`). Under `/INCREMENTAL:NO` the linker deletes the `.ilk` of its output's name, so without it the `.ilk` of the same package's executable of the same name would be deleted on every DLL link.
- A link that gets `/PROFILE` (a test executable with `coverage = true`), or `lto = true` (`/LTCG`). The linker ignores `/INCREMENTAL` and warns on every link (LNK4075).
- `sanitize` contains `"address"`. The linker ignores `/INCREMENTAL` and warns on every link (LNK4300 or LNK4075).
- `opt-level` is not `0`. In an optimized program, every function call goes through a jump table, which changes the numbers of `cuno bench` and of profilers.
- `link-flags` is not empty. `link-flags` can add, in many spellings, options that make the linker stop linking incrementally (`/OPT:REF`, `/FORCE`, `/RELEASE` and others, also written with `-`), another `.ilk` (`/ILK:`), and libraries cuno cannot compare. Rather than telling these apart, any entry turns it off.

When the contents of any `.lib` the link reads (the libraries of dependency packages, workspace members and recipes, and the `links` found in `lib-dirs`, a DLL's import library included) changed since the previous link, cuno removes the `.ilk` before linking. It is removed too when the link's record cannot be read. The linker then falls back to a normal link.

- Reason: the linker decides whether an object inside a static library changed from the compile's time written in the object, to the second. A change to a library rebuilt within the same second is missed, and the program keeps the old code (#1117). Linking with `/INCREMENTAL` and without removing the `.ilk`, editing a dependency library and building at once, eight times in a row, left the program stale 6 times; a `lib-dirs` library rebuilt outside cuno left it stale 8 times in 10. cuno records and compares a library's contents, so it sees the change wherever the library was built. Objects passed to the link directly were never missed in the same test.
- Reason: it is removed when the record cannot be read because a link removes its record before it runs. After a failed or interrupted link, the `.ilk` of an earlier link remains with nothing to say which library changed since.
- When the `.ilk` cannot be removed (another program holds it open, for example), the step fails. It does not link with the old `.ilk`.
- The `.ilk` is not recorded as an output of the step. If it is gone, the linker only falls back to a normal link, and the executable it makes is the same.
- `/Brepro`, which makes an object's time a value decided by its contents, is not used. It turns `__DATE__`, `__TIME__` and `__TIMESTAMP__` into `"1"`, and does nothing for libraries cuno does not compile.
- Limit: a library linked by a source's `#pragma comment(lib, "...")` is unknown to cuno and not compared. Rebuilt outside cuno within the same second as the previous link, it can leave the program with its old code.

#### The linker on Linux

With GCC and Clang on Linux, links use the linker chosen with `[build] linker` ([Configuration files specification](manifest.md#build)). `"mold"` gives `-fuse-ld=mold` and `"lld"` gives `-fuse-ld=lld` to every link of the package (executables, `shared` libraries, test executables). The `shared` libraries of cuno-format dependencies are linked with the root's `linker` too ([Dependencies specification](dependencies.md#building-together-with-dependencies)). The default, `"default"`, gives nothing, and the driver's default linker (on Linux, normally the system's `ld`) links.

- The chosen linker is used in LTO and sanitizer profiles too. To change it per profile, write it in `[profile.<name>.build] linker`.
- The linker is looked for in the driver's order: first in the driver's own directories (the driver is asked with `-print-prog-name=ld.mold` / `-print-prog-name=ld.lld`), then on `PATH`. When it is not found, it is an error before the build (exit code 3).

```text
error: linker = "mold" was chosen, but gcc cannot find ld.mold
help: install mold, or set linker = "default"
```

- `"mold"` with GCC before 12.1 is an error (exit code 3). That GCC does not accept `-fuse-ld=mold`.

```text
error: linker = "mold" needs GCC 12.1 or later; gcc is 11.4.0
help: set linker = "lld", or use a newer GCC
```

- With GCC, `lto = true` and `"lld"` on the same link is an error (exit code 3). lld cannot use GCC's LTO plugin. cuno puts ordinary machine code in GCC's LTO objects too (`-ffat-lto-objects`), so lld links that code, and a program without LTO is made silently (checked with GCC 13.3 and lld 18.1.3).

```text
error: linker = "lld" cannot link GCC's LTO objects (lto = true in profile `release`)
help: set linker = "mold" or "default" for this profile, in [profile.release.build]
```

- A value other than `"default"` in effect in a build for a target other than Linux is an error (exit code 3).

```text
error: linker = "mold" is only for GCC and Clang on Linux
help: write it in [platform.linux.build]
```

- `cuno doctor` shows the chosen linker ([What `cuno doctor` prints](commands.md#what-cuno-doctor-prints)).
- `-fuse-ld` is part of the link's command line, so changing the setting relinks on the next build.
- The links of recipes (dependencies built with CMake) are not changed. A recipe links with its own CMake's default linker.
- Reason: in a build after editing one source, the link with the system's `ld` takes most of the time. In a package of 5,000 sources, the link took 17.02 s of a 19.22 s build with GCC and 12.91 s of 14.65 s with Clang; with mold it took 2.58 s and 1.74 s, and with lld 2.98 s and 1.74 s (Ubuntu 24.04, GCC 13.3, Clang 18.1.3, mold 2.30.0, lld 18.1.3; #875).
- Reason: an installed linker is not used automatically, because mold and lld do not always make the same program as GNU `ld` (checked with mold 2.30 and lld 18.1.3).
  - When two static libraries define the same function, GNU `ld` and mold or lld pick different definitions. None of them warns.
  - When linking against a shared library with a function that cannot be resolved, GNU `ld` and lld fail the link, but mold lets the link through and the program stops while running.
  - Choosing automatically would make different programs from the same `Cuno.toml` on a machine with mold installed and one without (CI, for example). Written in `Cuno.toml`, the linker is the same for everyone who builds the project, and its absence is an error.
- Reason: the same linker is used for LTO and sanitizers too, so that the linker does not change silently with the profile and the differences above do not show up between dev and release. With Clang's AddressSanitizer, a program that loads a sanitized shared library can fail to start when linked with mold (`__start_asan_globals` is left undefined; seen with mold 2.30, in a program that loads a `shared` recipe built by CMake). In a profile where that happens, write `linker = "default"` or `"lld"`.
- Reason: the linker is looked for in the driver's order because the driver looks in its own directories before `PATH`. If cuno searched only `PATH`, the link could use a different linker from the one shown. `PATH` is searched too because GCC does not name, with `-print-prog-name`, a linker outside its own directories, and uses one from `PATH` when it links (checked with GCC 13).

#### Response files

On Windows, the arguments of a link and of an archive ([Building a library](#building-a-library)) are written to a response file rather than the command line, and only `@<file>` is passed. This is always done, whatever the length. The file is written beside the output as `<output file name>.rsp`, rewritten each time the step runs. The color flags ([`--color`](commands.md#common-options)) stay on the command line.

- Reason: a link's and an archive's arguments grow with the number of objects, and pass the length of command line Windows can give a process (32,767 characters) at a few hundred sources. It is always done so that every build goes through this path, and a quoting mistake is not first found in a large project.
- Every argument is written on one line: cl and clang-cl give a `/link` in the file only the rest of its own line.
- The quoting inside the file follows the rules of the tool that reads it. MSVC (`cl`, `lib`), clang-cl and `llvm-lib` read Windows command-line rules; clang and GCC (the drivers and `ar`) read GNU rules (`\` and `"` escaped with `\`, each argument enclosed in `"`). clang reads GNU rules on Windows too (a single `\` is read as an escape, not a separator; checked with LLVM 22).
- The `Running` line of `-v` shows the command with the file's contents expanded. `compile_commands.json` lists compiles only, so it does not change.
- Linux and macOS do not use them: their command-line length limit is not small enough for the number of objects to pass it.

### Rationale

- `/utf-8`: prevents UTF-8 sources from being read as CP932 on Japanese Windows.
- `/Zc:__cplusplus`: without it, cl sets `__cplusplus` to `199711` even with `/std:c++20`.
- `--target=x86_64-pc-windows-msvc` (Windows): builds with the same ABI as MSVC, so libraries built with MSVC can be linked in ([Toolchain specification](toolchain.md)). On Linux it is not passed: the compiler's default target (the host's, `x86_64-unknown-linux-gnu`) is the one cuno builds for ([Toolchain specification](toolchain.md#linux)).
- `/TC` / `/TP`, `-x c` / `-x c++`: each source is compiled as the language its extension gives ([Project layout specification](project-layout.md#target-files)), stated explicitly. A file in a language other than the package's gets that language's default standard, and none of the C++-only settings (exceptions, RTTI).
  - Every other setting (`defines`, warnings, the `flags` of `[build]` and `[build.<compiler>]`, and so on) goes to every source whatever its language. A C++-only flag written in `flags` is ignored by the compiler on C sources, or makes it report a warning or an error.
- `c++23` and `c23` name their standard on every compiler. "Latest" (`/std:c++latest`, or `/std:clatest` used for C++) is not used.
  - Reason: on cl 19.52 and clang-cl 22, `/std:c++latest` is already the C++26 working draft (`__cplusplus` is `202400`), so the same `Cuno.toml` would get a different standard than with clang, and different programs would build.
  - cl only warns about a `/std` it does not know and compiles with the old standard. So whether the standard is accepted is decided from cl's version, and it is an error when that is too old ([Toolchain specification](toolchain.md)).
  - `/std:c++23` needs cl 19.52 or later, the oldest version checked (no official document says which version accepts it; this is lowered if an older one is confirmed), and `/std:clatest` (the latest C, which includes C23) needs Visual Studio 2022 17.7 (cl 19.37) or later.
  - clang-cl ignores `/std:c++23` and `/std:c23`, so clang's switch is passed through `/clang:`. C23 is written `c2x`, which Clang 17 also accepts (`c23` is from Clang 18).
- `-fms-runtime-lib` (Windows): without it, the GNU-style `clang` uses the static C runtime, which contradicts the `runtime = "dynamic"` default. It matters only when compiling (the objects record which C runtime they use, and the linker follows them), so it is not passed when linking.
- `/SUBSYSTEM:CONSOLE`: without it, the linker silently links a program that has `WinMain` and no `main` as a GUI program, with no console. Stated, the missing `main` shows up as a link error.
- `-Xlinker`: `-Wl,` splits its value at commas, which breaks linker flags that contain one, such as `/OPT:REF,ICF`.
- `/opt:lldlto=<n>`: with LTO, optimization runs again at link time. Unless told, lld uses level `2` whatever `opt-level` says.
- `/INCREMENTAL:NO`: MSVC's linker links incrementally by default under `/DEBUG`. Incremental linking is limited to the cases in [Incremental linking](#incremental-linking), and is turned off explicitly everywhere else.
- `_HAS_EXCEPTIONS=0`: when exceptions are disabled, the standard library uses its non-throwing implementation whatever the compiler.
- `/we4530`, `/we4541`, `-Werror=rtti`: with exceptions or RTTI disabled, clang makes `try` / `throw` and `typeid` / `dynamic_cast` errors, but cl and clang-cl only warn and build a program whose destructors do not run or that crashes at run time. These stop the build on every compiler. cl still cannot detect a `throw` without a `try`, with any flag.
- `pedantic` asks for strict conformance, so clang and clang-cl point out `__uuidof`, which the Windows SDK's `IID_PPV_ARGS` and the like use, as an extension (an error together with `warnings-as-errors`). cl does not. On cl, `/std:c++20` and later and the C standards already include `/permissive-`, so `pedantic` differs little from `all` there.
- `-fuse-ld=lld`: without it, clang-cl uses `link.exe` and refuses LTO.
  - On Linux it is given only when `linker = "lld"` is chosen ([The linker on Linux](#the-linker-on-linux)). `/opt:lldlto` is lld-link's syntax and is not given on Linux: GNU `ld` reads it as the name of an input file, failing the link.
- `debug-info` does not use `/Zi`, because PDB writes conflict in parallel builds and it cannot be cached by sccache. `clang -g` emits CodeView and links as with `/DEBUG`.
- `opt-level = 1` is `/O2` on MSVC, which has no equivalent level.
- The debug C runtime (`/MDd`) is not the default, because mixing it with prebuilt dependencies causes link errors (the same policy as Rust).
- With MinGW GCC, whatever `runtime` says, GCC's runtime (`libgcc`, `libstdc++`) and the threading library (`winpthread`) are linked statically, and the C runtime (UCRT) stays dynamic. `runtime = "static"` is the same as `dynamic`.
  - Reason: the DLLs of GCC's runtime and of `winpthread` (`libstdc++-6.dll`, `libwinpthread-1.dll`, etc.) do not ship with Windows, and if they were linked dynamically, the built executable would not start outside cuno. As with MSVC's `dynamic`, the result is an executable that still runs when distributed.
  - With `-static-libgcc -static-libstdc++` alone, `libstdc++` loads `libwinpthread-1.dll`, so `winpthread` is also named and made static. `-lstdc++` comes first because `winpthread` resolves functions that `libstdc++` uses.
  - For C++ with GCC 14 or later, `-lstdc++exp` is linked statically too. MinGW's libstdc++ keeps the part of C++23's `std::print` / `std::println` that writes to a terminal in `libstdc++exp`, and the link fails without it (checked with GCC 16.2.0).
    - Being a static library, it is pulled in only when used. `libstdc++exp` also holds experimental features such as `std::stacktrace`, so with GCC 14 or later those link too. GCC 13 and earlier have no `<print>`, so it is not given there (13.3 has the library, but nothing is gained from it).
  - Reason: `static` is the same as `dynamic` because MinGW cannot link UCRT statically (even with `-static`, the UCRT DLL is loaded). On top of that, `-static` makes the import libraries of the DLLs in `links` (`libfoo.dll.a`) impossible to link.
  - The libraries written in `links` are not among those made static. What `ld` finds in the order above is linked. For example, `links = ["pthread"]` finds `libpthread.dll.a`, and the built executable loads `libwinpthread-1.dll`.
- GCC's `subsystem = "windows"` is `-mwindows`. MinGW's startup code calls `main` even for a GUI program, so no entry point needs to be given.
- GCC does not get `_HAS_EXCEPTIONS=0`. It is a macro of MSVC's standard library; GCC's standard library (`libstdc++`) uses its non-throwing implementation with `-fno-exceptions` alone. Clang on Linux does not get it either, since it uses the compiler's default standard library rather than MSVC's.
- GCC's LTO uses the optimization level of the compile at link time, so `<n>` is not passed.
  - `-ffat-lto-objects` at compile time: without it, the objects hold only the intermediate representation, and the diagnostics raised during optimization (`-Warray-bounds` and the like) appear neither when compiling nor when linking. A build that should fail with `warnings-as-errors` would succeed. The cost is slower compiles in LTO builds.
  - `-flto=auto` at link time runs the optimization in parallel. With `-flto` alone, GCC warns every time that it is not running in parallel.

## Custom build steps (three layers)

Processing other than C/C++ compilation (shader compilation, code generation, asset conversion, etc.) is handled in the following three layers. Anything that can be written in a higher layer is written there.

Today cuno implements layers 1 and 2 ([Custom rules](#custom-rules)); layer 3 (build scripts) is not implemented.

1. **`Cuno.toml` (declarative settings)**: sources, defines, flags, etc. Most projects need only this.
2. **Custom rules (`Cuno.toml`)**: declaratively write "convert these files, with this command, into this output". Dependency tracking (depfile support), execution order, and change detection are handled by cuno's build engine ([Custom rules](#custom-rules)).
3. **Build script (escape hatch, not implemented)**: only for processing that cannot be written in 1 or 2. Written in **Lua** (e.g. `build.lua`). We think it will take this form:
   - Lua is embedded in cuno itself, and scripts hook into the build through APIs provided by cuno.
   - cuno can restrict the operations a script can perform (sandbox).
   - Build scripts of dependency packages are run only if the user allows them in `Cuno.toml`.

### Rationale

- Declarative settings alone cannot handle complex cases, so we think an escape hatch is needed.
- The pain points of CMake custom steps (dependency tracking, execution order, "silently doing nothing") are absorbed by cuno in layer 2.
- Layer 3 is a "rarely used escape hatch", so the benefit of writing it in C/C++ — "no need to learn a new language" — carries little weight, we think. On the other hand, we think the following benefits of Lua apply every time, even to users who never write scripts.
  - **Safety**: build scripts of dependency packages written by others can be run safely with restricted operations.
  - **No waiting**: runs immediately without compilation.
  - **Easy cross-compilation**: no need to separately prepare a compiler for the host.
  - **Concise**: string and file operations are short to write.
  - **Familiar**: a language widely used in game development.
  - **Simple to implement**: easy to embed in Rust.

### Known costs and mitigations

| Cost | Mitigation (the plan for when layer 3 is built) |
|---|---|
| Requires writing a language other than C/C++ | Handle most cases in layers 1 and 2, reducing the situations where scripts are needed at all |
| Weak type checking and completion | We are thinking of adopting a typed Lua (Luau, for example) or providing type definition files for the API |
| C/C++ libraries cannot be used directly in build steps | Run external tools via layer 2 custom rules, or via command execution from scripts |
| Future version management due to embedding a language | Pin the adopted Lua version, and provide cuno's API with versioning |

### History

Originally, the plan was to write it in the same language as the project (`build.cpp` / `build.c`). The benefits of writing in C/C++ are "no need to learn a new language" and "type checking, completion, and debuggers work".

However, in the three-layer structure, layer 3 is a "rarely used escape hatch", and since there are few occasions to write it, these benefits carry little weight. Lua's benefits (safety, no waiting, easy cross-compilation), on the other hand, apply every time, even to users who never write scripts. This re-evaluation led to switching to Lua.

## Custom rules

The second layer. In `Cuno.toml`, "turn each of these files, with this command, into these outputs".

```toml
[[build.rule]]
inputs  = ["shaders/**/*.glsl"]                          # Files to turn (globs)
command = ["glslc", "{in}", "-o", "{out}", "-MD", "-MF", "{depfile}"]
outputs = ["shaders/{stem}.spv"]                         # Files made for each input

[[build.rule]]
inputs  = ["proto/*.proto"]
command = ["protoc", "--cpp_out={gendir}", "-Iproto", "{in}"]
outputs = ["{stem}.pb.h", "{stem}.pb.cc"]                # C++ sources are compiled with the package
```

| Key | Description |
|---|---|
| `inputs` | An array of globs for the files to turn. Matched against paths from the project root, written as `[fmt] exclude` is ([Development tools specification](dev-tools.md#target-files)). They never match a file in the output directory (`target-dir`) |
| `command` | The command to run, as an array. No shell is involved; each element is one argument. The first element is the program: a name with no `/` or `\` is searched for on `PATH` (in the order below, by the rule in [Toolchain specification](toolchain.md#detection); on Windows, when its extension is not `.exe`, the name with `.exe` added is searched for first), one with them is a path from the project root. The program cannot hold a placeholder |
| `outputs` | An array of the files made for each input. Paths from the rule's generated-files directory (below), with no `..` and not absolute |
| `commands` | Instead of `command`, an array of the commands to run, in order ("Several commands" below). Write only one of `command` and `commands` |
| `allow-empty` | When `true`, a pattern in `inputs` may match no file ("Errors" below). Defaults to `false` |
| `beside-executables` | When `true`, the files made are copied beside the executables ("Copying beside the executables" below). Defaults to `false` |

`command` runs **once per input**, in the project root. Its environment is the build's (with MSVC, the one from `vcvars64.bat`), except that `PATH` lists the `PATH` cuno was started with first, and the directories the compiler's environment added after it, leaving out empty and relative entries (so that nothing in the project is searched first). A program given by name alone is searched for in this order too.

- Reason: the compiler's environment adds the Windows SDK's `bin` and the like to the front of `PATH`. Left as it is, the SDK's program of the same name would be chosen instead of the one the user chose with their own `PATH` (the Vulkan SDK's `dxc`, for example). Because the added directories stay at the end, programs only the SDK has (`rc`, `fxc` and the like) are found as before. So that programs called from a rule are searched for in the same order, the `PATH` in the rule's environment is in the same order as well.

**Several commands**: the commands listed in `commands` run for each input, in the order written. If one fails, the rest do not run and the rule fails ("Errors" below). Each command is written, and its program searched for, as with `command`, and placeholders may be used in any of them.

```toml
[[build.rule]]
inputs   = ["shaders/**/*.hlsl"]
commands = [
    ["dxc", "-T", "ps_6_0", "{in}", "-Fo", "{out}"],
    ["dxc", "-T", "ps_6_0", "{in}", "-MD", "-MF", "{depfile}"],  # A run that writes only the dependency file
]
outputs  = ["shaders/{stem}.cso"]
```

- Reason: dxc makes no code in the run that writes the dependency file (`-MD -MF`). Following includes through the dependency file takes two runs, and users should not have to write a wrapper script for it.

**Placeholders** (written between `{` and `}`) are replaced for each input. `command` may use `{in}`, `{stem}`, `{dir}`, `{out}`, `{gendir}` and `{depfile}`; `outputs` may use `{stem}` and `{dir}`.

Those that are paths (`{in}`, `{out}`, `{gendir}`, `{depfile}`) are relative to the project root, separated by `/` (`data/logo.png`, `target/debug/gen/app/logo.h`). Only when the output directory is outside the project are they absolute (separated by `/`).

- Reason: the command runs in the project root, so relative paths work as they are. With absolute paths, what a tool makes from a path (a symbol name from `xxd -i`, say) would change with where the project is placed.

| Placeholder | Replaced with |
|---|---|
| `{in}` | The input's path |
| `{stem}` | The input's file name without its last extension (`a.vert` for `a.vert.glsl`) |
| `{dir}` | The input's directory, as a path from the project root (`shaders/ui` for `shaders/ui/a.glsl`). Empty for a file in the root, in which case a `{dir}/` in `outputs` disappears |
| `{out}` | The output's path. Only when `outputs` has one entry |
| `{gendir}` | The rule's generated-files directory (below) |
| `{depfile}` | The path of a dependency file cuno provides (below) |
| `{{` and `}}` | `{` and `}` themselves |

`{depfile}`: if the command writes there, in Makefile form, the files it read, cuno judges changes by those as well. If it is not used, changes are judged by the input files alone. If it is used and the command does not write it, the rule runs every time (what it read is not known).

**Generated-files directory**: `<target-dir>/<profile>/gen/<package name>/`. `cuno clean` removes it. Before the rules run, the files there that no current rule makes (because an input was removed or a rule changed) are removed.

- Reason: left there, a header that is no longer made would still be found by an include, and the build would pass where it is and fail in a fresh checkout.

**What is done with the files made** (decided by extension):

- A C/C++ source (`.c`, `.cpp`, `.cc`, `.cxx`; [Project layout specification](project-layout.md#target-files)) is compiled as a source of the package's body. It goes into `compile_commands.json` too. `cuno fmt` and `cuno lint` do not process it.
  - It also counts as a source of the body in the checks on a library's body ([Project layout specification](project-layout.md#libraries)). A `static` / `shared` library whose only sources are generated ones can be built, and a rule of a `header-only` library that makes a C/C++ source is an error.
- The generated-files directory is added to the include path of the package's compiles, and, for a library, of the compiles of the packages that use it.
- Anything else (`.spv`, say) is only made.

**Copying beside the executables**: after the build, the outputs of a rule with `beside-executables = true` are copied beside the executables cuno makes, keeping their paths relative to the generated-files directory. A program that reads them from where its own executable is finds them under `cuno run`, when started directly, and when the whole output directory is copied elsewhere (the sources need not know how cuno's output directory is laid out).

| Build | Copied to |
|---|---|
| Programs (`build`, `run`) | The executable's directory (`target/<profile name>/`; `shaders/a.spv` goes to `target/release/shaders/a.spv`) |
| Tests (`test`) | `target/<profile name>/test/<package name>/bin/` |
| Benchmarks (`bench`) | `target/<profile name>/bench/<package name>/bin/` |

- As with DLLs, a file is not copied when one of the same size and modification time is already where it would go.
- The outputs of a permitted dependency's rules ("A dependency's rules" below) are also copied beside the executables of the package that uses it.
- Files copied by an earlier build that are no longer made are removed. The list of copied files is written to `.cuno-beside-<package name>` in the directory copied to, and the next build, before it copies, removes the files in that list that no package copies now.
  - The list of a package the project no longer has (renamed, or dropped from the dependencies) is followed and removed the same way. The list of a workspace member not built this time is left alone.
  - Only a list entry that is a relative path below the directory copied to (no `..`, not absolute) and names a file is removed. Even a list edited by hand removes nothing outside the directory.
  - Reason: left there, a shader that is no longer made would still be read by the program, and it would work where it is and fail in a fresh checkout (the same reason stale files are removed from the generated-files directory).
- `check` and `lint` make no executables, so they copy nothing.
- When the path copied to would be a file the build makes there (an executable, a DLL) or one cuno keeps for itself (a name starting with `.cuno`, or below `obj/`, `gen/`, `lib/`, `test/`, `bench/` or `coverage/`), it is an error when the build is planned (exit code 3).

  ```text
  error: `app.exe` from the rules of `app` would replace a file cuno makes beside the executables
  help: give the rule's output another path
  ```

- When outputs of two packages (two workspace members, or a package and a dependency) would land on the same path in the same directory, it is an error when the build is planned (exit code 3).

  ```text
  error: `shaders/a.spv` would be placed beside the executables by both `game` and `editor`
  help: give the outputs of one of their rules another path
  ```

- Reason (beside the executables): passing the absolute path of the generated-files directory to the program with a define works on that machine, but the path is embedded in the executable, and the files are not found once it is moved or distributed. Beside the executables, as with DLLs, it works even when copied together with the output directory.

**Order**: the package's rule steps finish before any compile of the package. No order is set between rules (one rule's output cannot be another's input: `inputs` never match the output directory).

**Deciding what changed**: as for any other step ([Deciding what changed](#deciding-what-changed)). When the command after replacement (all of them, with `commands`), the input and the files written to `{depfile}` are as last time, and every output is there, the rule does not run. An update of the command's program itself (a new `glslc`) is not seen.

When a rule's output changes, only the sources that read it (included it) are compiled again. That a compile runs after the rules is not, by itself, an input of it.

**Commands that run rules**: `build`, `run`, `test`, `check` and `lint` run the rules that are not up to date before their own work. `fmt` does not.

**Layering**: the `[[build.rule]]` of `[platform.<OS>.build]` and `[profile.<name>.build]` are added to `[build]`'s (they do not replace them).

**A dependency's rules**: a dependency package's rules run only when the user writes `allow-build = true` on that dependency in `[dependencies]` of the user's project's `Cuno.toml` ([Configuration files specification](manifest.md#dependencies)).

- Reason: a rule can run any program. A fetched package must not run programs the user does not know of on every build. Build scripts (the third layer) use the same permission.

Only the permission written in the user's project counts. `allow-build` written in a dependency's `Cuno.toml` does not permit that dependency's own dependencies. To run the rules of a dependency of a dependency, the user writes it in their own `[dependencies]` from the same source, with `allow-build = true` (dependencies with the same name are merged into one; [Dependencies specification](dependencies.md)).

- Reason: the permission is there so that programs the user does not know of are not run. If permissions written by a dependency's author counted, the author of a package the user has not permitted could have programs run without the user's consent.

If a dependency with rules is not permitted, it is an error (exit code 3) before anything runs. The same holds for a command that does not build dependencies, such as `check`.

For a dependency in the user's `[dependencies]`, the error is:

```text
error: the dependency `<name>` has custom rules, which run only with `allow-build = true`
help: add `allow-build = true` to `<name>` in [dependencies] if you trust what its rules run
```

For a dependency of a dependency, the error is:

```text
error: the dependency `<name>` (used by `<dependent's name>`) has custom rules, which run only when this project allows them
help: add `<name>` to [dependencies] from the same source, with `allow-build = true`
```

A permitted dependency's rules run in that dependency's root. The placeholder paths follow the rule above, with that dependency's root in place of the project root. `{in}` and `{dir}` are relative to that dependency's root, and because the generated-files directory is outside the dependency's root (in the user's project's output directory), `{out}`, `{gendir}` and `{depfile}` are absolute.

The generated-files directory of a permitted dependency's rules is `<target-dir>/<profile>/gen/<dependency name>/` (the output directory is the user's project's). What is done with the files made (above) is the same: a C/C++ source is compiled as part of that dependency's body, and the generated-files directory is added to the include path of that dependency and of every package that depends on it, directly or not.

`check` and `lint` do not compile dependencies, but they still run permitted dependencies' rules, because the user's sources may include headers made by a dependency's rules.

**Errors** ([design principle 9](../concept.md#9-handle-complex-configuration-and-never-be-silently-wrong); no silent doing nothing):

- When the settings are read (exit code 3, naming which rule in `Cuno.toml`):
  - `inputs` or `outputs` missing or empty. Both `command` and `commands` present, neither present, or either empty (an empty command inside `commands` included).
  - A program that is empty or holds a placeholder.
  - An unknown placeholder, a placeholder where it cannot be used, or `{out}` when `outputs` has two or more entries.
  - `..`, an absolute path or an empty output in `outputs`.
  - A glob that cannot be read (one starting with a drive letter (`C:`) or `/` included).
- When the build is planned (exit code 3, before anything runs):
  - A pattern in `inputs` that matches no file (except in a rule with `allow-empty = true`, which runs nothing when no file matches).
    - Reason (an error by default): to catch a mistyped pattern. Only when a rule is written before there are sources for it (`shaders/cs/*.hlsl` before the first compute shader is written) does `allow-empty` permit it.
  - Two outputs (of one input, or of two inputs or two rules) that are the same file.
  - An output that overlaps another output's directory (`out` and `out/x.h`).
  - An output that is the generated-files directory itself (an output of `{dir}` alone for an input in the root).
  - The command's program not found (a name is looked for only in `PATH`'s absolute directories, never in the project's).
- When it runs (exit code 1, as a failed compile):
  - The command fails (with `commands`, the first one that fails; the rest do not run).
  - It succeeds without writing one of the outputs it declares (`the rule for <input> did not write <output>`). The outputs and the dependency file are removed before it runs, so what an earlier run left is never taken for this run's.

The command's output is shown as a compiler's is ([Commands specification](commands.md#format)). With `-v`, the command run is shown. With `commands`, every command is shown in order when the rule's step starts (a later one is shown even if an earlier one fails and it is not run). The output is shown joined in the commands' order, standard output and standard error each.

## Output

**File names on Linux**: objects are `.o` (with `.d` for the header dependency files), executables and test executables have no extension, `static` is `lib<name>.a` (`ar rcs`) and `shared` is `lib<name>.so`. There is no import library.

A `shared` package's `.so` is placed beside the executables, like a DLL on Windows. Executables are linked with `-Wl,-rpath,$ORIGIN`, so they look for the `.so` beside themselves. Test executables look in the same directory by a path relative to their own place (`-Wl,-rpath,$ORIGIN/../../..`; [Linking](#linking)). A recipe's `.so` is also copied beside the executables (the `*.so` and `*.so.*` in the recipe's `install/lib/`).

- Reason: they start outside cuno (run by hand, in a debugger, or with the whole `target/` copied elsewhere) without setting `LD_LIBRARY_PATH`. It is the same placement as on Windows, so the rules that decide where outputs go do not differ by OS.

On Linux, the sources of a `shared` package are compiled with `-fPIC -fvisibility=hidden`, and those of a `static` package with `-fPIC` (the body is also used for the executables and tests, so the same objects are linked into them too; [Compiling](#compiling)).

**compile_commands.json is always generated** (for clang-tidy and editor completion).

It is placed **at the project root** (`<project>/compile_commands.json`). `cuno new` adds it to `.gitignore`. In a workspace, a single one is placed at the root and lists the sources of every member ([Configuration files specification](manifest.md#what-is-shared)).

- Reason: clangd only searches automatically in "the parent directories of the source" and their `build/` subdirectories, not inside `target/`. Placing it at the root lets clangd work with no configuration. It is a generated artifact, not a configuration file users write, so it does not conflict with the "don't add configuration files" policy.
- Other approaches considered: placing it inside `target/` and having cuno generate `.clangd` (adds a configuration file); having users configure the location in their editor (shifts the effort to users).

**Generation is independent of compilation**: cuno generates it from the build graph (the compile commands scheduled to run). Regardless of whether compilation succeeds, running any of `build` / `run` / `check` / `test` / `bench` / `lint` updates it to the latest content. Once the compiler to use is decided, it is written even when the build's planning fails (a rule's program not found, a path too long, and so on), before the error is reported, because editors open sources while the project cannot be built. The sources in `benches/` are listed too, with the `dev` settings. `fmt` does not generate it (because it works without a compiler; [Development tools specification](dev-tools.md#target-files)). `cuno lint` works even if nothing has been built yet.

**Self-contained content**: the MSVC / Windows SDK include paths and the MSVC version in use (`-fms-compatibility-version=<cl version>`) are written explicitly.

- Reason: so that clangd running outside a Developer Command Prompt can still find the standard headers and Windows headers, and analyze with the same `_MSC_VER` as the build.

They are written as follows.

- The include paths are written so that they are searched after the tool's own built-in headers (`/imsvc` in cl style, `-idirafter` for clang).
  - Reason: in the build, too, `INCLUDE` is searched after the built-in headers. With `-isystem`, the Windows SDK's `stddef.h` and the like would be found before clang's own, and a program different from the build's would be analyzed.
- The include paths are written before the compile's arguments.
  - Reason: in the build, `INCLUDE` is searched before a `-idirafter` in the user's `flags`, so writing them after would search the user's directory first and could analyze different headers from the build's.
- The clang form also gets `-nostdlibinc`. `-nostdlibinc` keeps clang's own built-in headers and drops only the other standard locations. The cl form's `/imsvc` is searched before `INCLUDE`, so it needs none.
  - Reason: clang searches the headers of the `INCLUDE` environment variable (or, when it is absent, of the Visual Studio it finds itself) before `-idirafter`, so without it a tool would analyze another toolset's standard headers, depending on the environment it runs in.
- For GCC on Windows, GCC's own include directories ([Toolchain specification](toolchain.md#mingw-gcc)) are written in place of the MSVC and Windows SDK include paths, in the same form (`-nostdlibinc` and `-idirafter`), and the target `--target=x86_64-w64-mingw32` and the GCC version (`-fgnuc-version=<GCC version>`) are written too.
  - Reason: clang-based tools do not learn the target from the program name `gcc`, so they read the MinGW headers as the default `x86_64-pc-windows-msvc` and fail with errors in `stdio.h` and the like. With the target written, they read GCC's headers as they are (checked with clang-tidy 22 and GCC 16). The version is written, as `-fms-compatibility-version` is for MSVC, so that analysis uses the same `__GNUC__` as the build. Without it, clang claims to be GCC 4.2.1 and analyzes the inside of `#if __GNUC__ >= 10` differently from the build.
- On Linux, for both clang and GCC, the build's command is written as it is: no include directory list (`-nostdlibinc` and `-idirafter`), no target and no `-fgnuc-version`. The clang-based tools find GCC's headers themselves, as Linux Clang does.
  - Reason: on Linux the standard headers are in fixed places on the system, not in environment variables, so a tool finds them itself. Made to claim GCC's version, clang reads glibc's and libstdc++'s headers using GCC-only forms it does not support, and analysis fails (checked with clang 18 and GCC 13: glibc's `<stdio.h>` fails on the `__malloc__` attribute with arguments). The clang-based tools' default target is GCC's, so no target is needed either.
  - Cost: a GCC command is analyzed with clang's `__GNUC__` (4.2.1), not GCC's. The inside of `#if __GNUC__ >= 10` is analyzed differently from the build.

**Written in the form clang-based tools read**: the file is read by clangd and clang-tidy, which read cl commands as clang-cl too. So only the following three points are rewritten, to keep the meaning the same as in the build.

- `/c` is written `-c` (cl accepts it too), because when only analyzing, clang-cl warns that `/c` is an unused argument, and under `warnings-as-errors` that warning becomes an error.
- MSVC standard switches that clang-cl does not know (`/std:c++23`, `/std:clatest`) are rewritten to clang-cl's switch for the same standard (the clang-cl column of the [Compiling](#compiling) table). Left as they are, clang-cl would ignore them and analyze with an older standard.
- MSVC's `/GL` (from `lto`) is not written. It is a link-time optimization switch with no bearing on analysis, and when only analyzing, clang-cl warns that it is an unused argument, which under `warnings-as-errors` becomes an error.

When the content is the same as last time, the file is not rewritten, so that an editor watching it does not reanalyze after every build.

**Content is always fixed**: it contains the commands for "the `dev` profile with `CUNO_TEST` defined". The content does not change regardless of which profile is built.

- Reason: editor completion and clang-tidy can analyze in-source test code as well (just as rust-analyzer analyzes test code). If the content changed with every build, the editor's analysis results would fluctuate.

Each compile's output (`output`) names where that test build's object is ([Output directory](#output-directory)). The normal build's object is compiled without `CUNO_TEST`, so naming it would point at something else.

Entry files are not part of a test build ([Project layout specification](project-layout.md)), but they are listed so that editors and clang-tidy can analyze them; their `output` is where the test build's layout would put them (no build makes anything there). Files under `tests/` are listed too. The bundled runtime (`cuno/test_main.c`) is not listed, because it is not the user's source.

The sources made by rules and the generated-files directory ([Custom rules](#custom-rules)) are also written where the `dev` build makes them. Files are there only after `build` / `run` / `test` / `check` has run in the `dev` profile, or after `cuno lint`. If only another profile such as `--release` has been built, the editor cannot find the generated headers.

- Reason: to keep the content fixed regardless of profile. Running the `dev` rules on every build of another profile would let them be found, but it would mean running programs for a profile that is not being built.

The header dependency arguments ([Always-on flags](#always-on-flags)) are left out of each compile's command. They make the compiler write a file that cuno uses to decide what changed, and have no bearing on what the source means.

It is written to a new file beside it, named after the cuno process (`compile_commands.json.<process id>.partial`), then renamed. Two builds running at once never use the same one. Whatever is already at that name (such as a link the project put there) is removed first; if it cannot be, nothing is written and the warning below is given. Either way, nothing is written through it.

If the file cannot be written, cuno prints a warning. Failing to write it never stops the build.

```text
warning: could not write compile_commands.json: <reason>
```

### Output directory

The default is `target/`. Its contents are organized by target.

- Normal: `target/<profile name>/`. However, the `dev` profile uses `debug/`, as in Cargo (`target/debug/`, `target/release/`; custom profiles keep their name, e.g. `target/profiling/`).
- When cross-compiling: `target/cross/<target>/<profile name>/`
  - Reason: grouping them under `cross` keeps a custom profile named like a target (`aarch64-linux-android` and so on) from pointing to the same directory.
- Test builds: `target/<profile name>/test/<package name>/` (below).
- Intermediate files (objects, etc.): `target/<profile name>/obj/<package name>/`. Prevents collisions when multiple projects share the output directory.
- Libraries (`[lib]`): `target/<profile name>/lib/`; the DLL alone in `target/<profile name>/` ([Project layout specification](project-layout.md#libraries); for their names, see "Building a library" above).

cuno makes six directories in the profile's directory: `bench` (benchmarks), `coverage` ([coverage](testing.md#coverage)), `gen` (rule outputs), `lib`, `obj` and `test`. Executables and packages cannot take any of these names ([Project layout specification](project-layout.md#entry-files-and-package-body)).

Reason: on an OS without executable extensions, an executable and a directory of the same name are the same path. The names are rejected on every OS so that a project that builds on one OS does not stop on another.

Benchmark executables go in `target/<profile name>/bench/<package name>/bin/`. The objects of the sources in `benches/` are placed in the same intermediate directory as the package body's (`target/<profile name>/obj/<package name>/benches/...`), and the package body is linked from the program build's objects as they are.

The output directory of test builds is `target/<profile name>/test/<package name>/`. It is kept separate so that objects built with `CUNO_TEST` defined do not mix with normal build objects. The package name is included for the same reason as for intermediate files. As with intermediate files, objects are placed by the source's position in the project (`target/debug/test/<package name>/src/calc.cpp.obj`).

- Test executables go in `test/<package name>/bin/`: `<package name>` for in-source tests, and `tests-foo` for `tests/foo.cpp` (each with the platform's executable suffix; `.exe` on Windows).
- Objects of the bundled runtime ([Testing specification](testing.md)) go in `test/<package name>/cuno/`.
- The files through which `cuno test` receives test results go in a directory made for each run under `test/`, and are removed when the run ends. This keeps two `cuno test` running at the same time from reading each other's results.

Reason: so that the executables do not overlap with where objects go (`src/`, `tests/`).

When two test executables would have the same name (`tests/foo.c` and `tests/foo.cpp`, or a package named `tests-foo` and `tests/foo.cpp`, etc.), it is an error (exit code 3) that names both files. In-source tests are shown as `src/`. Names are compared the same way as for duplicate executable names ([Project layout specification](project-layout.md)): case-insensitively on Windows.

```text
error: two test executables are named `tests-foo`: src/ and tests/foo.cpp
```

- Reason: building them under the same name would let one link overwrite the other, and that test would never run while the run is still reported as a success.

Within the output directory, the names of the files and directories that cuno makes from the names of sources and tests (objects, test executables, etc.) have each character that is not ASCII written as `%` followed by two uppercase hexadecimal digits for each of its UTF-8 bytes (`日本語.c` becomes `%E6%97%A5%E6%9C%AC%E8%AA%9E.c.obj`). `%` itself is also written as `%25`. A name that cannot be read as Unicode (one holding an unpaired surrogate) has each UTF-16 unit that is not ASCII, and `%`, written as `%u` followed by four uppercase hexadecimal digits. This is the same for every compiler.

- Reason: MinGW's GCC assembler and linker cannot open paths that are not ASCII ([Toolchain specification](toolchain.md#mingw-gcc)). Because `%` is rewritten too, two different names never become the same name.

`cuno clean` (with no arguments) deletes the entire output directory, as in Cargo.

A build (`build` / `run` / `check`) puts a marker file `.cuno-target` directly in the output directory when it creates the directory, or when it starts using an empty one. It does not put one in an existing directory that has contents. `cuno clean` does not delete an output directory without this marker.

- Reason: even when the output directory points inside the project, it may be a directory cuno did not create, such as `src` or `.git`. Naming rules cannot fully guard against this, so cuno deletes only what it knows it created itself.

On Windows, a build also puts `.cuno-msvc`, which remembers what cl.exe printed, directly in the output directory ([Toolchain specification](toolchain.md#visual-studio--build-tools)).

Users can change the output directory. Precedence:

1. Command-line argument `--target-dir`
2. Environment variable `CUNO_TARGET_DIR`
3. Project-level `.cuno/config.toml`
4. `[build] target-dir` in `Cuno.toml`
5. User-level `<cuno home>/config.toml`
6. Default value `target/`

If the output directory is empty, or is the project root or a directory above it (outside a project, the current directory or a directory above it; outside a project the build commands and `cuno clean` report the missing project first, so it is `cuno doctor` that reports this, [Commands specification](commands.md#cuno-build--cuno-check)), it is an error (exit code 3).

This holds whichever layer sets it (an empty `CUNO_TARGET_DIR` environment variable counts as unset, [Configuration files specification](manifest.md#two-levels-of-settings)), and the value of a layer that loses on precedence is checked too (even with `--target-dir`, `target-dir = "."` in `Cuno.toml` is an error).

- Reason: if the result depended on how the path is written (`""`, `"."`, `"a/.."`) or on which layer wins, the error would first appear only when another layer's setting is removed.
- Reason: `cuno clean` deletes the whole output directory. Allowing something like `target-dir = "."` would delete the project's sources with it.

The output directory can also be written in Windows' `\\?\`-prefixed form (`\\?\C:\…`, `\\?\UNC\<server>\<share>\…`). cuno turns the value of every layer into the plain form (`C:\…`, `\\<server>\<share>\…`) and uses that.

- Reason: when linking, MSVC's cl.exe mangles `\\?\`-prefixed object paths before passing them to link.exe, and the link fails (checked with cl 19.52; clang, clang-cl and GCC succeed). Every compiler is given paths written the same way. `\\?\`-prefixed paths are produced by tools that normalize paths (Rust's `canonicalize`, for example), so a value handed over from one of them should still build.

A value whose plain form would point somewhere else is an error (exit code 3), because under `\\?\`, `.` and `..`, a trailing `.` or space in a name, `/`, and device names such as `CON` are all taken as literal names. This covers the following.

- A `.` or `..` component
- A name ending in `.` or a space
- A name containing `/`
- A device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`; compared without regard to case on the part before the first `.`, so the same with an extension)
- A drive with no root (`\\?\C:`; the plain `C:` is that drive's current directory)
- A share with no server or no share name (`\\?\UNC\<server>`; in plain form it becomes a path on the current drive)
- A `\\?\` path that is neither a drive nor a share (`\\?\GLOBALROOT\…`, for example)

The error is as follows. `<which value>` is `--target-dir`, `CUNO_TARGET_DIR`, or, for a value from a file, ``` `build.target-dir` in <file> ``` (with the line it is written on, as the other `target-dir` errors show).

```text
error: <which value> is `<path>`, which cannot be written without \\?\
help: write the output directory without \\?\
```

As with the other `target-dir` checks, the value of a layer that loses on precedence is checked too. A value that can be converted is checked in its plain form for being empty or the project root or above, and, from a layer kept in the project, for pointing inside the project.

- Reason: fixing it silently would put the output in a directory other than the one the user pointed at, and `cuno clean` would delete that directory.

When the host is Windows, the build commands (`build` / `run` / `check` / `test`) check the absolute path length of every planned step's output (up-to-date steps that will not run included) and of the files kept beside it (the records `<output>.cuno-state` and `<output>.cuno-output`, and `<output>.cuno-start`, which measures when the step started). If any of these paths is longer than 259 characters, it is an error (exit code 3) before anything is compiled.

The length a directory can be created at (247 characters) is not checked separately. A record's name is its output's with 12 characters (`.cuno-output`) added, so when the record's path is within 259 characters its directory is always within 247.

Lengths are counted in UTF-16 units. This does not depend on Windows' long path setting (`LongPathsEnabled`).

`cuno test` also checks the temporary files a run creates, at the longest their names can be (`test/cuno-test-4294967295-99/result-99999-99999.txt`, the process ID and the numbers at their most digits).

The records kept beside an output (`<output>.cuno-state`, `<output>.cuno-output`) are each written to a new file in the record's own directory, under a name of the cuno process and the record (`.cuno-partial-<process id>-<n>`), and then renamed to the record's name. Two builds or steps running at once never share one; whatever is already at that name (a link the project put there, for instance) is removed first, and if it cannot be, nothing is written (for `.cuno-state` that step runs again next time; for `.cuno-output` nothing is shown the next time it is up to date). This `.partial` is checked too, at its longest (`.cuno-partial-4294967295-18446744073709551615`), in each output's directory.

A header dependency file and a PDB are shorter than the record of the same object or executable, so checking the records is enough.

The error is as follows. `<path>` is the absolute path of the longest file over the limit.

```text
error: the build would write <path>, which is <n> characters, longer than Windows allows
help: build into a directory with a shorter path (--target-dir, CUNO_TARGET_DIR or [build] target-dir)
```

- Reason: beyond Windows' MAX_PATH (260 including the terminator; a directory can be created only up to 248, the terminator included), MSVC and GCC fail to compile, while clang and clang-cl build but the executable they make cannot be started (checked on Windows with `LongPathsEnabled` at its default of 0). Each compiler fails differently, and only partway through, so the build is stopped before it starts, the same way for all. Enabling `LongPathsEnabled` does not mean a compiler handles long paths, so the setting does not change this.

A `target-dir` in a layer kept in the project (`Cuno.toml`, `.cuno/config.toml`) must point inside the project. Pointing outside it is an error (exit code 3), even in a layer that does not win. The error names the file and line where it was written.

```text
error: `build.target-dir` in .cuno/config.toml points outside the project: <path>
help: set it in the user-level config, CUNO_TARGET_DIR or --target-dir to put the output outside the project
```

To put the output outside the project, set it in the user-level config, the `CUNO_TARGET_DIR` environment variable or `--target-dir`.

- Reason: these files can be distributed with a repository. `cuno clean` deletes the output directory without running anything, so a cloned project must not be able to make it delete a directory outside the project. On builds trusting a project's settings, see [Configuration files specification](manifest.md#a-projects-settings-and-trust).

If the default output directory (the project's `target`, used when no command line option, environment variable or configuration file sets `target-dir`) is a link (a junction or a symbolic link), it is used as is, and the output goes to where the link points. It is not an error even if it points outside the project. Where the link points is not checked (if it does not exist, creating the output directory fails).

The path length above is measured on the path as written through the link. `cuno clean` removes only the link, whether or not the marker file is there, and not the contents of where it points. A written `target-dir` is handled as above, unchanged.

- Reason: such a link is one the user makes to put the output on another disk. Because `cuno clean` does not delete where the link points, even a link committed to a cloned project cannot make it delete a directory outside.

`cuno new` adds the output directory to `.gitignore`.

## Profiles

`dev` (default) and `release` are built in. Switch with `--release`.

Custom profiles can be created by inheriting an existing one. Use one with `--profile <name>`.

```toml
[profile.profiling]
inherits = "release"   # Profile to inherit from (dev / release / another custom profile)
debug-info = true

[profile.profiling.build]
defines = ["PROFILING"]
```

- A custom profile requires `inherits`. Without it, it is an error (exit code 3). `inherits` cannot be written in `dev` and `release`. A chain of inheritance ends at `dev` or `release`. A cycle, or a profile that does not exist, is an error (exit code 3).
- Values are layered starting from the parent. For `opt-level`, `debug-info`, `debug-assertions` and `lto`, what is written overrides the parent's value. `[profile.<name>.build]` is also layered on top of the parent's `[profile.<parent>.build]` (the same layering as the other layers; [Configuration files specification](manifest.md#settings-layering)).
  - Reason: if definitions written in `release` were silently dropped in a profile that inherits from it, the build would use flags different from what `Cuno.toml` intends.
- The output directory is `target/<name>/` (`debug` for `dev`, `release` for `release`). A name is ASCII letters, digits, `-` and `_`, and starts with a letter. The following names cannot be used (case-insensitive). A name that breaks these rules is an error (exit code 3).
  - Names of the directories cuno writes directly under the output directory: `debug`, `release`, `recipes`, `ide`, `cross`
  - Names Windows does not allow for files: `con`, `prn`, `aux`, `nul`, `com1` to `com9`, `lpt1` to `lpt9`
- Two profiles that differ only in case (`Fast` and `fast`) cannot both be defined in one `Cuno.toml`. Doing so is an error (exit code 3).
  - Reason (for this item and the one above): if two builds with different settings overwrote each other in the same place, every switch would rebuild everything, and stale artifacts could be used. The default file systems of Windows and macOS are case-insensitive, so `Fast` and `fast` become the same directory. So that the same `Cuno.toml` reads the same on every OS, cuno refuses these on every OS.
- In a workspace, every member has the custom profiles written in `[workspace.profile.<name>]` ([Configuration files specification](manifest.md#inherited-settings)). A member can also define one in its own `Cuno.toml`. If any member being built does not have the profile, it is an error (exit code 3) that names the member.
  - Reason: this matches `dev` / `release`, whose settings are per member. Building a member that lacks the profile with another profile without a word would use flags other than `Cuno.toml` means.
- Dependencies are also built with the root's profile (with its inheritance resolved) ([Dependencies specification](dependencies.md#building-together-with-dependencies)). CMake builds of recipes, as before, do not depend on the profile (except for `sanitize`; [Dependencies specification](dependencies.md#building)).
- A profile given to `--profile` that does not exist is an error (exit code 3), which shows the ones that exist (`help: use dev, release or profiling`).

For descriptions of each item and its values, see `[profile.<name>]` in [Configuration files specification](manifest.md).

## Build settings

**Defines / include paths**: written in `Cuno.toml`.

```toml
[build]
defines = ["GAME_DEBUG"]
include-dirs = ["third_party/include"]
```

**Raw flags escape hatch**: when the abstracted settings are not enough, raw flags can be written per compiler family.

```toml
[build.msvc]
flags = ["/Zc:preprocessor"]
```

**Precompiled headers**: opt-in. cuno absorbs the differences between compilers.

```toml
[build]
precompiled-header = "src/pch.h"   # Path from the package root
```

- cuno force-includes this header at the start of every source of the package (`/FI` for MSVC and clang-cl, `-include` for clang and GCC). Sources need not write `#include "pch.h"`.
  - Reason: every compiler compiles with the same meaning, whether or not it can use the PCH. If sources `#include` it at the top, a source that forgets to is an error on MSVC, while clang and GCC silently compile it without the PCH.
- One PCH is made in the package's language (C if only `c-std` is written, C++ otherwise; [Configuration files specification](manifest.md#package)) and used only for sources in that language. It is not included in the C sources of a C++ package. A C source that relies on the header's contents fails to compile.
- How it is made: MSVC and clang-cl make it with `/Yc` from a source holding a single declaration and compile each source with `/Yu` and `/Fp`. clang makes a `.pch` with `-x c++-header` (`-x c-header` for C) and uses it with `-include-pch`. GCC makes a `.gch` from a file that only `#include`s the header, and uses it by `-include` of that file. The PCH is made separately: for the program build in `target/<profile name>/obj/<package name>/pch/`, and for the test build in the test objects' directory.
  - Reason: GCC warns about a header's `#pragma once` when it compiles the header itself. The test build compiles with `CUNO_TEST` defined, so its PCH holds something other than the program's.
- When the PCH is rebuilt, every source that uses it is rebuilt (whatever the recorded header dependencies say).
  - Reason: even with a compiler whose recorded source dependencies do not show a change to a header inside the PCH, no object compiled with a stale PCH is kept.
- `compile_commands.json` and `cuno check` only force-include the header and do not use the PCH (except `cuno check` with a compiler that checks by compiling). `compile_commands.json` lists only the force-included header (`-include` / `/FI`), not the flags that use the PCH.
  - Reason: editors (clangd) cannot read the compiler's PCH. Including the header lets them analyze the source with the same meaning.
- It is also used for the integration tests in `tests/` and for test builds. It is not used for dependency packages (a dependency's `precompiled-header` is used in that dependency's build).
- The path is read from the package root (from the workspace root when written in `[workspace.build]`, as other paths there are). If no header file is there, it is an error (exit code 3). The same holds when writing `compile_commands.json` (`cuno lint` and so on).
- `precompiled-header = ""` in a later layer turns off an earlier layer's header (for example, off for release only in `[profile.release.build]`).
- A package with no source in the header's language, such as a header-only library, makes no PCH. The header is not included in cuno's test runtime (`test_main.c`, `test_registry.c`) or in the framework sources cuno compiles (doctest's `doctest_impl.cpp` and `doctest_main.cpp`), which are not the package's source. MSVC's test build of C defines a different `CUNO_TEST_UNIT` for each source, so there the header is only force-included and no PCH is used.

**Unity builds**: opt-in. For speeding up full builds of large projects.

```toml
[build]
unity = true
unity-exclude = ["src/legacy/*.cpp"]   # Sources left out of the batches (optional)
```

- In the builds of `cuno build` and `cuno run` (not the test builds), the sources of the package body (those in `src/` other than the executables' entry files) are sorted by path and compiled, per language, eight at a time as one file. The combined files go in `target/<profile name>/obj/<package name>/unity/` and `#include` each source by its path as is. A file is named from its contents, so when the sources in a batch change, it is compiled again as a different file. Batch files no longer used are removed.
  - Reason: with eight per batch, batches compile in parallel, and changing one source rebuilds only its batch. cuno decides the batch size; no setting is added for it. Adding a source regroups, and so rebuilds, the batches after it.
- The executables' entry files (the sources with `main`), the tests in `tests/` and sources generated by custom rules are not batched.
- The test builds of `cuno test` and `cuno check` compile each source without batching.
  - Reason: tests check the code as written, not code whose meaning batching has changed. With the way tests are written ([Testing specification](testing.md)), helpers that users place in each source under the same name (`static` functions and the like) also collide when batched. `cuno check` gives diagnostics for each source. So `cuno check` may report warnings that only the batched build lets through (below).
- Sources that match a `unity-exclude` pattern (a path from the package root; one written in `[workspace.build]` is, like other paths there, a path from the workspace root, [Configuration files specification](manifest.md)) are left out of the batches and compiled on their own. Use it for sources that do not compile when combined, such as ones with `static` functions of the same name.
- When a `unity-exclude` pattern matches none of the sources to be batched, the build continues and cuno warns. A `[workspace.build]` pattern is warned about when all members are built (no member is selected with `-p`) and it matches no source of any member.

  ```text
  warning: `<pattern>` in unity-exclude of <file> matches no source that is batched
  ```

  - Reason: a mistyped pattern silently puts a source meant to be excluded into a batch. For a source that still compiles when combined but changes meaning (above), cuno reports success and builds a wrong program.
- When combined, one source's `using namespace`, macros and `#pragma` (suppressing warnings and the like) also take effect in the later sources of the same batch. A header that an earlier source already read (one with `#pragma once` or an include guard) is not read again with settings a later source `#define`s before it (`NOMINMAX` and the like). None of these is a compile error: which function is called or a value can change, and a warning that `warnings-as-errors` should stop can get through. A unity build is an opt-in used with this understood.
- `compile_commands.json` lists each source as it was before combining.
  - Reason: editors look up the command for the source they open.

**Build cache**: cuno does not use a build cache (sccache / ccache), nor does it enable one by default (`[build] cache` in the config in [Configuration files specification](manifest.md), [roadmap](../roadmap.md#future-considerations)).

## Open questions

All of these concern layer 3 (build scripts), which is not implemented.

- The cases in which build scripts report an error according to [design principle 9](../concept.md#9-handle-complex-configuration-and-never-be-silently-wrong) (no matching files, a declared output not produced, overriding a declaration, an input missed by the change check), and the evaluation order (written on the same page as [Configuration files specification, "Settings layering"](manifest.md#settings-layering))
- Build script file name, Lua version (Lua 5.4 / LuaJIT / Luau, etc.), and API
