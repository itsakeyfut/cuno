# cuno's build engine and Ninja

*2026-12-25* `Article`

![cuno's build engine and Ninja](../../../assets/news/build-engine-and-ninja/engine.svg)

Why does cuno have its own build engine? C/C++ already has Ninja, a fast and proven build tool. If I am going to have my own engine, it has to run at least as fast as Ninja, or there is no point in having it.

In 0.8.0, which I am developing now, I am working on making cuno's engine as fast as Ninja running the same commands. This article is a **report from the middle of that development**. What I measured, what I tried, what got faster, and what I lost in exchange. I write down the experiments and their results as they are, including what I tried that did not get faster and what I dropped. In the release post for 0.8.0, I plan to share only the final results.

## How the two engines think

Both engines decide "which steps to run again". They decide it differently.

| | Ninja | cuno |
|---|---|---|
| What it reads | `build.ninja`, written by a generator (CMake and the like) | It reads `Cuno.toml` itself and builds the steps itself |
| When a step runs again | An input file is newer than the output | Anything at all differs from what was recorded |
| What it records | The step's command and its header dependencies | The step's command, the compiler's identity, and the time, size and content hash of every file the step read |

When the decision rests on modification times alone, a build can say "succeeded" and still run old code. When a file is put back to an older timestamp, when a header with the same name appears earlier in the search path, when the compiler is swapped. cuno records this much for every step so that it never makes a build that is "silently wrong".

Checking that much, though, tends to make it slower. How close can it get to Ninja without becoming silently wrong? That is what these experiments are about.

## How I measured

- **Same commands**: From the compile and link commands that cuno builds, I write a `build.ninja`, so Ninja runs exactly the same commands. Only the engine differs. I also check every time that the number of steps matches.
- **Projects**: Generated C++ projects with 1,000 sources (G1 below) and 5,000 sources (G5). Every source reads heavy headers. I also use Godot 4.8 as a real, large project.
- **Compilers**: MSVC and clang on Windows, GCC on Linux (WSL).
- **Scenarios**: A clean build, a build after changing one widely included header, a build with nothing changed (no-op below), and others.
- **Conditions**: A machine running nothing else, with 32 parallel jobs (16 for GCC on WSL). The time is measured from outside, taking the median of 5 runs.

I set the goals before measuring.

- Clean build: within 5% of Ninja
- Build after changing one header: within 10% of Ninja
- no-op: under 0.5 seconds on G1

## The starting point (2026-12-14)

This is what I measured first, building G1 with MSVC.

| Scenario | cuno | Ninja | |
|---|---|---|---|
| Clean build | 68.16 s | 62.49 s | +9.1% (misses the goal) |
| Build after changing one header | 36.27 s | 32.31 s | +12.3% (misses) |
| no-op | 2.35 s | 0.04 s | (misses) |
| Build after changing one source | 3.47 s | 1.88 s | |

On G5, the no-op took 18.47 seconds and the build after changing one source took 24.48 seconds. They grew faster than the number of sources.

There was one scenario where cuno was ahead: the build after changing one source with GCC (1.78 seconds against 3.19 seconds). GCC sometimes writes a byte-for-byte identical object even after a source is edited, and cuno notices from the content hash and skips the link.

When I looked for why it was slow, every cause came from a design chosen so as not to be "silently wrong".

- About 2.2 seconds checking "is it up to date". Each step queried the files it had read one by one, and running with 32 jobs made them fight over it instead (per step, 4.1 ms with 1 job, 68 ms with 32 jobs).
- The link's record hashed the 1,001 objects it read (751 MB) one byte at a time on a single thread: 3.8 seconds. Meanwhile, the other 31 slots sat idle.
- About 0.9 seconds before the first step started.
- A build right after an edit redid 33 steps (Ninja: 0).

## Experiments

Each case's numbers were taken when I worked on that case, before and after the change, under the same conditions. The cases were measured on different days and with the machine in different states, so one case's "after" does not always match the next case's "before".

### Case 1: Query the files only once per build ([#868](https://github.com/itsakeyfut/cuno/issues/868))

- **What I tried**: Read the state of the files once, when the build starts, and have every step use it. I also moved the checking from each step's thread to the side that hands out the steps.
- **Result**: no-op went from 3.7 → 1.63 seconds with MSVC, 5.7 → 1.94 seconds with clang, and 5.8 → 2.01 seconds with GCC.
- **What I decided in exchange**: A file edited during a build is not seen by that build (the decision uses the state when the build started). The record holds the state from before the edit, so the next build is sure to notice.
- **Decision**: Adopted.

### Case 2: The step that made an output hashes it itself ([#869](https://github.com/itsakeyfut/cuno/issues/869))

- **What I tried**: Instead of the link hashing everything at once, the step that made an object now hashes its own output on its own thread. I also switched to a faster hash, XXH3.
- **Result**: On G1 with MSVC, the clean build was +3.6% and the build after changing one header +4.5%. **Both were within the goals.**
- **What I did not lose**: The decision is still made by content, so the GCC advantage of skipping the link remained.
- **What I paid in exchange**: Because the hash changed, the previous records become unusable, once.
- **Decision**: Adopted.

### Case 3: Start the first step sooner ([#870](https://github.com/itsakeyfut/cuno/issues/870))

- **What I tried**: Write `compile_commands.json` on a separate thread alongside the build, instead of before it. When building the steps, I also stopped normalizing the object paths one by one, which took it from about 310 ms to about 73 ms.
- **Result**: no-op went from 1.28 → 0.73 seconds with MSVC and 1.77 → 0.90 seconds with clang.
- **What I paid in exchange**: Warnings about `compile_commands.json` now appear after the build output instead of before it.
- **Decision**: Adopted. The idea of remembering compiler detection was set aside here (Case 9).

### Case 4: Drop the 2-second wait ([#871](https://github.com/itsakeyfut/cuno/issues/871))

- **What I tried**: A build right after an edit redid steps because it treated "a file that changed within 2 seconds of the time the step started" as one that might have changed during the step. Now a small file is written just before a step starts, and the start of the step is measured by the file system's own clock. On file systems with coarse timestamps, the 2-second margin stays as before.
- **Result**: The steps redone dropped to 0 with every one of MSVC, clang and GCC. With MSVC, 3.91 → 0.77 seconds. Writing the small file took too little time to measure.
- **Decision**: Adopted.

### Case 5: Repeat the re-checks less ([#1017](https://github.com/itsakeyfut/cuno/issues/1017))

- **What I tried**: When I measured what made up the roughly 430–480 ms still spent checking a no-op, it was a row of things such as the check "is there a file with the same name somewhere else" (about 130 ms) and the timestamps of 140,000 inputs (about 95 ms). I gave paths numbers and compared those (interning), and merged identical checks into one.
- **Result**: no-op went from 0.696 → 0.445 seconds with MSVC and 0.891 → 0.495 seconds with clang.
- **Decision**: Adopted.

### Case 6: Read the records and the file states ahead of time ([#1024](https://github.com/itsakeyfut/cuno/issues/1024))

- **What I tried**: I measured whether the records and the file states could be read ahead of time on a separate thread while the compiler was being prepared.
- **Result**: About 510 → 460 ms with MSVC. But the file states read ahead would see old timestamps for files that later steps rewrite (the outputs of custom rules, and recipe headers), with the risk of judging a changed header to be unchanged. The safe part (reading only the records ahead) saved only 25–30 ms.
- **Decision**: **Dropped.** I do not take speed that risks being silently wrong.

### Case 7: Look up only the tools that are used ([#893](https://github.com/itsakeyfut/cuno/issues/893)), and `PATH` on WSL ([#934](https://github.com/itsakeyfut/cuno/issues/934))

- **What I tried**: Even an MSVC build looked up clang, clang-format and clang-tidy (about 140 ms). Now only the tools the command uses are looked up. On WSL, because of the Windows `PATH` (97 entries, 81 of them under `/mnt`), building the custom rules' environment took about 780 ms every time, so it is now built only when there are rules.
- **Result**: no-op went from 0.455 → 0.342 seconds with MSVC and 0.499 → 0.410 seconds with clang. With GCC on WSL, 1.097 → 0.189 seconds.
- **What I gained**: Even if the clang-tidy in `[toolchain.paths]` is broken, an MSVC build no longer stops.
- **Decision**: Adopted.

### Case 8: Do not open files that need not be opened ([#1054](https://github.com/itsakeyfut/cuno/issues/1054), [#1055](https://github.com/itsakeyfut/cuno/issues/1055))

- **What I tried**: I stopped opening the saved output file of steps that printed nothing. The locations of sources are also now taken from directory listings, instead of checking files one by one.
- **Result**: Classifying sources went from about 73 ms to 4–7 ms. no-op went from 0.450 → 0.355 seconds with MSVC and 0.551 → 0.439 seconds with clang.
- **Decision**: Adopted.

### Case 9: Remember compiler detection ([#1056](https://github.com/itsakeyfut/cuno/issues/1056))

- **What I tried**: Every build looked up where Visual Studio is (vswhere) and the version of cl.exe; I set out to remember those instead.
- **What I found**: vswhere's answer also changes with the state of the Visual Studio installation and with registry entries waiting for a restart. Using a remembered answer risked making a build fail wrongly after a restart. With clang too, under a setup like scoop, the compiler behind the same file can be updated.
- **Result**: Only cl.exe's version is remembered (checked against the file's size and timestamp). That saved about 20 ms with MSVC.
- **Decision**: Adopted with a narrower scope. A stale remembered answer would lead to the error I most want to avoid: treating old objects as up to date even after the compiler is updated.

### Case 10: Gather the records into one file ([#1057](https://github.com/itsakeyfut/cuno/issues/1057), [#1065](https://github.com/itsakeyfut/cuno/issues/1065))

- **What I measured**: The records of 1,002 steps came to 32 MB in total, yet among the 270,000 lines of (path, timestamp) pairs inside, only 2,272 were distinct. Reading them took about 47 ms, and parsing them 29–45 ms.
- **What I tried**: Make one file that writes each pair only once, and have the no-op read only that file. I checked several designs one at a time, with experiments that set out to break them.
  - Design 1 (read ahead on a thread): saved only about 34 ms with MSVC, so I dropped it.
  - Design 2: saved about 65–88 ms, but when outputs were rewritten with their timestamps preserved, as `tar -xf` does, it reported success on a stale decision. **Dropped.**
  - Designs 3 and 4: broke the same way on file systems with coarse timestamps, and when two builds ran at the same time. **Dropped.**
  - Design 5: a design that checks, with a small file, the time at which the contents were read. Even on the fourth round of experiments trying to break it, I found no way to break it.
- **Result**: I adopted Design 5 and kept the per-step records as the source of truth. no-op went from 0.231 → 0.187 seconds with MSVC, and got about 52–54 ms faster with clang.

### Case 11: Read file states without opening the files ([#1066](https://github.com/itsakeyfut/cuno/issues/1066), [#1068](https://github.com/itsakeyfut/cuno/issues/1068))

- **What I measured**: The roughly 190 ms left in the MSVC no-op was made up of preparing the tools, about 37 ms; building the steps, about 10 ms; opening the record file, about 11 ms; and, of the remaining roughly 110 ms, about 80 ms for about 4,100 file queries. On Windows, reading a file's state meant opening the file every time (19–21 µs each).
- **What I tried**: I switched to a Windows API that reads the state by name without opening the file (`GetFileInformationByName`). On Windows versions where it is not available, cuno falls back to the old way. I also ran experiments to break it with hard links, files being written, `subst`, UNC paths, OneDrive placeholders and more.
- **Result**: 191.1 → 120.8 ms with MSVC, 267.6 → 195.2 ms with clang.
- **Design I dropped**: Reading the states from directory listings: I confirmed it shows the old state of a file edited through a hard link, so I dropped it.
- **What I paid in exchange**: More `unsafe` code that calls the Windows API directly.

## Ideas I did not take

- **Write `build.ninja` and leave the rest to Ninja**: cuno could no longer be shipped as a single executable (unless Ninja were shipped along with it).
- **Loosen the no-op goal (0.5 seconds)**: Loosening it would leave cuno at about 20 times Ninja.
- **A build-record database like Ninja's**: It needs a locking mechanism between two builds running at the same time. Design 5 in Case 10 solved this without a lock.
- **Run tool detection in parallel**: The slowest one (about 36 ms) is still left every time.

## Results so far

These are the results at this point in development, against Ninja running the same commands. The percentage is cuno's time relative to Ninja's time; a minus means cuno is faster.

| Project | Compiler | Clean build | Build after changing one header | no-op |
|---|---|---|---|---|
| G1 | MSVC | +2.7% | +1.0% | 0.12 s (Ninja 0.05 s) |
| G1 | clang | +1.2% | +1.4% | 0.18 s (Ninja 0.05 s) |
| G1 | GCC | −2.5% | −9.0% | 0.16 s (Ninja 0.03 s) |
| G5 | MSVC | −0.4% | +1.4% | 0.99 s (Ninja 0.08 s) |
| G5 | clang | +3.0% | +2.0% | 1.10 s (Ninja 0.10 s) |
| G5 | GCC | +0.4% | −10.8% | 0.85 s (Ninja 0.12 s) |
| Godot | MSVC | +2.4% | +1.4% | 1.16 s (Ninja 0.11 s) |
| Godot | clang | −1.5% | +3.0% | 0.74 s (Ninja 0.13 s) |
| Godot | GCC | −0.7% | −0.3% | 1.13 s (Ninja 0.10 s) |

All three goals I set have been reached. The MSVC no-op on G1 went from 2.35 seconds to 0.12 seconds, and the no-op on G5 from 18.47 seconds to 0.99 seconds. For the G5 build after changing one source with GCC, thanks to skipping the link, cuno takes 1.09 seconds against Ninja's 17.54 seconds.

On the other hand, some things remain outside the goals. At the size of G5 or Godot, a no-op takes about 1 second against Ninja's roughly 0.1 seconds. That is because, for every step, cuno compares the state of the files it read against the record; it is the price of never being silently wrong.

## What cuno aims for

For its build engine, this is what cuno aims for.

- **When it says success, the build is correct.** I consider a build that says "succeeded" while still running old code worse than a slow build. I will not give up that promise to make things faster.
- **With the same commands, as fast as Ninja or faster.** As long as I keep my own engine, if it is slower than Ninja, using Ninja is the honest choice. I will keep measuring and checking against this bar.
- **Faster than Ninja by doing less work.** cuno knows things Ninja does not (the shape of the project and the record of every step). With them, I will find ways to cut work that Ninja cannot.
- **Fast builds for games.** I believe most people who use cuno are making games. I want building on Windows with MSVC to be the fastest of all.
- **Runs as a single executable.** You can build with cuno alone, without installing CMake or Ninja separately.
- **Decided by measurement, not guesswork.** Whether something got faster is decided by measuring under the same conditions. What I tried that did not get faster, and what I dropped, stay on record too.

## Wrapping up

In this article, I wrote about how cuno's build engine differs from Ninja, and what I tried during the development of 0.8.0 to make the engine as fast as Ninja. Some things got faster, and some I dropped because they risked being silently wrong. Both were steps toward the build cuno aims for.

For features that involve experiments, I will keep sharing what I tried and how it turned out in articles like this one. Look forward to the next one. Stay tuned!
