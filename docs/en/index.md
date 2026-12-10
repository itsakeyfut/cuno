---
layout: home
hero:
  name: cuno
  text: C/C++ builds from one file
  tagline: Build, run, test, format and lint from one Cuno.toml. On MSVC, Clang and GCC.
  actions:
    - theme: brand
      text: Read the guides
      link: /guides/README
    - theme: alt
      text: GitHub
      link: https://github.com/itsakeyfut/cuno
features:
  - title: One configuration file
    details: The settings you write in Cuno.toml become the flags of whichever compiler you use. They can be overridden per compiler, per OS and per profile.
  - title: Any compiler
    details: Finds and uses MSVC (cl), Clang (clang / clang-cl) and GCC. On Windows it sets up the Visual Studio environment automatically.
  - title: Tests and formatting from the same command
    details: cuno test, cuno fmt, cuno lint. The test header ships with cuno, so there is nothing to fetch.
  - title: Dependencies
    details: Git, URL and path dependencies, plus existing libraries used through recipes. What was fetched is recorded in Cuno.lock, and the next build uses the same.
---

# cuno Documentation

## Installation

Windows (PowerShell):

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

Linux and macOS:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Other ways to install are in [distribution.md](specs/distribution.md#installation).

## Contents

- ### Guides
    - [About the guides](guides/README.md)
    - [Getting started](guides/getting-started.md)
    - [Building and running](guides/build-and-run.md)
    - [Configuration](guides/configuration.md)
    - [Compilers and toolchains](guides/compilers.md)
    - [Testing](guides/testing.md)
    - [Formatting and static analysis](guides/fmt-and-lint.md)
    - [Dependencies and recipes](guides/dependencies.md)
    - [Migrating from other tools](guides/migration.md)
    - [Settings for game development](guides/game-development.md)
- ### Reference
    - [Commands](specs/commands.md)
    - [How to read the specification](specs/README.md)
    - [Overview](specs/overview.md)
    - [Project layout](specs/project-layout.md)
    - [Configuration files](specs/manifest.md)
    - [Toolchain](specs/toolchain.md)
    - [Build](specs/build.md)
    - [Dependencies](specs/dependencies.md)
    - [Testing](specs/testing.md)
    - [Development tools](specs/dev-tools.md)
    - [Distribution](specs/distribution.md)
    - [Internal structure](specs/architecture.md)
- ### Project
    - [What cuno is](concept.md)
    - [Roadmap](roadmap.md)
