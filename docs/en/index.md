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
