# Custom build rules

This page covers how to write steps that are not C/C++ compiles, such as compiling shaders or generating code, in `Cuno.toml` so they become part of the build.

## Writing a rule

To make shaders part of the build in CMake, you collect the files, make an `add_custom_command` for each one, and connect them to a target, for example like this:

```cmake
file(GLOB SHADERS ${CMAKE_SOURCE_DIR}/shaders/*.glsl)
foreach(src ${SHADERS})
  get_filename_component(name ${src} NAME_WLE)
  set(spv ${CMAKE_BINARY_DIR}/${name}.spv)
  add_custom_command(
    OUTPUT ${spv}
    COMMAND glslc -fshader-stage=frag ${src} -o ${spv}
    DEPENDS ${src})
  list(APPEND SPVS ${spv})
endforeach()
add_custom_target(shaders ALL DEPENDS ${SPVS})
add_dependencies(game shaders)
```

In cuno, you write a `[[build.rule]]`: "turn each of these files, with this command, into these outputs" ([Build specification](../specs/build.md#custom-rules)). GLSL to SPIR-V with glslc looks like this:

```toml
[[build.rule]]
inputs = ["shaders/*.glsl"]
command = ["glslc", "-fshader-stage=frag", "{in}", "-o", "{out}", "-MD", "-MF", "{depfile}"]
outputs = ["shaders/{stem}.spv"]
```

| Key | What to write |
|---|---|
| `inputs` | Globs for the files to turn. Paths from the project root, written as `[fmt] exclude` is (`*`, `**`, `?`) |
| `command` | The command run for each input. No shell is involved; each element of the array is one argument |
| `outputs` | The files made for each input. Paths from the rule's generated-files directory |

Rules run as part of the usual build. Add `-v` to see the commands that ran.

```sh
cuno build -v
```

```text
   Compiling game v0.1.0 (msvc 19.52.37029)
     Running `C:\VulkanSDK\1.4.341.1\Bin\glslc.exe -fshader-stage=frag shaders/solid.frag.glsl -o target/debug/gen/game/shaders/solid.frag.spv -MD -MF target/debug/gen/game/shaders/solid.frag.spv.cuno-deps`
     ...
```

- Rules run before any compile of their package. `build`, `run`, `test`, `check` and `lint` run the rules; `fmt` doesn't.
- The command runs in the project root, in the same environment as the build (with MSVC, the Visual Studio environment).
- The program's name (`glslc`) is looked up on `PATH`. A name containing `/` or `\` is a path from the project root.

## Placeholders

The `{...}` in `command` and `outputs` are filled in for each input ([Build specification](../specs/build.md#custom-rules)).

| Placeholder | Replaced with | Example (input `shaders/ui/solid.frag.glsl`) |
|---|---|---|
| `{in}` | The input's path | `shaders/ui/solid.frag.glsl` |
| `{stem}` | The file name without its last extension | `solid.frag` |
| `{dir}` | The input's directory | `shaders/ui` |
| `{out}` | The output's path (only when `outputs` has one entry) | `target/debug/gen/game/...` |
| `{gendir}` | The rule's generated-files directory | `target/debug/gen/game` |
| `{depfile}` | The path of the dependency file (below) | |
| `{{` and `}}` | `{` and `}` themselves | |

Paths are relative to the project root, separated by `/`. Only `{stem}` and `{dir}` can be used in `outputs`.

## Where generated files go, and how they are used

Generated files go in `target/<profile>/gen/<package name>/`, and `cuno clean` removes them. Files no longer made, because a rule changed or an input was removed, are deleted before the next build, so stale generated files are not left behind to get mixed in ([Build specification](../specs/build.md#custom-rules)).

- A generated C/C++ source (`.c`, `.cpp`, `.cc`, `.cxx`) is compiled as a source of the package.
- The generated-files directory is added to the include path, so a generated header is read with `#include "greeting.h"`. For a library, the packages that use it can read it too.
- Anything else (`.spv`, say) is only made in the generated-files directory and is not used by the build.
- One rule's output can't be another rule's input. `inputs` never match a file in the output directory, and no order is set between rules.

A rule that embeds a data file in a header looks like this, for example. `tools/embed.py` is a script kept in the project that writes a header holding the file's contents as an array of bytes.

```toml
[[build.rule]]
inputs = ["data/*.txt"]
command = ["python", "tools/embed.py", "{in}", "{out}", "{stem}"]
outputs = ["{stem}.h"]
```

The generated header can be read as it is, without adding an include path.

```cpp
#include <iostream>

#include "greeting.h"

int main() {
    std::cout.write(reinterpret_cast<const char*>(greeting), sizeof greeting);
    return 0;
}
```

## Running only on change

Just like compiles, rules run only when something changed. If the command, the input and the files listed in `{depfile}` are the same as last time, and every output is there, the rule doesn't run ([Build specification](../specs/build.md#custom-rules)).

- `{depfile}` is where the command writes, in Makefile form, the files it read (a shader's `#include`s, say). glslc's `-MD -MF` and GCC's and Clang's `-MD -MF` write this form. Write it, and changes to those files rerun the rule too.
- If `{depfile}` is passed to the command but never written, there's no telling what the command read, so the rule runs every time.
- Swapping out the command's program itself (a glslc update) isn't noticed. When that happens, run `cuno clean` and then build.

## When a rule is written wrong

So that a mistyped rule never silently does nothing, cuno reports mistakes in rules as errors ([Build specification](../specs/build.md#custom-rules)).

- A pattern in `inputs` that matches no file, a program that can't be found, two outputs that are the same file and the like are errors (exit code 3) before anything runs.
- When the command succeeds but doesn't make one of the outputs you wrote, the error is `the rule for <input> did not write <output>` (exit code 1).

## Rules per OS or profile

Rules can also go under `[platform.<OS>.build]` and `[profile.<name>.build]`. They're added to the rules of `[build]` ([Build specification](../specs/build.md#custom-rules)). For example, a rule that compiles HLSL shaders with dxc on Windows only looks like this:

```toml
[[platform.windows.build.rule]]
inputs = ["shaders/*.hlsl"]
command = ["dxc", "-T", "ps_6_0", "-E", "main", "{in}", "-Fo", "{out}"]
outputs = ["shaders/{stem}.cso"]
```

## A dependency's rules

When a dependency package has rules, they run only if you write `allow-build = true` on that dependency in your own `Cuno.toml`. Without it, it's an error before anything runs. A rule can run any program, and this keeps a fetched package from quietly running programs on your machine ([Build specification](../specs/build.md#custom-rules)).

```toml
[dependencies]
shaders = { git = "https://github.com/example/shaders.git", tag = "v1.0", allow-build = true }
```

## Planned

- Lua build scripts for work that rules cannot express: Planned (no date set, #489).
