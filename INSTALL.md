# Installing cuno

**The install script is the recommended way**, on Windows, Linux and
macOS: `cuno self update` then keeps cuno current with one command. A cuno
installed with Cargo is updated by building it again with Cargo.

- [Windows](#windows)
- [Linux and macOS](#linux-and-macos)
- [With Cargo](#with-cargo)
- [Environment variables](#environment-variables)
- [Uninstalling](#uninstalling)

## Windows

With the install script (recommended), in PowerShell:

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

It puts `cuno.exe` in `%USERPROFILE%\.cuno\bin` and adds that folder to
your user `PATH`. Open a new terminal to use it.

## Linux and macOS

With the install script (recommended):

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

It puts `cuno` in `~/.cuno/bin` and writes `~/.cuno/env`, a script that
puts that folder first on `PATH`. It adds one line reading the script,
`. "$HOME/.cuno/env"`, to each of `~/.profile`, `~/.bashrc` and
`~/.zshenv` that exists. Open a new terminal to use it.

On macOS, cuno runs on Apple silicon (arm64) only.

## With Cargo

```sh
cargo install --locked cuno
```

Cargo puts `cuno` in `~/.cargo/bin`, which Rust's installer has already
put on `PATH`. `cuno self update` does not update it: run the command
above again for each new version, which builds cuno from source. Use the
install script unless you need cuno built by Cargo.

## Environment variables

| Variable | What it does |
|---|---|
| `PATH` | Where your shell finds `cuno`. The installers add `<cuno home>/bin` to it as above. |
| `CUNO_HOME` | Where cuno keeps itself and its data (the cuno home), in place of `~/.cuno` (`%USERPROFILE%\.cuno` on Windows). Set it before installing to install there, and keep it set afterwards. It must be an absolute path. |

**Adding cuno to `PATH` by hand**, when the installer did not reach your
shell (one that reads none of the files above):

```sh
# Linux and macOS: in your shell's startup file
. "$HOME/.cuno/env"
```

```powershell
# Windows: for your user, then open a new terminal
$user = [Environment]::GetEnvironmentVariable('Path', 'User')
[Environment]::SetEnvironmentVariable('Path', "$user;$env:USERPROFILE\.cuno\bin", 'User')
```

With `CUNO_HOME` set, use `<cuno home>/env` and `<cuno home>\bin` in place
of the paths under `~/.cuno`.

The installers' full behaviour is in
[distribution](docs/en/specs/distribution.md#installation).

## Uninstalling

How you remove cuno depends on how you installed it. Either way,
`cuno self uninstall` asks before removing anything; `-y` skips the
question.

**Installed with the install script** (`install.ps1` or `install.sh`):

```sh
cuno self uninstall
```

It removes `cuno` and the whole cuno home (`~/.cuno`, or `CUNO_HOME`),
and takes the cuno entry out of `PATH`: from your user `Path` on Windows,
and the `. "$HOME/.cuno/env"` line from your shell's startup files on
Linux and macOS. Nothing in your projects is touched.

**Installed with Cargo**:

```sh
cuno self uninstall
cargo uninstall cuno
```

`cuno self uninstall` removes only the cuno home, and says to run
`cargo uninstall cuno`, which removes `cuno` itself. Run them in this
order: once `cuno` is gone, it cannot remove its home.
