---
layout: home
hero:
  name: cuno
  text: C and C++ development, without the friction
  tagline: Build, run, test, format and lint. All you need is one Cuno.toml and the cuno command.
  actions:
    - theme: brand
      text: Get started
      link: /guides/getting-started
    - theme: alt
      text: Read the guides
      link: /guides/README
    - theme: alt
      text: GitHub
      link: https://github.com/itsakeyfut/cuno
features:
  - title: One Cuno.toml. That's it.
    details: No CMakeLists.txt, no .clang-format, no .clang-tidy. Your settings become the right flags for MSVC, Clang and GCC, and you can override them per OS, per compiler and per profile.
  - title: Bring any compiler
    details: cuno finds MSVC, Clang or GCC on your machine and just uses it. On Windows it sets up the Visual Studio environment for you, so there's no Developer Command Prompt to open.
  - title: Tests from day one
    details: No test framework to install. Write tests in C or C++ right next to your code, then run cuno test.
  - title: Format and lint in one command
    details: cuno fmt runs clang-format and cuno lint runs clang-tidy, with the rules in Cuno.toml.
  - title: Add libraries with cuno add
    details: SDL3, GLFW, Dear ImGui, box2d and more are one command away. Git, URL and path dependencies work too, and Cuno.lock makes every build use the exact same versions.
  - title: Built for games
    details: Turn off exceptions and RTTI, link the C runtime into your executable. The settings games need are ready out of the box, and Windows comes first.
---
