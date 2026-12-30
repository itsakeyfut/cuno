# custom-rule

A custom build rule: each `config/*.h.in` is copied to a header of the same name without `.in`, so `config/version.h.in` becomes `version.h` in the generated-files directory, `target/<profile>/gen/custom-rule/`. That directory is on the include path, and `src/main.c` reads the header with `#include "version.h"`. The rule is written once per OS, under `[platform.<OS>.build]`, because a rule under `[build]` runs on every OS: Linux and macOS copy with `cp`, Windows with PowerShell's `Copy-Item`, which takes the `/`-separated paths cuno passes in `{in}` and `{out}`. A later build runs the rule again only when something it depends on changed, such as `version.h.in`: a second `cuno build` runs nothing. Change the version in `config/version.h.in` and `cuno run` prints the new one.

```sh
cuno build
cuno run
```

What each executable prints is in `expected/`, which the repository's tests compare against.

See [Custom build rules](../../../docs/en/guides/custom-rules.md#rules-per-os-or-profile).
