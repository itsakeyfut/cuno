# Custom build rules

This page shows how to write steps that are not C/C++ compiles, such as compiling shaders or generating code, in `Cuno.toml`, and run them as part of the build.

## Writing a rule

In `[[build.rule]]`, write "turn each of these files, with this command, into these outputs" ([build.md](../specs/build.md#custom-rules)). To turn GLSL shaders into SPIR-V with glslc:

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

```sh
cuno build -v
```

```text
   Compiling game v0.1.0 (msvc 19.52.37029)
     Running `C:\VulkanSDK\1.4.341.1\Bin\glslc.exe -fshader-stage=frag shaders/solid.frag.glsl -o target/debug/gen/game/shaders/solid.frag.spv -MD -MF target/debug/gen/game/shaders/solid.frag.spv.cuno-deps`
     ...
```

- Rules run before any compile of their package. `build`, `run`, `test`, `check` and `lint` run the rules; `fmt` does not.
- The command runs in the project root, in the same environment as the build (with MSVC, the Visual Studio environment).
- The program's name (`glslc`) is searched for on `PATH`. A name containing `/` or `\` is a path from the project root.

## Placeholders

The `{...}` in `command` and `outputs` are replaced for each input ([build.md](../specs/build.md#custom-rules)).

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

Generated files are placed in `target/<profile>/gen/<package name>/`, and `cuno clean` removes them. Files no longer made, because a rule changed or an input was removed, are removed before the next build ([build.md](../specs/build.md#custom-rules)).

- A generated C/C++ source (`.c`, `.cpp`, `.cc`, `.cxx`) is compiled as a source of the package.
- The generated-files directory is added to the include path. A generated header can be read with `#include "greeting.h"`. For a library, the packages that use it can read it too.
- Anything else (`.spv`, say) is only made.
- One rule's output cannot be another rule's input. `inputs` never match a file in the output directory, and no order is set between rules.

A rule that embeds a data file in a header looks like this, for example. `tools/embed.py` is a script kept in the project that writes a header holding the file's contents as an array of bytes.

```toml
[[build.rule]]
inputs = ["data/*.txt"]
command = ["python", "tools/embed.py", "{in}", "{out}", "{stem}"]
outputs = ["{stem}.h"]
```

```cpp
#include <iostream>

#include "greeting.h"

int main() {
    std::cout.write(reinterpret_cast<const char*>(greeting), sizeof greeting);
    return 0;
}
```

## Running only on change

Like compiles, rules run only when something changed. When the command, the input and the files written to `{depfile}` are as last time, and every output is there, the rule does not run ([build.md](../specs/build.md#custom-rules)).

- `{depfile}` is where the command writes, in Makefile form, the files it read (a shader's `#include`s, say). glslc's `-MD -MF` and GCC's and Clang's `-MD -MF` write this form. When it is written, changes to those files run the rule too.
- When `{depfile}` is passed to the command and is not written, what the command read is not known, so the rule runs every time.
- Replacing the command's program itself (a glslc update) is not seen. In that case, run `cuno clean` and then build.

## When a rule is written wrong

So that nothing silently does nothing, cuno reports mistakes in rules as errors ([build.md](../specs/build.md#custom-rules)).

- A pattern in `inputs` that matches no file, a program that cannot be found, two outputs that are the same file and the like are errors (exit code 3) before anything runs.
- When the command succeeds but does not make one of the outputs written, the error is `the rule for <input> did not write <output>` (exit code 1).

## Rules per OS or profile

Rules can also be written under `[platform.<OS>.build]` and `[profile.<name>.build]`. They are added to the rules of `[build]` ([build.md](../specs/build.md#custom-rules)). To compile HLSL shaders with dxc on Windows only:

```toml
[[platform.windows.build.rule]]
inputs = ["shaders/*.hlsl"]
command = ["dxc", "-T", "ps_6_0", "-E", "main", "{in}", "-Fo", "{out}"]
outputs = ["shaders/{stem}.cso"]
```

## A dependency's rules

When a dependency package has rules, they run only when you write `allow-build = true` on that dependency in your own `Cuno.toml`. Without it, it is an error before anything runs. A rule can run any program, and this keeps a fetched package from silently running programs ([build.md](../specs/build.md#custom-rules)).

```toml
[dependencies]
shaders = { git = "https://github.com/example/shaders.git", tag = "v1.0", allow-build = true }
```

## Planned

- Lua build scripts for work that rules cannot express: Planned (no date set, #489).
