# Project Kinds and Layout

This page defines how cuno interprets a project's directory layout. It also defines the artifacts one package produces, how the sources to compile are collected, what is linked with what, and how libraries are built.

## Basic policy: layout and coding rules are left to the developer

The directory layout and coding rules of C/C++ code are **freely decided by the developer**. cuno does not enforce a particular layout.

- Examples: people who separate public headers into `include/`, people who keep headers and implementation together in `src/`, people who split into `Public/` / `Private/` in the Unreal Engine style. All of these are supported.

Developers can **freely impose constraints** on their own project in `Cuno.toml` (location of public headers, location of sources, etc.).

## Default layout + overridable

This reconciles "nothing is enforced" with "works without configuration".

If nothing is written in `Cuno.toml`, the project is **interpreted** as the following default layout (rules for what each location is treated as). For the files that `cuno new` actually generates, see "Generated files" in [Commands specification](commands.md) (not everything in this diagram is generated).

```text
mygame/
├── Cuno.toml
├── include/mygame/   # public headers (libraries only)
├── src/
│   ├── main.cpp      # executable (default)
│   ├── lib.cpp       # one file of the package body (with [lib], the body becomes the library)
│   └── bin/*.cpp     # additional executables
├── tests/            # integration tests
├── examples/
└── benches/
```

Every location can be overridden in `Cuno.toml` (what can be overridden now is `[[bin]] path`, `include-dirs` and `[lib] public-headers`; `[lib] sources` is not implemented). Example (Unreal Engine style):

```toml
[lib]
kind = "static"
public-headers = ["Public"]
sources = ["Private"]
```

## Counting artifacts

- 1 package = **at most 1 library + multiple executables**.
- If multiple libraries are needed, split them into multiple packages in a **workspace** (how to write one: [Configuration files specification](manifest.md#workspaces-workspace)).
  - Example (game): three packages, `engine` (library), `game`, and `editor`, in one workspace.
- Creation: `cuno new` creates an executable (default); `cuno new --lib` creates a library.
- Only a package that writes `[lib]` builds a library ([below](#libraries)). Without it, the package builds executables only, as before, and integration tests in `tests/` work by linking the package body ("Source collection and linking" below).

## Source collection and linking

### Target files

All sources under `src/` are compiled, except that a directory with its own `Cuno.toml` (another package) is not read (see below).

The language is determined by file extension.

- `.c`: compiled as C.
- `.cpp` / `.cc` / `.cxx`: compiled as C++.
- `.cppm` / `.ixx` / `.mpp` / `.c++m` (C++20 module interfaces): cuno does not build them yet. When one is in the `src/` or `tests/` of a package (workspace members included), or a custom rule of that package makes one, the commands that collect sources (`build`, `run`, `check`, `test`, `bench`, `lint`, `init`) stop with an error (exit code 3) before anything is compiled. The message names the file and the package.

  ```
  error: `src/greet.ixx` in `modapp` is a C++20 module interface, which cuno does not build yet
  help: move it out of the package's sources; cuno builds .c, .cpp, .cc and .cxx files
  ```

  - Reason: if it were skipped without a word, the user would see only the compiler's error at the source that `import`s the module (`C2230: module 'greet' not found` with MSVC), with nothing saying that cuno does not build modules (#1124).
  - `cuno metadata` and the IDE commands warn and go on without that package's targets, as for other source errors.
  - `compile_commands.json` covers every member of a workspace, so it is not written, and `cuno lint` stops, even when the file is in a member that `-p` did not choose.
  - In a dependency, this is not an error: a warning names the dependency and the file, and the file is skipped. A dependency's `tests/` is not looked at, since it is not built.
    - Reason: the user may not be able to change a dependency (a Git dependency, for example). A file the dependency only keeps should not stop the build that uses it.
  - A source such as a `.cpp` that holds `export module` is not checked, since sources are not read. The build stops when the source that `import`s the module fails to compile. MSVC also fails on the file itself.

Mixing C and C++ is allowed. Files in each language are compiled with the standard in `c-std` / `cxx-std` of `[package]`. A language that is not written uses its default standard (C: `c17`, C++: `c++20`).

- Reason: C++ projects often bundle a C library (`sqlite3.c` and the like). Compiled as C++, it either fails on C++'s different conversion rules or, with its names mangled, no longer links with callers that use it as C.

Headers (`.h`) are not compiled. `cuno fmt` treating `.h` as the package's language is a matter of formatting style and separate from this ([Development tools specification](dev-tools.md)).

### Entry files and package body

| Category | Files |
|---|---|
| **Entry files** | Files that contain `main`. The file specified by `path` in `[[bin]]` (default `src/main.cpp` / `src/main.c`), and C/C++ sources directly under `src/bin/` (automatic detection when `[[bin]]` is not written; see [Configuration files specification](manifest.md)) |
| **Package body** | Sources under `src/`, **excluding**: entry files, `src/main.*`, and everything under `src/bin/` |

`src/main.*` and everything under `src/bin/` are **always excluded from the package body**, regardless of whether `[[bin]]` is written.

- Reason: writing `[[bin]]` disables automatic detection, so without this exclusion `src/main.cpp` and the like would be linked as package body into every executable and test, duplicating `main`.

When `[[bin]]` is written, files under `src/main.*` / `src/bin/` that are not listed in `[[bin]]` are not built (cuno warns about this).

The following are errors (exit code 3).

- There is no executable (no default entry file, nothing in `src/bin/`, and no `[[bin]]` written).
- A `[[bin]]` `path` has no file, or is not a C/C++ source (`.c` / `.cpp` / `.cc` / `.cxx`).
- An entry file is outside the project.
  - Reason: where its object file goes is decided from the source's place in the project ([Build specification](build.md#output-directory)).
- Two executables get the same name (a `[[bin]]` `name` written twice, or an auto-detected `src/bin/app.cpp` beside the default executable `app`, for example). On Windows names are compared without regard to case (`Tool` and `tool` are the same file too).
  - Reason: they would be the same file in the output directory.

A `[[bin]]` `path` inside a directory with its own `Cuno.toml` (another package) is also an error (exit code 3). `cuno fmt` and `cuno lint` make it the same error.

```text
error: the entry file of `t` is in another package: src/sub/main.cpp (src/sub has its own Cuno.toml)
```

- Reason: cuno does not read inside another package (see below), so if only the entry file were built, the build would use that file while `cuno fmt` / `cuno lint` skipped it as another package. Code that is neither formatted nor analyzed would end up in the executable while both report success.

`src/` or `tests/` itself having its own `Cuno.toml` is also an error (exit code 3). `cuno fmt` and `cuno lint` make it the same error.

```text
error: src/ has its own Cuno.toml, which would make it another package
```

- Reason: the place where the package's code lives being another package is almost certainly a mistake. Read silently, it would again leave the build alone using that code, as above.

An executable that has the name of a directory cuno makes in the profile's directory (`bench`, `coverage`, `gen`, `lib`, `obj`, `test`; [Build specification](build.md#output-directory)), compared without regard to case (the package name of the default executable, a `[[bin]]` `name`, `src/bin/test.cpp`, `Test` and so on), is also an error (exit code 3). It is an error on every OS. Besides the build, the same holds when writing `compile_commands.json` (`cuno lint` and so on), and `cuno metadata` empties that package's `targets` and warns.

```text
error: an executable cannot be named `test`, as cuno keeps its `test` directory beside the executables (src/bin/test.cpp)
help: name the executable otherwise with [[bin]] name; bench, coverage, gen, lib, obj and test are cuno's
```

- Reason: on Linux, with no extension, the executable would have the directory's path, so its link fails or cuno cannot make the directory. On a disk that does not tell case apart (such as `/mnt/c` used from WSL), `Test` has that path too. On Windows `.exe` is added, so they never meet; but accepting the names on Windows alone would let the same project build on Windows and fail on Linux.

The build commands (`build`, `check`, `run`, `test`) check this name when they collect the package's sources. A dependency's executables are not built, so they are not checked. The package name itself is refused by `cuno new` and `cuno init` ([Commands specification](commands.md#cuno-new-path)).

On Windows, file and directory names are handled without regard to case. `src/Main.cpp` is the default entry file too, and a `[[bin]]` `path` written `SRC/Main.cpp` is the same file as `src/main.cpp`.

- Reason: counting the same file twice under two spellings would put an entry file in the package body as well, compiling it twice and defining `main` twice.

Whether two paths are the same place is decided by where the file system gets to. Symbolic links, junctions and short names (8.3 format) are treated as the place they lead to. A file or directory that does not exist yet is the place reached by following the part that exists and continuing with the rest as written.

- Reason: comparing spellings alone would judge an output directory that points outside through a symbolic link inside the project to be "inside".

This judgement is the same everywhere cuno uses it (classifying sources, whether the output directory is inside the project, Visual Studio locations).

- Reason: if the method differs from place to place, a mistake fixed in one place happens again in another.

The part that exists in the file system is compared as the file system spells it. On Windows, only the part that does not exist yet is compared without regard to case.

- Reason: the characters a file system treats as the same do not match any case table cuno could hold (on NTFS, `σ` and `ς` are two files). Comparing by a table would treat two files as one.

Paths passed to compilers and paths displayed stay as written. Where they lead is used only for comparing.

When `src/` itself is a symbolic link, `src/` and everything in it are treated as inside the project even if it leads outside (classifying sources, where object files go, checking a `[[bin]]` `path`). A symbolic link to a directory inside `src/` is still not read, as below. The same holds for `tests/`.

- Reason: so that a setup that brings shared sources in as `src/` through a symbolic link builds as it is.

An object file's place is decided by where the source's directory leads and where the source file's name sits. A source file that is itself a symbolic link pointing outside the project is still compiled as a source in `src/`. A `[[bin]]` `path` naming a symbolic link to a file outside the project, on the other hand, is an error, since the entry file is outside the project.

A symbolic link or junction to a directory inside `src/` or `tests/` is not read, and cuno warns about it.

- Reason: a symbolic link cycle would never let the search end, and files outside the project would silently join the package body.

A directory inside `src/` or `tests/` with its own `Cuno.toml` is another package: cuno does not read it and prints the following warning. The build, `cuno fmt` and `cuno lint` all treat it the same way ([Where the package's code lives](#where-the-packages-code-lives)).

```text
warning: src/sub is not built: it has its own Cuno.toml (another package)
```

- Reason: if only the build linked the sources in it while `cuno fmt` / `cuno lint` skipped it as another package, code that is neither formatted nor analyzed would end up in the executable while both report success.

If the package itself names that directory as a `path` dependency in `[dependencies]`, there is no warning. Its contents are still not read as the package's own sources; it is built as a dependency ([Dependencies specification](dependencies.md)).

### Where the package's code lives

The places where the package's code (the C/C++ sources and headers the user writes) lives are the following directories. What `cuno fmt` / `cuno lint` act on is decided from these ([Development tools specification](dev-tools.md#target-files)).

- `src/`, `tests/`, `examples/`, `benches/`
- The public header directories of `[lib]` ([below](#libraries))
- For a file given by `[[bin]] path` that is in none of the above, the files directly in the directory that contains it (not the directories below it)
  - Reason: when that directory is the project root, including everything below it would bring `.git/`, `vendor/` and even `build/` into formatting. The build uses only the entry file from there, so the headers placed beside it are enough.

The following are excluded.

- The output directory (judged by the absolute path of the output directory actually used, including when it is changed with `--target-dir` and the like; [Build specification](build.md#output-directory))
- A directory with its own `Cuno.toml` (another package). This includes one of the places listed above that has one itself.
  - The project root is not excluded.
  - When `src/` or `tests/` itself has one, it is an error ([Entry files and package body](#entry-files-and-package-body)).

`include-dirs` is not part of these places.

- Reason: `include-dirs` often points at third-party headers (`third_party/include` and the like), and formatting them would rewrite files that do not belong to the user.
- Reason: `include-dirs` can be added in `[platform.<OS>.build]` / `[profile.<name>.build]`, so deciding its value needs the compiler and profile selected, whereas `cuno fmt` must work without a compiler.

When a place is itself a symbolic link or a junction, it is followed as `src/` and `tests/` are, and what is in it is treated as the package's. A symbolic link to a directory inside a place is not read, and cuno warns about it ([Source collection and linking](#source-collection-and-linking)).

These places are decided by directories alone, not by the selected compiler, profile or target.

### Linking rules

| Artifact | What is linked |
|---|---|
| Executable | Its entry file + package body |
| In-source test executable | Test runner + package body (entry files are not included) |
| Integration test executable in `tests/` (one per file) | Test runner + package body + that test file + the files in subdirectories of `tests/` |

**Entry files are not included in test builds**.

- Reason: to avoid a collision between the test runner's `main` and the user's `main`.
- Other approaches considered and why they were rejected:
  - Renaming the user's `main` in test builds (`/Dmain=...`): SDL3 itself does `#define main SDL_main`, which collides. Fatal for game development.
  - Replacing the entry point via linker settings: entangled with C runtime initialization, and fragile across compilers.

If tests are written in an entry file, cuno warns that they will not be run.

**Every file of the test build is compiled with `CUNO_TEST` defined, and the package body is compiled once and shared by every test executable**. The in-source tests are therefore registered in the executables in `tests/` as well, but cuno does not run them there ("Execution" in [Testing specification](testing.md)).

- Reason: compiling the files in `tests/` and the body with different definitions makes a type or inline function whose shape changes under `#ifdef CUNO_TEST` exist two ways in one program, so tests of correct code fail or tests of wrong code pass. No compiler or linker detects this.

Helper functions written inside `#ifdef CUNO_TEST` can be used from files in `tests/` as well.

The library kind (static / shared / header-only) is specified with `[lib] kind` in `Cuno.toml`.

## Libraries

A package that writes `[lib]` builds one library. Its contents are the package body (the sources in `src/` other than entry files). Its name is the package name.

The package's own executables and tests do not link the library: they link the body's objects directly, as before ("Linking rules" above is unchanged). The library is built for other packages that depend on it.

- Reason: linking from a static library lets the linker drop objects nothing refers to (code that registers itself during static initialization, in-source tests and the like), so they silently stop working, with no error.

The public header directories (default `include/`, changeable with `[lib] public-headers`; in the order written) are added to the include path of the package's own compilation, after `src/`. As with `include-dirs`, a directory that does not exist is passed as is.

Dependents are given these directories only (not `src/`). The public headers are also acted on by `cuno fmt` / `cuno lint` ([Where the package's code lives](#where-the-packages-code-lives)).

`public-headers` names directories under the package root, as paths relative to the root. `[]` means no public headers.

When the path as written, with `.` and `..` resolved, is the root itself (`.`, `""`, `include/..` and so on), outside the root (`../x`, `a/../..` and so on), or absolute, reading `Cuno.toml` is an error (exit code 3). Symbolic links are not followed.

```text
error: `lib.public-headers` names "<path>" in Cuno.toml, which is not a directory under the package
help: name a directory under the package, relative to it, such as "include"
```

- Reason: naming the root would bring `vendor/` and the like into `cuno fmt` / `cuno lint`, which would rewrite other people's code. A directory outside the root does not reach a package that fetches this one as a dependency.

With `kind = "header-only"`, any source in the body (a `.c` / `.cpp` / `.cc` / `.cxx` that belongs to the body under [Entry files and package body](#entry-files-and-package-body); entry files and sources in `tests/` are not counted) is an error (exit code 3). cuno names the first one in path order.

```text
error: [lib] kind is "header-only", but <file> is a source of the package body
help: make the library "static", or move the file out of src/
```

- Reason: no sources reach the dependents of a header-only library. The package's own build works, while its dependents get unresolved symbols.

With `kind = "static"` or `kind = "shared"`, a body with no source at all (in the same sense as above) is an error when the sources are collected (exit code 3; in every command that collects them: `build`, `check`, `test`, `run`, `lint`). A package that writes only `[lib]` is `static`, so this applies to it.

```text
error: [lib] kind is "<kind>", but the package body has no source
help: add a source to src/, or make the library "header-only"
```

- Reason: a library with no sources is either not made at all (MSVC, clang-cl, clang) or made as an empty file (GCC), and both are reported as success. It would break only in the packages that depend on it.

With `kind = "shared"`, when the DLL exports nothing (no declaration is marked with `<NAME>_API`), MSVC makes no import library. When the link succeeds but there is no import library, cuno fails the step (exit code 1).

The step's output shows the following line (after what the link printed), and, as any failed link does, ``error: could not link `<name>` `` and the line of the link's command. A failed step is not recorded, so the next build links it again.

```text
<DLL path> exports nothing, so no import library was made: mark what it exports with <NAME>_API
```

clang and clang-cl make an empty import library, and a dependent's link finds the symbols unresolved. GCC (MinGW) exports everything when nothing is marked. None of these breaks silently, so cuno does not make them agree further.

Of the library's artifacts, the static library, the import library, and the `.pdb` / `.exp` that the link makes alongside them go in `lib/` in the profile directory of the output directory.

- Reason: the default executable has the package's name, so the `.pdb` its link makes and the shared library's `.pdb` would overwrite each other in the same directory (the import library of a `shared` package's executable is not made; [Build specification](build.md#linking)).

The DLL alone goes in the same profile directory as the executables ([Build specification](build.md#output-directory)). Where `lib/` and the DLL go is the same for every compiler.

- Reason: Windows looks for a DLL in the executable's directory. In `lib/`, an executable that uses the DLL would not start outside cuno (run by hand, in a debugger, or shipped).

**Exported symbols**: in a `[lib]` package, cuno defines the macro `<NAME>_API` in every compilation of that package's sources and of `tests/` (and likewise for compile_commands.json and the analysis by `cuno lint`). A package without `[lib]` does not define it.

`<NAME>` is the package name in upper case with `-` turned into `_` (`MY_LIB_API` for `my-lib`). Put it on the declarations of the functions and variables to export (`MY_LIB_API int add(int a, int b);`).

- In the compilation of a `kind = "shared"` package itself (the body, entry files, tests), it is the export marker (`__declspec(dllexport)` on Windows, for MSVC, clang-cl, clang and GCC alike; on Linux it is `__attribute__((visibility("default")))`, and that package's sources are compiled with `-fvisibility=hidden`).
  - Reason: by default Linux exports every symbol, but then a missing marker goes unnoticed on Linux and first shows up as a link error on Windows. Exporting only what is marked exports the same symbols on every OS.
- In the compilation of a package that depends on that library, it is the import marker (`__declspec(dllimport)` on Windows, `__attribute__((visibility("default")))` on Linux; for dependencies, see [Dependencies specification](dependencies.md)).
- With `static` and `header-only`, it is empty in both.

Reason: a Windows DLL exports only what is marked, and the importing side needs a marker too. How to write it differs by compiler, so cuno defines it and the user writes a single name (design principle 4 in [concept](../concept.md)). The body is compiled once and shared with the executables and tests, so the value does not change within the package itself.

In a `[lib]` package, any entry of any `defines` in `Cuno.toml` (`[build]`, every `[platform.<OS>.build]`, every `[profile.<name>.build]`, including layers this build does not use) whose name before `=` is `<NAME>_API` is an error when `Cuno.toml` is read (exit code 3). `[build.<compiler>] flags` are not examined (raw flags are the user's responsibility).

```text
error: `<table>.defines` in Cuno.toml defines <NAME>_API, which cuno defines for `[lib]`
help: remove <NAME>_API from `<table>.defines`
```

- Reason: it would overlap cuno's definition: MSVC silently uses one of them, clang and GCC warn, and with `warnings-as-errors` the build fails. The same setting would give a different result on each compiler.

In a package with only `[lib]` and no executable, having no executable is not an error. Each command behaves as follows.

| Command | Behavior |
|---|---|
| `cuno build` | Compiles the body and builds the library |
| `cuno check` | Only checks the body (does not build the library; like every other `check`, does not link) |
| `cuno test` | Builds and runs the tests (does not build the library) |
| `cuno run` | Gives the existing error for when there is no executable (exit code 3), before building anything |

A package without `[lib]` is as before: no executable is an error.

## Open questions

- The full set of `Cuno.toml` keys for specifying the layout
- Handling of DLLs for hot reloading (we think it is handled as shared libraries plus reload support on the executable side)
