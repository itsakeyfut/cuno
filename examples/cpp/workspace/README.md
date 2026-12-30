# workspace

Three packages in one workspace: `engine`, a static library, and two programs that use it, `game` and `editor`. The root `Cuno.toml` holds `[workspace]` and no package; its members take their version and C++ standard from `[workspace.package]`, use `engine` through `[workspace.dependencies]`, and inherit `[workspace.build]`. They share one `target/`, one `Cuno.lock` and one `compile_commands.json` at the root, and `engine` is built once for both programs.

```sh
cuno build              # every member
cuno run -p game
cuno run -p editor
cd editor && cuno run   # inside a member, that member
```

What each program prints is in `expected/`, which the repository's tests compare against.

See [Workspaces](../../../docs/en/guides/workspaces.md#creating-a-workspace).
