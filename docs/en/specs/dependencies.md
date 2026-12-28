# Dependency Management

This page defines how dependencies are written, fetched and used in a build. It also defines the scope of each kind of source, the format of `Cuno.lock`, the linking method and license warnings, recipes, features, system libraries and vendoring.

## Policy: hybrid

- **cuno-format packages** (those with a `Cuno.toml`) are built by cuno itself.
- **Existing libraries** (SDL3, FFmpeg, etc.) are built by cuno invoking the existing build system (CMake, etc.) behind the scenes, following the build method described in a recipe.
- Users never see CMake.

## Dependency sources

1. **Direct Git / URL / path**
   - Add dependencies with `cuno add --git <URL>` etc.
   - cuno fetches the hash automatically and records it in the lockfile.
2. **Recipe index**
   - A recipe index is bundled with cuno ("The index and recipes" below).
   - A dependency can be added with just `cuno add sdl3`.
   - Recipes describe how to build existing libraries.
   - `cuno vendor` copies dependencies into the repository ([Commands specification](commands.md)).
3. **Public package service** (not implemented)
   - We think a service like crates.io should be considered once there are more users.

## Versions

- **One version per library**: the entire dependency graph is resolved to one version per library. If this cannot be satisfied, it is an error showing which dependencies conflict with each other.
  - Reason: in C/C++, having multiple versions of the same library coexist causes symbol conflicts.
- **Version requirements**: same syntax as Cargo (e.g. `"3.2"` means 3.2 or later and below 4.0).
- For libraries that do not follow Semantic Versioning, the recipe declares the compatible range.
- Git dependencies are pinned by tag / commit.

## Using cuno-format packages from Git / URL / path

The only dependencies Git / URL / path can give are cuno-format packages, those with a `Cuno.toml` and a `[lib]` ([Project layout specification](project-layout.md#libraries)). Existing libraries are used through recipes ("Using existing libraries through recipes" below).

### Writing `[dependencies]`

```toml
[dependencies]
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }   # Git. One of tag / rev / branch (the default branch if none)
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # Archive (.zip / .tar.gz)
local = { path = "../local" }                                            # Local package (not locked)
geom = { git = "https://github.com/example/geom.git", version = "0.3" }  # version is a condition the fetched package's version is checked against
```

The source is exactly one of `git`, `url` and `path`. Two or more, or none, is an error (exit code 3).

`git` can take one of `tag`, `rev` (a commit) and `branch`. Two or more is an error. With none, the remote's default branch is used.

`url` takes only values that start with `https://` or `file://`. Anything else (`http://` and so on) is an error (exit code 3).

```text
error: `dependencies.<dependency>.url` in <file> is "<URL>", which is not an https:// or file:// URL
```

- Reason: the contents of an `http://` download can be swapped on the way. `file://` is for archives at hand or distributed within an organization, and is accepted as it is for Git dependencies.
- When an `https://` download redirects, it may redirect only to `https://` (never to `file://`).

A value of `git` or `url` cannot hold credentials. The value is split into the following three parts, and one with an `@` in the third (`https://user:token@host/...`, `https://token@host/...`) is an error (exit code 3).

1. The scheme (such as `https:`: a letter, then letters, digits, `+`, `-` or `.`, ending in `:`; it may be absent)
2. The `/` and `\` that follow (any number of them; git and curl send `https:///user:token@host` as credentials too)
3. What comes after, up to the first `/`, `?` or `#`

But where ssh takes a user name (a scheme containing `ssh`, such as `ssh://` and `git+ssh://`, or the `<user>@<host>:<path>` form with no scheme), a user name alone may be written (with no `:`, `%3A` or `@`: `ssh://git@host/...`, `git@host:repo.git`), since it has no place for a password.

The error does not show the value. A repository holding credentials written where `cuno add` takes the name is not shown either. This check comes before the other checks on a value (their errors show it).

```text
error: `dependencies.<dependency>.<key>` in <file> holds credentials, which cuno would show in its output and record in Cuno.lock
```

- For `git`, `help: let git supply them with a credential helper, or use an ssh:// URL and a key`; for `url`, `help: download the archive and name it with file://, or use a git dependency`.
- Reason: a source is shown by `cuno tree`, by the `Compiling` line and by the error of a failed fetch, and is recorded in the committed `Cuno.lock`. A secret would stay in CI logs and in the repository.
- A URL's query (after `?`) is not checked, and is shown and recorded as written.
  - Reason: a query is not necessarily a secret (it can name a version or a format), and refusing or masking it would break correct URLs. A signed URL with an expiry cannot be fetched again later, so it does not suit a dependency.

A fetched package's `Cuno.toml` cannot name a `file://` `url`, and its `git` must be in a remote form (`https://`, `ssh://`, `<user>@<host>:<path>`). Anything else (`file://`, `C:/repo`, `\\server\share`, `repo` and the like, which git reads as a path on this machine, and `http://` and `git://`, which do not verify the other end) is an error (exit code 3). Loosening this later keeps compatibility; tightening it would not.

```text
error: `dependencies.<dependency>` in <file> is <source>, which a fetched package may not name
```

- Reason: the dependencies of a fetched package are written by somebody else. Pointed at a shared folder, Windows would connect to it with the user's credentials. Only the root and its own path dependencies may name a source at hand or on a share.

A value of `git`, `tag`, `rev`, `branch` or `url` that is empty or starts with `-`, and a `tag`, `rev` or `branch` containing whitespace, `:`, `*`, `?`, `[`, `\`, `^`, `~` or `..`, is an error (exit code 3).

- Reason: the dependencies of a fetched package are written by somebody else. No value git would read as an option, or as a reference pattern or mapping, is passed to it.

`version` is a condition the fetched package's `[package] version` must satisfy (syntax as in "Versions" above). If it does not, it is an error (exit code 3).

A dependency with only `version` (no source) uses a library from the recipe index ("Using existing libraries through recipes" below).

The key's name must be the same as the fetched package's `[package] name`. If it differs, it is an error (exit code 3).

- Reason: `<NAME>_API`, the public header directory and the library's file name are decided by the package's own name. Allowing an alias would make them disagree with the name the dependent sees.

Keys not available yet ([the list in the Configuration files specification](manifest.md#items-not-implemented)) are an error (exit code 3). `features` and `system` may be written only on a dependency from the recipe index ("features (conditional features)" and "System libraries (Vulkan SDK, etc.)" below). A cuno-format dependency is used as its `[lib] kind` says.

- Reason: using a shared package as static would need its package body compiled again with `<NAME>_API` empty, making a library with another name (on MSVC-style toolchains, a static library and an import library have the same file name). cuno keeps to one form.

A dependency package must have a `[lib]`. If it does not, it is an error (exit code 3). A dependency's executables and tests are not built.

A relative path in `path` is resolved from the directory of the `Cuno.toml` it is written in. A `path` inside a Git or URL dependency can be used only when it points inside that fetched source; pointing outside it is an error (exit code 3).

`version` is checked for `path` dependencies too.

A dependency's `Cuno.toml` is read as follows.

- Errors are displayed and stop the command (as for the root).
- A fetched dependency's (Git, URL or the index) warnings (unknown keys and so on) are not displayed, and a misspelt key is not an error, because the user cannot fix that file. A path dependency (other than one inside a fetched dependency) is the user's file, so its warnings are shown and a misspelt key is an error, as for the root ([Configuration files specification](manifest.md#unknown-keys)).
- The dependency's `Cuno.lock` is not used. The only record of the whole graph is the root's `Cuno.lock`.
- `[[bin]]` and `[test]` are not used (neither executables nor tests are built).
- `[toolchain.version]` is checked against the compiler the root selected; if it is not satisfied, it is an error (exit code 3). It is not used to select the compiler (the root selects it).

  ```text
  error: `<dependency>` needs <compiler> <condition> ([toolchain.version] in <dependency's Cuno.toml>), but <compiler> <version> is selected
  ```

### Fetching and the cache

Fetched sources are put in `sources/` of the cuno home and shared by every project ([Distribution specification](distribution.md#cuno-home-directory)).

- Git: the repository (bare) in `sources/git/db/<URL hash>/`, and the contents of a commit in `sources/git/co/<URL hash>/<first 12 digits of the commit>/`. The URL hash is the first 16 digits of the SHA-256 of the URL as written.
- URL: the extracted contents in `sources/url/<first 16 digits of the SHA-256>/`. The SHA-256 is that of the downloaded archive (not of the extracted contents).

Reason: the directory names are kept short because large libraries have deep directories, and under a long path extraction fails on Windows' 260-character limit (OpenCV failed in #419).

A directory is named by the first digits only, so beside each, `<directory>.id` holds the full value it was made for (the URL, the commit, the SHA-256). It is compared before the directory is used; one that differs (or has no `.id`) is never used and is an error (exit code 3).

```text
error: the cache holds something other than <value> at <directory>
help: remove <directory> and build again
```

With no `.id`, the `error:` line is ``error: the cache holds something with no record of what it is at <directory>``.

- Reason: values sharing their first digits can be made. Something else is never silently used as what was recorded.

Git sources are fetched with the user's `git` command. Authentication, proxies and certificates follow git's configuration. If `git` is not found, it is an error (exit code 3) telling the user to install git.

```text
error: git is needed to fetch `<name>` from <URL>, but it was not found
```

- git is never allowed to prompt for input (`GIT_TERMINAL_PROMPT=0`). When authentication would need input, the fetch fails instead of waiting.
- Environment variables that point git at another repository (`GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` and so on) are not passed to git.
  - Reason: git sets these inside hooks and aliases. When cuno is run from one of them, fetching must not modify the user's own repository.
- Each git command is stopped after one hour, and the fetch fails.
  - Reason: the first fetch of a large repository takes longer than the limit other tools use (30 seconds). The limit is kept, though, so that cuno does not wait forever on a stalled connection.
- The Git operations (fetching, resolving a tag or branch to a commit, checking out) are kept in one place in `cuno-deps`. Whether to replace them with a Rust git library is an open question ("Open questions" below).

URL sources are fetched with cuno's `curl` ([Distribution specification](distribution.md)) and extracted. On Windows, both `.zip` and `.tar.gz` are extracted with Windows' `tar`. On Linux, `.tar.gz` is extracted with the `tar` on `PATH`, and `.zip` with the `unzip` on `PATH`. `.zip` and `.tar.gz` are handled; anything else is an error (exit code 3). Which of the two it is is decided by the end of the URL's path (the part before `?` or `#`).

```text
error: <URL> is not a .zip or .tar.gz archive
help: cuno reads .zip and .tar.gz archives
```

If the extracted contents have no `Cuno.toml` at the top level, cuno looks inside their only directory (the shape of GitHub's archives).

- On Windows, the symbolic links an archive holds are not extracted (everything else is). The archive's contents are listed before extracting, and it is extracted without the symbolic links (the names left out are handed to `tar` in a file, so that any number of them works). A symbolic link with one of the following names cannot be left out, so nothing is extracted and it is an error (exit code 3): one holding `*`, `?`, `[` or `\` (which `tar` reads as a pattern), and one holding a character outside printable ASCII (Windows' `tar` lists in the console's code page, not as the name is). A character the code page has a substitute for (`é` listed as `e`, for instance) cannot be told apart, and becomes `tar`'s extraction error. On Linux and macOS, symbolic links are extracted too.

  ```text
  error: <URL> holds the link <name>, which cuno cannot leave out on Windows
  help: cuno cannot use this archive on Windows
  ```

  - Reason: Windows' `tar` cannot create a symbolic link without the privilege to, and fails the whole extraction. A symbolic link that has nothing to do with the library (such as one inside tinygltf's `attic/`) would make the library unusable. If the library uses a symbolic link that was skipped, compiling it fails, saying the file is missing.
- `tar` is passed none of the environment variables that change its behavior (`TAR_READER_OPTIONS` and so on). `tar` refuses entries that would be written outside the target through `..` or an absolute path (its default behavior).
- Linux's `unzip` is likewise passed none of the environment variables that change its behavior (`UNZIP`, `UNZIPOPT`, `ZIPINFO`, `ZIPINFOOPT`). Before extracting, cuno lists the names inside; if any name points outside the target through `..`, an absolute path or a drive, nothing is extracted and it is an error (exit code 3).

  ```text
  error: <URL> holds <name>, which would be extracted outside its directory
  help: cuno cannot use this archive
  ```

- If the first bytes of what was fetched are not those of the kind the URL names (`PK` for zip, `1f 8b` for gzip), it is an error (exit code 3). This holds even for something `tar` could read (so that what is accepted does not differ from host to host).

  ```text
  error: <URL> is not a <kind> archive: what it serves does not start as one
  ```

- An archive holding two names that differ only in case is an error (exit code 3), because on Windows one would silently overwrite the other and the program would be a different one.

  ```text
  error: <URL> holds both <name 1> and <name 2>, which Windows cannot tell apart
  ```

- Extracted files get the time of extraction as their modification time, not the time recorded in the archive (GitHub's archives carry the commit's time, and a time in the future would mean rebuilding every time; this is the same as for Git dependencies).
- A `sha256` in `Cuno.lock` is 64 hexadecimal digits. Anything else is an error, as an unreadable `Cuno.lock`. Upper case is read as lower case (as is `commit`).

Fetched sources are never modified. Checked-out files are the bytes as committed, whatever the user's line-ending setting (`core.autocrlf`) (the repository's `.gitattributes` is still followed).

- Reason: this keeps the same commit from becoming different bytes depending on the machine, or on the settings of whoever created the cache first (which would change the data read with `#embed`).

Fetching and extraction happen in a temporary directory in the same place, which is renamed into place once done. Anything left half-done is not used.

If two cuno processes fetch the same thing at the same time, the one placed first is used. Only one cuno at a time fetches one thing (a repository, an archive, a tool such as CMake); the others wait. A cuno that has stopped does not keep the others waiting. While waiting, the following line is printed once, when the wait starts.

```text
     Waiting for <name> (<source>), which another cuno is fetching
```

If the other cuno has not let go after an hour, it is an error (exit code 3).

```text
error: another cuno has held <path>.lock for over an hour
help: stop the other cuno if it is stuck; it lets go when it ends
```

- Reason: the cuno home is not unwritable, so the fix shown is not the unwritable error's. One run of git is cut off after an hour, so a cuno that holds the lock longer than that is stuck or in the middle of a very slow fetch.

If the cache cannot be written, it is an error (exit code 3).

```text
error: cannot write <path> in the cuno home: <reason>
help: make the cuno home writable, or set CUNO_HOME to a directory that is
```

If the cuno home is on a file system that cannot lock files (an NFS mount without lock support, for example), cuno cannot keep other cuno processes out, so both fetching and recipe builds are an error (exit code 3) and nothing is done.

```text
error: cannot write <path>.lock in the cuno home: it cannot be locked here (<reason>)
help: set CUNO_HOME to a directory on a file system that can lock files
```

- Reason: going ahead without exclusion, two cuno processes running at the same time could use a broken cache as if it had succeeded.

While fetching, the following line is displayed for each dependency.

```text
    Fetching <name> (<source>)
```

When output goes to a terminal and `--quiet` is not given, progress is shown on the last line while fetching and building recipes, rewritten as it changes (like Cargo's progress line). Everything in progress is listed, cut at the terminal's width. During a build, this line becomes part of the build's progress line, and the bar and the step count follow `Building` ([Commands specification](commands.md#format)).

```text
    Building [===>                          ] 4/5004: sdl3 [build 120/340], glfw [configure]
    Fetching sdl3 4.2 MiB
```

- A fetch shows the amount downloaded (not the total).
- A recipe build shows its stage: `configure` (CMake configuring), `build <done>/<total>` (the count Ninja keeps), `install`.
- Before any other line is printed, the progress line is cleared; it is shown again after. It is cleared when everything is done.
- It is not shown when output is not a terminal (CI, a redirect) or with `--quiet`. Nothing else printed changes.
- Reason: SDL3's first build takes about two minutes, and with no line printed in that time cuno looks stuck.

### `Cuno.lock`

Placed at the package root (next to `Cuno.toml`) and committed to Git. cuno writes it; the user does not.

The format is as follows.

```toml
# This file is generated by cuno. Do not edit it by hand.
version = 1

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["fmt", "mylib"]

[[package]]
name = "fmt"
version = "1.2.0"
git = "https://github.com/example/fmt.git"
tag = "v1.2.0"
commit = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"

[[package]]
name = "mylib"
version = "1.0.0"
dependencies = ["fmt"]
url = "https://example.com/mylib-1.0.zip"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
```

- Every package, the root included, is listed in name order. `dependencies` holds the names of the dependencies that package uses directly (in name order), and is left out when there are none.
- Git: `git`, `tag`, `rev` or `branch` if written, and the resolved `commit`. URL: `url` and the `sha256` of the fetched archive. Path: `path` alone (a path relative to the root, separated by `/`), with no hash or commit recorded (the build follows the path's contents as sources).
- A path dependency that points inside a fetched source records that source's `git`, `tag`, `rev`, `branch` and `commit` (for a URL, `url` and `sha256`), and `path`, its path relative to that source. For a URL, `path` is relative to the top of what was extracted, and includes the top-level directory GitHub's archives have.
  - Reason: fetched sources are in the cuno home, and a path relative to the root differs from machine to machine. The committed `Cuno.lock` should not differ from person to person.
- Not recorded: the compiler, the runtime, the profile, the build settings.
  - Reason: a lock pins sources. Keeping a separate lock per build configuration makes both merging and updating hard.

A recipe dependency records `version`, the fetched source's `sha256`, and `index`, the index its recipe came from. Its value is `"cuno"`, naming cuno's recipe index, and is the same when a local index set by `[index] path` is used.

- Reason: which index a recipe came from is a machine's setting; recorded, it would rewrite `Cuno.lock` on each machine and fail `--locked`. The source is fixed by `sha256`. The index's version is cuno's and is not recorded ("The index and recipes" below).

A dependency on an installed library (`system = true`) records `version`, the version found, and `system = true` ("System libraries (Vulkan SDK, etc.)" below). Features are not recorded ("features (conditional features)" below).

A base from Git ([Configuration files specification](manifest.md#shared-base-base)) is recorded in a `[base]` table: `git`, whichever of `tag`, `rev` and `branch` was written, and the `commit` used. Rewriting `Cuno.lock` while resolving the graph keeps this record.

A `Cuno.lock` recording a base is written as `version = 4`, one holding a system library as `version = 3`, one holding a recipe dependency as `version = 2`, and one holding none of these stays `version = 1`.

- Reason: a project that uses no recipe can still be read by an older cuno.

Adding a key raises `version`. An unknown key is an error, not discarded.

If `version` is newer than the ones cuno knows, it is an error (exit code 3). The user is not told to delete it.

```text
error: Cuno.lock was written by a newer cuno (version <version> of the format)
help: update cuno with cuno self update
```

- Reason: if an older cuno silently dropped new keys and wrote the file again, it would report success with the record lost.

A package with no dependencies gets no `Cuno.lock` (if one exists, it is rewritten to hold only the root).

- Reason: existing projects that use no dependencies should not gain a file.

An unreadable `Cuno.lock` (not readable as TOML, an unknown `version`, or a `commit` that is not 40 hexadecimal digits) is an error (exit code 3). `help: remove Cuno.lock to have it written again`.

### When sources are fetched and what is used

The build commands (`build`, `run`, `check`, `test`), `lint`, `fetch` and `tree` decide dependencies as follows.

- If a dependency as written in `Cuno.toml` (`git`, `url` and `path`, and `tag`, `rev` and `branch`, compared as the strings written; `version` is not compared, and is checked every time) is the same as recorded in `Cuno.lock`, what is recorded (`commit`, `sha256`) is used. A tag or branch that has moved is not followed.
- A dependency with no record, or written differently, is fetched, resolved and written to `Cuno.lock`. A dependency removed from `Cuno.toml` is removed from `Cuno.lock`.
- It is also rewritten when the `[package] version` of the root or of a `path` dependency changes.
- When it is rewritten, the first line below (for a removed one, the second) is displayed for each package that changed, before the build's output (`Compiling`).

  ```text
       Locking <name> v<version>
      Removing <name> v<version>
  ```

- All of these are status lines, and are not shown with `-q`.

`--locked` (build commands, `lint`, `fetch`, `tree`): if `Cuno.lock` would need rewriting, it is an error (exit code 3). For CI. A dependency with no record is an error before it is fetched.

```text
error: Cuno.lock needs to be updated (<reason>), but --locked was given
help: run the command without --locked to update it
```

`<reason>` names the packages added, changed or removed (`` `fmt` changed `` and so on).

`Cuno.lock` is compared by its contents (the packages and their records), not by its text. When the contents are the same, as with different line endings, it is not rewritten, and `--locked` does not fail.

`--offline` (the same commands): the network is not used. If something not in the cache is needed, it is an error (exit code 3). A tag or branch with no record is resolved to its value when the repository in the cache was last fetched.

```text
error: `<name>` (<source>) is not in the cache, and the network may not be used
help: build without --offline to fetch it
```

Dependencies are resolved and fetched after the command's own arguments are checked. A mistake in the arguments is reported before anything is fetched.

`cuno doctor` does not fetch. It uses only what is in the cache and in `Cuno.lock`, and says so if something is missing.

A fetch failure (network, an error from `git`) is an error (exit code 3) naming the dependency and its source. `git`'s output is shown as it is, like the output of other tools.

```text
error: could not fetch `<name>` from <URL>: `<git command>` failed
```

git's output is shown on the lines that follow. If a tag, rev or branch written for the repository does not exist, the error is as follows (`rev` and `branch` take the same form, naming their key).

```text
error: <URL> has no tag `<tag>` for `<name>`
```

A path dependency of a fetched package that points outside the fetched source is an error (exit code 3).

```text
error: `dependencies.<dependency>` in <file> points at <path>, outside what was fetched from <URL>
```

Errors in how a dependency is written or in the graph (no source or two or more, a name mismatch, an unsatisfied `version`, no `[lib]`, no `Cuno.toml` in the fetched source, an unsupported archive) all have exit code 3, and name the dependency and the `Cuno.toml` it is written in, with the line. The wording for a `path` dependency is as follows (`<dependency>` is the key in `[dependencies]`, `<file>` the `Cuno.toml` it is written in).

```text
error: `dependencies.<dependency>` in <file> points at <path>, which has no Cuno.toml
```

```text
error: `dependencies.<dependency>` in <file> points at <path>, whose package is `<name>`
help: name it `<name>` in [dependencies]
```

```text
error: `dependencies.<dependency>` in <file> points at <path>, which has no [lib]
```

```text
error: `dependencies.<dependency>` in <file> needs <condition>, but `<dependency>` is <version>
```

Anything that does not match the record is an error (exit code 3), and `Cuno.lock` is not rewritten.

- URL: the SHA-256 of the fetched archive differs from `sha256`.

  ```text
  error: <url> no longer matches Cuno.lock (sha256 <recorded> expected, <fetched> found)
  help: run cuno update <name> if the change is expected
  ```

- Git: the recorded `commit` cannot be fetched (it is gone from the remote). The `help:` is the same as for a URL.

  ```text
  error: commit <commit> of <url> is not in the repository any more
  ```

Reason: silently using something other than what is recorded would report success with code different from the recorded version.

### Resolution

The dependencies of dependencies are also read, each from its own `Cuno.toml`, to build the whole dependency graph. In a workspace, the dependencies of every member are resolved as one graph, with a single `Cuno.lock` at the root ([Configuration files specification](manifest.md#what-is-shared)).

One version per library ("Versions" above): dependencies with the same name in the graph must have the same source (for a URL, the string as written; for a path, what the file system treats as the same place) and the same resolution (`commit`, `sha256`). If they differ, it is an error (exit code 3) showing both, each with the package that requires it.

```text
error: two different `fmt` are needed: app needs <source 1>, mylib needs <source 2>
```

For Git, besides the URL, `tag`, `rev` and `branch` must also be the same as written (writing `tag` in one place and `rev` in another is an error, even if both point at the same commit). This is compared before fetching, and each dependency is fetched once.

- Reason: `Cuno.lock` records one way of writing per name. If different ways were allowed, the side that does not match the record would be fetched again every time, and `--locked` would always fail.

A dependency with the same name as the root is an error (exit code 3), whatever its source.

```text
error: `dependencies.<dependency>` in <file> names the package being built
```

A `path` that points at the root's directory is likewise an error (exit code 3).

```text
error: `dependencies.<dependency>` in <file> points at <path>, the package being built
```

Two packages whose names become the same when lowercased with `-` replaced by `_` (`my-lib` and `my_lib`) cannot be in the graph together, also when one is a dependency of the other. It is an error (exit code 3).

```text
error: `dependencies.<dependency>` in <file> cannot be in one build with `<name>`: their names differ only in case or in `-` and `_`
```

- Reason: their `<NAME>_API`, namespaces and Windows directory names would collide.

A cycle is an error (exit code 3) showing the cycle.

### Building together with dependencies

Dependency packages are built in the same build as the root, inside the root's output directory (objects in `obj/<dependency name>/`, libraries as in [Project layout specification](project-layout.md#libraries)), dependencies of dependencies first.

The following settings are used to compile a dependency.

- From the dependency's own `Cuno.toml`: `c-std` and `cxx-std` of `[package]`; `defines`, `include-dirs`, `warnings`, `warnings-as-errors`, `flags`, `links`, `lib-dirs` and `link-flags` of `[build]`, `[platform.<OS>.build]` (the OS being the root's target) and `[build.<compiler>]` (the compiler the root selected); `[lib]`.
- From the root: the compiler, the profile (`opt-level`, `debug-info`, `debug-assertions`, `lto`), `runtime`, `exceptions`, `rtti` and `linker`.
  - Reason: all but `linker` decide binary compatibility. If they differed between dependencies, the result would either fail to link or silently misbehave (#419).
  - Reason: `linker`, because a dependency's `shared` library is linked as part of the root's program too. A dependency's own `linker` is not used, without a warning (it decides no compatibility, so it is not among the values warned about below).
- The root's `defines`, `include-dirs`, `flags` and so on are not passed to dependencies. Definitions to share with dependencies go in a workspace profile (`[workspace.profile.<name>.build]`). When a dependency is a member of the same workspace as the root, that table is one of the dependency's layers too, so it also applies to the dependency's build ([Configuration files specification](manifest.md#inherited-settings)). It does not apply to dependencies outside the workspace.
- If a dependency sets `runtime`, `exceptions` or `rtti`, in any of the layers used, to a value different from the root's, a warning says it was ignored. What is compared is, for the dependency and for the root each, the value decided by the layers outside the profile (`[build]`, and `[platform.<OS>.build]` for the root's target), or the default where the root does not set one. A value the root changes in `[profile.<name>.build]` is not compared against.

  ```text
  warning: <dependency> sets `<key> = <dependency's value>`, which the build of <root> overrides with <root's value>
  ```

- A dependency's `[profile.*]` (including `[profile.<name>.build]`) is not used; if it has one, the following warning is shown.

  ```text
  warning: <dependency> has [profile.<name>], which a dependency's build does not use
  ```

A dependent is compiled as follows.

- The public header directories of its dependencies (dependencies of dependencies included) are added to the include path, after `src/` and its own public headers, and before the bundled headers. A dependency's `src/` is not added.
  - The public header directories of a library from the recipe index (built from its recipe or installed) are added as system headers ([Build specification](build.md#settings-and-flags)). The user's warning settings, `warnings-as-errors` and clang-tidy's findings do not reach the headers in them. A cuno-format dependency (`path`, `git`, `url`) stays on the ordinary include path.
  - Reason: they are the headers of an author not writing for cuno, and the user cannot fix them. This matches how the Windows SDK's and the standard library's headers are treated as system headers.
  - In a package whose `exceptions` or `rtti` is `false`, however, they are added to the ordinary include path.
    - Reason: inside system headers, MSVC, clang and clang-cl do not stop code using exceptions or RTTI (clang by its own rule, which no flag restores). The build would pass and the program fail when run, breaking the guarantee that `exceptions = false` and `rtti = false` stop the build ([Build specification](build.md#settings-and-flags)).
  - Warnings from a macro of those headers expanded in the user's code, and those a header's own `#pragma` asks for, are treated differently by each compiler.
- `<NAME>_API` is defined for each dependency (dependencies of dependencies included): `__declspec(dllimport)` for a shared dependency, empty for a static or header-only one. It is not defined for a library from the recipe index.
  - Reason: its headers do not use cuno's `<NAME>_API` convention, and defining it would clash with the same name in the user's program.

A dependent is linked as follows.

- A static dependency's library file, and a shared dependency's import library, are passed by path (not through `links`). The dependent comes first and the dependencies it uses after it (GCC's `ld` looks for unresolved symbols in what comes later).
- A dependency's `links` and `lib-dirs` are passed too (the system libraries a static library uses).
- When a dependency's library that holds C++ (static or shared, dependencies of dependencies included) is linked, the link uses the C++ driver, even for a C-only package. On GCC and on Linux and macOS clang the driver becomes `g++` or `clang++`, and the `runtime` row is the C++ one too ([Build specification](build.md#linking)).
  - On Windows, with MSVC, clang-cl and clang, the objects themselves name the runtime they need, so the driver does not change.
- When the same static dependency is used both by a shared dependency and by what depends on that shared dependency, the library is taken into both the DLL and the executable, and its state, such as global variables, exists twice. To have one, make that library shared.
- These files are made by steps of the same build, so when they change the dependent is linked again (not through a path that goes untracked, as in #430).

When compiling or linking a dependency fails, the error names the dependency, as in ``could not compile `<dependency>` ``.

A shared dependency's DLL is placed in the same profile directory of the output directory as the root's, so it sits next to the executable. When `cuno test` runs a test executable, on Windows it adds this directory to the front of `PATH` (test executables are in another directory). On Linux it adds nothing: the `.so` is in the same directory, and test executables look there through their rpath ([Build specification](build.md#linking)).

`compile_commands.json`, `cuno lint` and `cuno doctor` use the same dependency include paths and definitions as the build. Dependency sources are not acted on by `cuno fmt` / `cuno lint` (they are not the package's code).

## Linking

The default is **static linking**. It can be changed per dependency with `link`.

```toml
[dependencies]
ffmpeg = { version = "7.1", link = "dynamic" }   # Linking method (static / dynamic)
```

| Value | Meaning |
|---|---|
| `static` | Static linking. Embeds the dependency in the executable. Default |
| `dynamic` | Dynamic linking. Loads the dependency at run time as a DLL / shared library |

**Licenses**: cuno displays dependency licenses. When distributing with static linking could be a problem, as with LGPL (FFmpeg, etc.), cuno warns.

- A license is an SPDX expression, written as `[package] license` for a cuno-format package and as `license` in a recipe. When none is written, nothing is shown or warned about.
- It is shown at the end of each line of `cuno tree` ([Commands specification](commands.md#cuno-tree)).

The build commands (`build`, `run`, `check`, `test`, `lint`) warn, for each dependency they build, in these cases. The build is not stopped.

- An LGPL dependency (an identifier starting with `LGPL-`) linked statically (a static recipe, or a cuno-format package with `kind = "static"`).

  ```text
  warning: `<name>` is under <license> and is linked statically; distributing the program carries obligations under that license
  help: check what <license> asks of a program that links it statically
  ```

- A GPL or AGPL dependency (an identifier starting with `GPL-` or `AGPL-`), however it is linked.

  ```text
  warning: `<name>` is under <license>, which extends to a program distributed with it
  help: check what <license> asks of a program that links it
  ```

- No warning when the expression offers another license through `OR` (when one of its choices meets neither case above). When every choice meets one, an `OR` warns too (`LGPL-2.1-only OR GPL-3.0-only` linked statically, say): the GPL warning only when every choice is GPL, the LGPL one otherwise.
- An identifier with an exception through `WITH` (`GPL-2.0-or-later WITH GCC-exception-3.1` and the like), and a deprecated SPDX identifier naming its exception (`GPL-2.0-with-autoconf-exception`, `GPL-2.0-with-bison-exception`, `GPL-2.0-with-classpath-exception`, `GPL-2.0-with-font-exception`, `GPL-2.0-with-GCC-exception`, `GPL-3.0-with-autoconf-exception`, `GPL-3.0-with-GCC-exception`), meets neither.
- Identifiers and operators are compared without regard to case.
- What cannot be read as an SPDX expression (a character no identifier may hold, unbalanced parentheses, nesting deeper than 64) is warned about as such.

  ```text
  warning: cannot read the license of `<name>` (<license>) as an SPDX expression
  help: check what it asks of a program yourself
  ```

  - Reason: a GPL miswritten is not passed over in silence.

Reason: an LGPL library linked statically has to be distributed so that the user can replace it, and the GPL extends to the whole program. Either way the build succeeds, and the problem first shows when the program is distributed. Warning about dependencies with no license written would warn about every package of one's own.

## Using existing libraries through recipes

### Writing dependencies

`Cuno.toml` holds only the name and the version requirement (and features). The source's URL and how to build it are not written there.

```toml
[dependencies]
sdl3 = "3.4"
```

The source and how to build it come from the index's recipe, and the version chosen and the source's checksum are recorded in `Cuno.lock`.

### The index and recipes

The index lives in cuno's own repository under `crates/cuno-deps/index/` (inside the crate that embeds it, since every crate is published to crates.io). Users do not touch it. We think it should be split into a Git repository of its own once there are more users. `Cuno.lock` does not record where the index is, so splitting it does not change what is recorded.

cuno bundles the index in its executable (embedded when cuno is built) and fetches nothing. The index's version is cuno's, and is not written to `Cuno.lock`. New libraries arrive with a cuno update. New versions of an `[upstream]` recipe arrive from upstream's tags (below).

- Reason: reading the index needs no network, and the content passes the same release verification as cuno itself. The source is fixed by `sha256` (for an `[upstream]` version, by what `Cuno.lock` records), and when how a recipe builds changes with cuno's version, the build's key ("Building" below) changes, so an old build is not reused.
- `[index] path` makes cuno read a local directory in place of the bundled index.

One file per library (`<first two characters of the name>/<name>.toml`). How to build is written once, and how to find versions is written one of two ways.

- **Found from tags** (`[upstream]`): the upstream Git repository, the form of its release tags, and the pattern of the archive's URL. The recipe lists no versions; every version among the upstream tags can be used.

  ```toml
  [upstream]
  git = "https://github.com/glfw/glfw"      # the repository whose tags are listed
  tag-pattern = "{version}"                 # the form of a release tag ("v{version}", "release-{version}" and so on)
  url-pattern = "https://github.com/glfw/glfw/releases/download/{tag}/glfw-{tag}.zip"
  verified = "3.5.1"                        # the version the bundling conditions (below) were checked with
  verified-sha256 = "ea79bc5feffc254c87291980c2d0bce9acebb68c4983b79f961dcd2cb8a611a0"
  ```

  - The tags are listed with `git ls-remote --tags <git>`. Only tags whose `{version}` part of `tag-pattern` reads as a version are used, and one with only two parts, such as `3.4`, is read as `3.4.0`. A pre-release version (`3.5.0-rc1` and so on) is not chosen unless specified with `@` or a requirement. A `git` that is empty or starts with `-` is an error when the recipe is read (exit code 3).
  - `{tag}` in `url-pattern` is filled with the chosen version's tag, exactly as upstream wrote it (choosing `3.4.0` gives the tag `3.4`). `{version}` is filled with the version.
  - Reason: a new upstream release can be used without changing the index. Git tags can be listed for repositories outside GitHub too, with no rate limit.
  - A recipe that writes `verified` writes that version's archive's SHA-256 in `verified-sha256` (only one of the two is an error when the recipe is read, exit code 3). When that version is fetched, it is checked against this value even with nothing recorded in `Cuno.lock` (if it differs, it is the same error as for a `[[version]]` version). If `Cuno.lock` records that version with a different SHA-256, it is an error too (exit code 3).

    ```text
    error: `<name>` v<version> is recorded in Cuno.lock with sha256 <recorded>, but cuno verified it as <recipe's value>
    help: run cuno update <name> to fetch it again
    ```

    - Reason: other versions record what the first fetch gives as it is, so an upstream archive that has been replaced goes unnoticed. At least the verified version finds a replacement both on its first fetch and after it has been recorded.
- **Versions listed** (`[[version]]`): the upstream archive's URL and SHA-256 for each version. Used for libraries that do not tag releases (stb and so on). Where a version needs different settings, that version overrides them.
  - For a library with no version numbers, the URL is the archive of the commit taken, and the version is written `0.0.<yyyymmdd>` from that commit's date (the date of its commit time, in UTC) (`0.0.20261119` for a commit of 2026-11-19).
    - Reason: a `0.0.x` requirement means that version only (as in Cargo), so a library with no compatibility promise does not change to another commit without the user knowing. Being a date, which version is newer can be read.

A recipe writes either `[upstream]` or `[[version]]`, not both (both is an error when the recipe is read, exit code 3).

The source is the upstream archive. cuno does not host sources (a public package service that would is not implemented). A fetched source's SHA-256 is checked; if it differs, it is an error (exit code 3) and nothing is built. For a version of an `[upstream]` recipe, the SHA-256 from the first fetch is recorded in `Cuno.lock` and later fetches are checked against it (as for a `url` dependency).

`[index] path` in the user's `config.toml` makes a local directory the index (for writing and checking recipes).

The version is the newest of the library's versions (for `[upstream]`, the versions among the upstream tags; for `[[version]]`, the listed ones) that meets every requirement on that library in the dependency graph. If the version `Cuno.lock` records meets them all, that one is used. If no version meets them all, it is an error (exit code 3) that names the dependencies with the requirements.

For an `[upstream]` recipe, the upstream tags are listed only when a version has to be chosen and when a recorded version's source is fetched again (`cuno add`, when `Cuno.lock` has no record that meets the requirements, `cuno update`, when there is no fetched source). When the record meets the requirements and its source has been fetched, upstream is not asked. Fetching again looks up the tags because upstream's way of writing the tag (`3.4`) cannot be derived from the version (`3.4.0`). When a version has to be chosen under `--offline`, it is an error (exit code 3).

```text
error: `<name>` needs a version chosen from upstream, which --offline does not allow
help: build once without --offline, or run cuno fetch
```

When the tags cannot be listed (network, no such repository), it is an error (exit code 3) with git's output.

```text
error: cannot list the releases of `<name>` at <git>: <git's output>
```

```text
error: `<name>` is needed as <condition> by <dependency>, as <condition> by <dependency>, and no version in the recipe index meets them all
help: change one of these requirements
```

A recipe may write its library's license as an SPDX expression in `license` ("Linking" above).

A recipe bundled with cuno meets the following. Which libraries are added, and when, is in [roadmap](../roadmap.md#recipe-candidates).

- On Windows and Linux, with every compiler cuno handles on that OS (on Windows: MSVC, Clang, clang-cl, GCC; on Linux: GCC, Clang), `cuno add <name>` → `cuno run` succeeds. It is not checked on macOS. The pull request that adds a recipe checks this by hand for each combination of OS and compiler, and puts one usage example in `examples/`. An `[upstream]` recipe writes the version checked in `verified`, and its archive's SHA-256 in `verified-sha256`. Newer versions can be used too, but they are not checked, and no warning is given.
  - The version checked is upstream's newest release (pre-releases excluded) when the recipe is added (or checked again). `cuno add <name>@=<version>` → `cuno run` is run for each combination of OS and compiler, and `verified-sha256` is the value computed from that version's archive, fetched from `url-pattern`. `verified` records the version cuno checked, whether or not users use that version. It is not rewritten when upstream releases a new version, only when the recipe is checked again.
  - Reason: every compiler is treated the same ([design principle 5](../concept.md#5-treat-all-major-compilers-equally)). A build from the real sources takes time and depends on the network, so it is not run in CI. When a recipe breaks later, or a version that was not checked fails to build, it shows up as a readable error on the user's machine. macOS is not checked. Keeping every platform equally supported is more than one maintainer can sustain, so support is strengthened mainly on Windows and Linux, and checks are kept to what runs locally and fast (macOS needs a run on CI). If a recipe is broken on macOS, that likewise shows up as a readable error.
- Libraries under permissive licenses (MIT, BSD, Zlib, Apache-2.0, BSL-1.0 and so on) come first. An LGPL or GPL library is bundled, with the warnings of "Linking" above, only when the reason for adding it is written in an issue.

A recipe's `name` is its file's name, its `links` (the libraries to link) names at least one (except for a header-only one; see below), and it writes no version twice. Its `options` (CMake settings) may not include one starting with `CMAKE_` or `CUNO_` (in any case), except `CMAKE_POLICY_VERSION_MINIMUM`. A recipe that breaks these is an error (exit code 3).

- Reason: a `CMAKE_` setting can change the compiler, flags, configuration or install prefix, and overriding what cuno passes ("Building" below) would build with settings other than the package's without anyone seeing it. `CMAKE_POLICY_VERSION_MINIMUM` is needed to build a library that asks for an old CMake with CMake 4. Two entries for one version could have one chosen on one build and the other on the next.

When a library's name differs by OS, write `links` in `[platform.<OS>]` (`windows` / `linux` / `macos`). On that OS, the table's `links` are linked in place of the top-level `links`.

```toml
name = "glfw"
kind = "shared"
build-system = "cmake"
links = ["glfw"]

[platform.windows]
links = ["glfw3dll"]
```

- `[platform.<OS>]` may hold only `links`, which may not be empty. Another OS name is an error when the recipe is read (exit code 3).
- Reason: a CMake build may produce libraries named differently on each OS (GLFW names its shared library's import library `glfw3dll` on Windows and `glfw` on Linux and macOS). The OS names are those of `Cuno.toml`'s `[platform.<OS>.build]` for the targets cuno can build for (`windows`, `linux`, `macos`). Which table applies, `[system.<OS>]` included, is decided by the root's target OS, as for `Cuno.toml`'s `[platform.<OS>.build]`.
- `[platform.<OS>]` is for a library built from the recipe, and for a header-only library (the system libraries that OS needs; see header-only libraries below). It does not apply to an installed library (`system = true`), whose `links` for each OS are written in `[system.<OS>]` (see "System libraries" below).

A header-only library is written with `kind = "header-only"` and `include`, the header directory inside the archive (for example `include = "src"`). Nothing is built. The only things linked are that OS's system libraries written in `links` of `[platform.<OS>]` (the linker finds them where it always looks). The directory at `include` in the extracted archive is passed to the dependent's compiles as system headers, as with the libraries of other recipes (and is written to `compile_commands.json` too).

```toml
name = "entt"
kind = "header-only"
include = "src"
license = "MIT"

[[version]]
version = "3.15.0"
url = "https://github.com/skypjack/EnTT/archive/refs/tags/v3.15.0.tar.gz"
sha256 = "..."
```

- A header-only recipe may not write `build-system`, `links`, `options`, `features` or `[system]`. It may write `[platform.<OS>]` (stb uses `pow`, so it links `m` on Linux; a C++ project gets it through the standard library, but a C project does not). `include` is a relative path inside the archive (one that is empty, absolute or contains `..` may not be written), and `.` names the archive's top (for a library such as stb, whose headers are there). Otherwise it is an error when the recipe is read (exit code 3). A recipe that is not header-only may not write `include`.
- If the extracted archive has no directory at `include`, it is an error (exit code 3).
- CMake and Ninja are not fetched. No build key and no build directory in cuno home are made either.
- `cuno tree`'s display and the license warnings are the same as for a header-only cuno-format package (it does not count as linked statically, so LGPL is not warned about, while GPL and AGPL are; "Linking" above).
- Reason: a header-only library has nothing to build. Since CMake is not used, libraries without a CMake build (stb and the like) can be written too. In exchange, a library that generates headers when it is installed cannot be written (that would end in a compile error for a header that is not found).

A library with no build system upstream (Dear ImGui, tinygltf and the like) is written with `build-system = "sources"` and `sources`, the list of sources inside the archive. cuno builds those sources into a static library with its own compiler.

```toml
name = "imgui"
kind = "static"
build-system = "sources"
sources = ["imgui.cpp", "imgui_draw.cpp", "imgui_tables.cpp", "imgui_widgets.cpp", "imgui_demo.cpp"]
include = "."
license = "MIT"

[features.glfw]
sources = ["backends/imgui_impl_glfw.cpp"]
include = "backends"
dependencies = { glfw = "3" }
```

- Like a static cuno-format dependency, it is built in the same build as the root, inside the root's output directory ("Building together with dependencies" above). The compiler, the profile, `runtime`, `exceptions` and `rtti` are the root's. The standards are each language's default ([Configuration files specification](manifest.md#package)), and the warnings are `warnings = "default"`. CMake and Ninja are not fetched, and no build key in cuno home is made either.
  - Reason: with a few sources compiled by cuno itself, the library cannot end up built with settings different from the package's. Deciding whether to rebuild can use the same check as for cuno-format dependencies too.
- `include` is the directory passed to dependents as public headers (written as in a header-only recipe; it is passed as system headers, as with other recipes). It is also passed to the library's own compiles.
- `sources` are relative paths inside the archive (one that is empty, absolute or contains `..` may not be written) of sources whose extension is a C or C++ one ([Project layout specification](project-layout.md#target-files)). They are separated by `/`, and `\` may not be written. The list may not be empty. Two that differ only in case (one file on Windows) may not be written either. Otherwise it is an error when the recipe is read (exit code 3). If it lists a file that is not in the extracted archive, it is an error (exit code 3).
- As in a header-only recipe, `links` may name that OS's system libraries only in `[platform.<OS>]` (cuno links the library itself). `kind` may only be `static`. `options` and `[system]` may not be written. Otherwise it is an error when the recipe is read (exit code 3).
- `defines` are preprocessor definitions passed only to the library's own compiles (written as `[build] defines` in `Cuno.toml`: `NAME` or `NAME=value`). They are not passed to dependents. The following are errors when the recipe is read (exit code 3): one whose `NAME` is not a C identifier, one whose value holds a control character such as a newline (a compiler silently cuts the value at the line's end), the library's own `<NAME>_API` (cuno defines it afterwards and overrides it), and one name written with different values (a compiler silently takes the later). A recipe that is not `build-system = "sources"` may not write it.
  - Reason: tinygltf has its functions that read files only when compiled with `TINYGLTF3_ENABLE_FS` defined. The header's declarations do not depend on the definition, so dependents need not be given it.
- `[features.<name>]` writes, instead of CMake settings, the `sources`, `include` (one) and `dependencies` that feature adds. `dependencies` are dependencies on other recipes, each a name and a version requirement (the version-only form of `[dependencies]` in `Cuno.toml`, or `{ version = "1", system = true }` to use the installed one, for a library such as Vulkan that can only be used installed). Two features writing different requirements for the same library is an error when the recipe is read (exit code 3). The dependencies of enabled features are, as the library's dependencies, resolved, built and recorded in `Cuno.lock` like any other dependency. Their headers are passed to the library's own compiles. A dependent that itself uses such a dependency's headers (such as `<GLFW/glfw3.h>`, which a backend's header reads) writes that dependency in its own `[dependencies]` too (as with any other dependency of a dependency).
  - Reason: something like a backend, where using it or not changes both the sources and the other libraries needed, can be chosen within one recipe. Dependencies can be written only inside a feature because the recipe that uses them now uses them inside a feature.

The errors are as follows (all exit code 3).

| Case | Message |
|---|---|
| No recipe | ``error: the recipe index has no recipe for `<name>` `` |
| No version meeting the requirement | ``error: the recipe index has no version of `<name>` matching <condition>`` |
| The source's SHA-256 differs | ``error: the source of `<name>` v<version> from <URL> does not match the recipe's sha256`` |
| The `include` directory of a header-only recipe or a `build-system = "sources"` one (a feature's included) is not in the extracted archive | ``error: the source of `<name>` v<version> has no directory <include>, which its recipe names as include`` |
| A file in the `sources` of a `build-system = "sources"` recipe is not in the extracted archive | ``error: the source of `<name>` v<version> has no file <path>, which its recipe lists in sources`` |

Recipes need no Lua: SDL3 was shown to be written with CMake settings alone. If something a recipe cannot express turns up, the Lua escape hatch (#489) is designed then.

### Building

The build system is CMake. cuno pins the versions of CMake and Ninja, and fetches their official archives the first time they are needed (checking SHA-256) into cuno home. Installed ones are not used. The archives differ by OS; on Linux, CMake's `linux-x86_64.tar.gz` and Ninja's `ninja-linux.zip` are used, and on macOS, CMake's `macos-universal.tar.gz` and Ninja's `ninja-mac.zip`.

- Only the commands that build (`build`, `check`, `run`, `test`, `lint`) and `cuno fetch` fetch them. A command that only reads the graph, such as `cuno tree`, does not.
- Reason: with a different CMake on each machine, the same recipe could give different results. Users need not install CMake either ([concept](../concept.md)).

The library is built with the same compiler (kind and version) and the same runtime (on Windows, `/MD`, `/MT` and so on) as the package. On Windows, clang and clang-cl are given the same target as cuno's compiles (`x86_64-pc-windows-msvc`), and with GCC, GCC's own runtime is linked statically (`-static`), as cuno's links do.

- Reason: by GCC's default a C++ DLL depends on `libstdc++-6.dll` and others, which are not beside the executable, so the build succeeds and the program then loads another version and breaks, or does not start ([Build specification](build.md#settings-and-flags)).

With GCC on Windows (MinGW), a `shared` recipe's library is linked under cuno's import library name (`lib<name>.dll.a`). If the install did not write a file of that name, the first file in `lib` in the order GNU `ld` searches for `-l<name>` (`<name>.dll.a`, `lib<name>.a`, `<name>.lib`, `lib<name>.lib`, `lib<name>.dll`, `<name>.dll`) is copied as `lib<name>.dll.a`. If there is none, it is an error (`CMake installed no ..., which the recipe's links names`).

- Reason: a library chooses its import library's name, and under MinGW the names are not uniform (GLFW's is `libglfw3dll.a`). What is linked is what `ld` itself would choose, and the rest of the plan (the copy into the project and the up-to-date check) stays as it is, with one fixed name.
- A `lib<name>.a` that is a static archive is copied and linked all the same, as `ld` does (`ld` takes it for `-l<name>` too).

On Linux, neither the target nor `-static` is given (as with cuno's links, glibc is not linked statically; [Build specification](build.md#settings-and-flags)). On Linux too, as in cuno's builds, static libraries are made of position-independent code (`-fPIC`), and with `runtime = "static"` the C++ and GCC runtimes are taken in (`-static-libgcc -static-libstdc++`). The compiler used is the C++ driver of the same version as the one cuno selected (`clang++-18` for `clang-18`).

- Reason: if any of these differed, the recipe's library could not be linked into a shared-library package, or something built with a runtime or compiler other than the one cuno selected would be used and reported as a success.

On macOS, as on Linux, no target is given and static libraries are made position-independent. CMake is given the same SDK (`CMAKE_OSX_SYSROOT`) and arm64 (`CMAKE_OSX_ARCHITECTURES`) as cuno's builds. The minimum macOS version the result runs on is left to the compiler's default, as in cuno's builds ([Toolchain specification](toolchain.md#macos)). `runtime = "static"` is an error on macOS, as in cuno's builds. A `shared` recipe's `.dylib` keeps CMake's default `@rpath/` install name and is placed beside the executables.

- Reason: if the SDK and CPU were left to CMake's guess, something built for an SDK or CPU other than cuno's builds could be used and reported as a success.

If the root package's profile has `sanitize` ([Build specification](build.md#sanitizers)), the recipe's libraries are also built with the same sanitizers. The flags are given to the recipe's own targets through a CMake file that cuno writes and the recipe's project reads with `CMAKE_PROJECT_INCLUDE`, with `add_compile_options` (C and C++ only) and `add_link_options`. The link is given the sanitizer flag when CMake links through a driver (clang, GCC); with clang-cl, CMake links directly with lld-link, so the AddressSanitizer libraries and the runtime thunk are given by name (MSVC's `link.exe` finds them from the objects). The sanitizers are part of the build key, and builds with and without sanitizers are kept separately.

- Reason (giving them through a file): given through `CMAKE_C_FLAGS` and the like, CMake's configure-time checks (`try_compile`, `try_run`) are built with the sanitizers too, and their results change: on Windows clang the runtime's DLL is not found, and on Linux leak detection fails them (success is reported and the library is configured differently). A recipe that sets `CMAKE_C_FLAGS` in its own `CMakeLists.txt` would also drop the sanitizers.
- On Linux clang, a shared recipe library whose link refuses undefined symbols (`-Wl,--no-undefined`, `-z defs`) may fail to link with sanitizers, as clang does not link the sanitizer runtime into a shared library (#945).

- Reason: a library without sanitizers does not report errors in its own code. With MSVC, C++ code built with AddressSanitizer and code built without it cannot be linked together, because their standard library annotations (`annotate_string` and the like) do not match (`LNK2038`).

CMake (the configure, build and install) is not given the user's environment variables that could change what it builds (names are compared without regard to case).

- Those starting with `CMAKE_`, those ending in `_ROOT` or `_DIR` (`<package>_ROOT` and `<package>_DIR`, which `find_package` searches), and those starting with `PKG_CONFIG`.
- Those starting with `ASM` (the assembler and its flags, including those of each dialect, such as `ASM_MASM`, `ASM_MASMFLAGS` and `ASM_NASM`).
- Compilers and flags: `CC`, `CXX`, `CFLAGS`, `CXXFLAGS`, `CPPFLAGS`, `LDFLAGS`, `RC`, `RCFLAGS`, and for other languages `OBJC`, `OBJCFLAGS`, `OBJCXX`, `OBJCXXFLAGS`, `CUDACXX`, `CUDAFLAGS`, `CUDAHOSTCXX`, `CUDAARCHS`, `HIPCXX`, `HIPFLAGS`, `HIPHOSTCXX`, `HIPARCHS`, `ISPC`, `ISPCFLAGS`, `SYCLCXX`, `SYCLFLAGS`, `ACPP_TARGETS`, `HIPSYCL_TARGETS`, `SWIFTC`, `CSFLAGS`, `FC` and `FFLAGS`. `ML`, the options ml64 reads itself.
- `DESTDIR`, `VERBOSE` and `MAKEFLAGS`.
- CMake's package registries (the user's and the system's) are not used either (`CMAKE_FIND_USE_PACKAGE_REGISTRY` and `CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY` set to `OFF`).

Reason: a library built against what is on the machine, or with its flags, rather than what the recipe means would go unnoticed. `PATH` is given (CMake finds the resource compiler and other tools on `PATH`), so `find_package` finding a library near a directory on `PATH` is not prevented.

When the configure runs again because something changed, it starts with the previous build and install emptied.

- Reason: a header or DLL an earlier version or compiler left would let a build succeed against a header the current version does not have.

`cuno check` and `cuno lint` build a recipe dependency too (its headers are made by its install).

The configuration is always optimized with debug information (CMake's `RelWithDebInfo`), whatever the profile.

- Reason: one build serves both `dev` and `release`, and the debugger can follow into the library. The cost is that the library's own asserts do not fire even in `dev`.

The header directories, the libraries to link and the DLLs the recipe names are used as the dependency. A DLL is placed as a cuno-format shared dependency's is ("Building together with dependencies" above).

Output is as for a cuno-format dependency, with the source shown as `index` (`Compiling <name> v<version> (index)`, and the same in `cuno tree`). The first fetch of CMake prints a `Fetching CMake <version>` line.

If CMake's configure, build or install fails, its output is shown, and it is the same error as a failed build (exit code 1).

```text
error: could not compile `<name>`
```

If CMake or Ninja cannot be fetched, it is an error (exit code 3).

The result is kept in cuno home and reused across projects and after `cuno clean` ("Binary cache" below). The key is everything handed to the build: every argument given to CMake's configure (the recipe's `options`, the source's location (which includes its SHA-256), the compiler's location and version, the runtime, the sanitizers, Ninja's location (which includes its version) and so on), the content of the files cuno has CMake read, and what is not an argument (the recipe's `kind` and `links`, the version, the features, the compiler's environment (`INCLUDE`, `LIB`, `LIBPATH` and so on, what the build's records compare), and CMake's location (which includes its version)).

- Reason: a setting left out of the key would have a build made with other settings used without a word. SDL3's first build takes about two minutes (almost all of it CMake's configure), which is not to be paid once per project.
- Reason (the key made from the arguments): when cuno hands CMake something more, it cannot be left out of the key. When a new cuno version hands it something different, the key changes too, and the library is built again.
- It is kept at `builds/<name>-<version>-<first 16 digits of the key>/` (holding `build/` and `install/`). The whole key is written to the `.id` beside it; if that differs, it is not used and the library is built again (nothing else whose first digits are the same is used).
- When the host is Windows and the absolute path of the build directory (`builds/<name>-<version>-<first 16 digits of the key>/build`) is longer than 150 characters, it is an error (exit code 3) before anything is compiled. The length is counted in UTF-16 units.

  ```text
  error: the build of `<name>` would be in <directory>, which is <n> characters, longer than a CMake build can use
  help: set CUNO_HOME to a shorter directory
  ```

  - Reason: CMake makes paths under the build directory as deep as the library's sources are laid out, and fails when an object's path is longer than 250 characters (with SDL3 the deepest is 91 characters below the directory). It fails partway, in a form that does not say why, so the build is stopped first, leaving 100 characters for the library. With the default cuno home the directory is about 70 characters. A library that makes deeper paths than that fails with CMake's error.
- A project uses a copy of the install in cuno home, in `recipes/<name>/` of its output directory (headers, libraries, DLLs). That directory is emptied before the copy.
- When two cunos would build the same one at once, the later waits until the earlier is done. While it waits, it prints the following line.

  ```text
  Waiting for <name> v<version>, which another cuno is building
  ```

## features (conditional features)

Same mechanism as Cargo.

```toml
[dependencies]
sdl3 = { version = "3.2", features = ["audio", "vulkan"] }
```

A recipe writes, under `[features.<name>]`, the build settings (CMake settings) that feature adds. A `build-system = "sources"` recipe writes the sources and dependencies it adds instead ("The index and recipes" above).

```toml
[features.vulkan]
SDL_VULKAN = "ON"
```

- The settings that may be written are those of `[options]` (none starting with `CMAKE_` or `CUNO_`). The settings of the features turned on are laid over `[options]` and the version's own `options`.
- A recipe in which two features write different values for one setting is an error when it is read (exit code 3), since the value with both turned on would not be decided.

`features` may be written only on a dependency from the recipe index (one written with `version` alone). On a `path`, `git` or `url` dependency it is an error (exit code 3).

Asking for a feature the recipe does not have is an error (exit code 3).

```text
error: the recipe of `<name>` has no feature `<feature>`
help: its features: <list>
```

For a recipe with no features, the `help:` line is `help: it has none`.

When several packages in the graph ask one library for features, all of them (their union) are turned on and the library is built once.

- Reason: a library is built once, at one version ("Versions" above). A feature adds to the library, so a package works with a feature it did not ask for turned on.

No feature is on by default (Cargo's `default`). A dependency's `default-features` is an error, as not available yet.

- Reason: the recipe's `[options]` is the base, and features only add to it. Adding defaults later changes no `Cuno.toml` written now.

The features turned on are part of the build's key ("Building" above). They are not recorded in `Cuno.lock` (`Cuno.toml` decides them). `cuno tree` shows them, as in `sdl3 v3.4.22 (index) [audio, vulkan]`.

## System libraries (Vulkan SDK, etc.)

By default, they are built from source via a recipe, for reproducibility.

`system` specifies whether to use the installed one.

```toml
[dependencies]
vulkan = { version = "1.4", system = true }   # Whether to use the installed one (true / false)
```

| Value | Meaning |
|---|---|
| `true` | Uses the installed one (detected from environment variables such as `VULKAN_SDK`) |
| `false` | Builds from source via the recipe. Default |

A recipe writes, under `[system]`, how the installed one is found.

```toml
[system]
env = "VULKAN_SDK"     # The environment variable naming where it is installed
include = "Include"    # The header directory (relative to where it is installed)
lib = "Lib"            # The library directory (likewise)
version = "directory"  # How its version is read
```

Values of `version`:

| Value | Meaning |
|---|---|
| `directory` | The first three numbers of the name of the directory it is installed in are its version (`1.4.341` for `C:\VulkanSDK\1.4.341.1`) |
| `header` | The value of a macro in a header is its version. The header and the macro are written in `version-header` (a path inside `include`) and `version-macro`. The value is either a string of the form `1.4.341`, or of Vulkan's form `VK_MAKE_API_VERSION(0, 1, 4, VK_HEADER_VERSION)` (the three arguments after the first are the version). When an argument is the name of a macro, the number of that `#define` in the same header is read. A `#define` inside a comment is not read, and a macro defined more than once (one definition per `#if` branch, say) is taken as unreadable rather than settled on any one of them. If it cannot be read, it is the "cannot read the version" error below |

- Reason: `header` exists because on Linux a distribution's package installs into `/usr`, and there is no directory with the version in its name. The header is there however it was installed, and it states the version.

The libraries linked are `links` (as for a source build). No DLL is copied (the one the driver or the OS placed is loaded).

When it is used with `system = true`:

- If the environment variable is not set, or the directory it names does not exist, it is an error (exit code 3).

  ```text
  error: `<name>` is to be the installed one, but <variable> is not set
  help: install <name>, or set <variable> to where it is
  ```

  When the directory does not exist, the `error:` line is ``..., but <variable> names <path>, which does not exist``.

- If the version cannot be read, or does not meet the `version` requirement, it is an error (exit code 3).

  ```text
  error: the installed `<name>` at <path> is <version>, which does not meet <condition>
  ```

  When it cannot be read, ``error: cannot read the version of the installed `<name>` from <path>``.

- `Cuno.lock` records that the installed one is used, and the version found. When the version changes, so does `Cuno.lock` (an error with `--locked`).
- Where it is installed appears on the compile and link command lines, and the build records compare its headers and libraries, so switching to another installation builds again.
  - Reason: if where it is installed were not part of deciding the build, switching SDKs would keep the previous build and report success.
- `cuno tree` shows `vulkan v1.4.341 (system)`.

`system = true` on a recipe without `[system]` is an error (exit code 3).

```text
error: the recipe of `<name>` does not say how to find an installed one
help: remove system = true to build it from source
```

A recipe without `[[version]]` (one that cannot be built from source, as Vulkan cannot) can be used only with `system = true`. Without it, it is an error (exit code 3).

```text
error: `<name>` cannot be built from source
help: write <name> = { version = "<condition>", system = true }
```

- Reason: so that reading `Cuno.toml` shows it relies on what is installed on the machine.
- For such a recipe, `cuno add <name>` writes `<name> = { version = "<version>", system = true }` with the installed version. If it is not installed, the error is the one for `system = true` above.

A recipe can find the library differently per OS. A table named after an OS (`windows` / `linux` / `macos`), such as `[system.linux]`, is used on that OS. Without a table for the OS, `[system]` is used.

`links` can also be written in `[system.<OS>]`, and when written it is what is linked on that OS (Vulkan is `vulkan-1` on Windows and `vulkan` on Linux). On Linux, when the environment variable is not set, `/usr` is searched as the installation. In that case libraries are looked for not only in `lib` but also in `lib/x86_64-linux-gnu` (Debian, Ubuntu) and `lib64` (Fedora and others), which distributions use, and the build records compare the ones found.

- Reason: a library links wherever it is, but if the records did not compare it, replacing it would reuse the previous build and report success.

macOS has no default installation like Linux's `/usr`. When the environment variable is not set, it is an error (exit code 3).

- Reason: macOS has no place for libraries that the OS manages. If Homebrew's location were the default, what is selected would change with how things were installed (as with looking for LLVM's tools on `PATH` only; [Toolchain specification](toolchain.md#macos)).

On macOS and Linux, the `lib` directory of an installed library named by an environment variable is also added to the rpath (RUNPATH on Linux) of the executables and shared libraries that link it (`-Xlinker -rpath -Xlinker <directory>`). At run time, the library is loaded from its installation. Only an installed library's `lib` is added; directories written in `lib-dirs` are not. Nor is it added on Linux when there is no environment variable and the library was found under `/usr` (the system searches `/usr`'s libraries from the start).

- Reason: the only rpath cuno adds is beside the executable (`@executable_path` on macOS, `$ORIGIN` on Linux), so without this the build succeeds but the program stops at startup. On macOS, dyld cannot load a library whose install name starts with `@rpath/`, such as the Vulkan SDK's `libvulkan.1.dylib` (confirmed with Vulkan SDK 1.4.363). On Linux, the dynamic linker does not find a library in a directory the system does not search (confirmed with GCC 13 on Ubuntu 24.04).
- On Linux, the one named by the environment variable is loaded even when the system also has a library of the same name (such as the distribution's `libvulkan.so.1`). RUNPATH is searched before the system's places.
- The installation's absolute path ends up in the executable. To run it on another machine, the same thing must be installed in the same place.

`/usr/include` is a place the compiler searches from the start, so it is not passed to the compile command as a header directory (passing it breaks the C++ standard library's headers).

How the version is read (`version`) can also be written in the OS's table; on Linux and macOS, Vulkan uses `header` and reads `VK_HEADER_VERSION_COMPLETE` from `vulkan/vulkan_core.h` (on macOS, the Vulkan SDK's `VULKAN_SDK` points to `<version>/macOS`, so the version is not in the directory's name).

`[system]`'s `env` may not be empty. `include` and `lib` are relative paths inside the installation (empty, absolute, or holding `..`, they may not be written). Otherwise it is an error when the recipe is read (exit code 3).

When the variable's value is a relative path, it is read from the directory cuno was run in. A value whose place depends on the current drive (on Windows, `C:1.4.300` or `\VulkanSDK`) is an error (exit code 3), and nothing is done.

```text
error: <variable> is `<value>`, which depends on the current drive
help: set <variable> to an absolute path, or a path relative to the current directory
```

- Reason: it is treated as every other path is (`CUNO_TARGET_DIR` and the like). Read silently, it would use another version of the SDK found in that drive's current directory, and report the build as a success.

If the installation has no `include` or `lib` directory, it is an error (exit code 3).

```text
error: the installed `<name>` at <path> has no <directory>
help: set <variable> to where <name> is installed
```

The version is read from three or more parts (separated by `.`) of digits only. It cannot be read from `v1.4.341`, `1.4`, `1.2.3-rc1` and the like.

`features` may not be written on a `system = true` dependency (an error, exit code 3), since the build settings of an installed library cannot be chosen.

When the graph has a dependency using a library as installed and another building it from its recipe, it is an error (exit code 3). They are named in the order they were found.

```text
error: two different `<name>` are needed: <dependency> needs the installed one, <dependency> needs it built from its recipe
help: write system = true in both, or in neither
```

- Reason: there is one library ("Versions" above). Quietly making either match would let the result depend on which dependency was found first.

The installed library has to meet the `version` requirement of every dependency using it. For one it does not meet, the error is the one above, ``error: the installed `<name>` at <path> is <version>, which does not meet <condition>``, at that dependency.

## vendor (dependencies kept in the repository)

`cuno vendor` copies the sources of the dependencies that are fetched into the project's `vendor/`, and writes `[vendor] dir = "vendor"` in the project's `.cuno/config.toml` ([Commands specification](commands.md#cuno-vendor)). With `vendor/`, `.cuno/config.toml` and `Cuno.lock` committed, another machine builds without fetching any dependency.

- When Git ignores `.cuno/config.toml` (the `.gitignore` of `cuno new` ignores `.cuno/`), it warns. Without Git, this is not checked. The git that checks is run as for fetching ("Fetching and the cache" above).

  ```text
  warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/
  help: commit it with git add -f .cuno/config.toml
  ```

What is copied: the cuno-format packages from `git` and `url`, and the sources of the libraries built from recipes, each to `vendor/<name>-<version>/`. `path` dependencies and installed libraries (`system = true`) are not copied. CMake and Ninja are not copied (they are in each machine's cuno home; `cuno fetch` fetches them).

- Reason: the repository stays small and independent of the OS. The tools need fetching once per machine.
- A source's `.git`, `.gitignore` and `.gitattributes` are not copied. `vendor/.gitattributes` gets `* -text`, so that Git converts no line endings.
  - Reason: the copied source's Git settings would take effect in the user's repository, leaving files uncommitted or changing line endings so that a copy looks edited. The build does not use them.
- A source holding a symbolic link or a junction is not copied, and it is an error (exit code 3).

  ```text
  error: cannot vendor <path>, which is a link
  ```

When `[vendor] dir` is set, the build commands fetch no dependency: the versions `Cuno.lock` records are used from `vendor/<name>-<version>/`. `Cuno.lock` is used as it is (not checked against what `vendor/` holds).

- A dependency not there is an error (exit code 3). With no record in `Cuno.lock` as written, the `error:` line is ``error: `<name>` is not in vendor/ as Cuno.toml writes it``.

  ```text
  error: `<name>` v<version> is not in vendor/
  help: run cuno vendor to copy it
  ```

- `cuno add`, `cuno remove` and `cuno update` fetch whatever `[vendor]` says, and write `Cuno.toml` and `Cuno.lock`. A build after them is the error above until `cuno vendor` is run again.

The sources in `vendor/` may be edited, and the build uses them as edited (the build follows changes). A library from a recipe built from `vendor/` has that place in its build's key (the build in cuno home of the fetched source is not used).

- Reason: changing vendored code is common, and refusing it would force a switch to a `path` dependency.

Running `cuno vendor` again copies anew as `Cuno.lock` records. It copies anew also when the version is the same but the source (a commit, a SHA-256) has changed.

- If a copy has been edited, nothing is fetched or overwritten, and it is an error (exit code 3).

  ```text
  error: vendor/<name>-<version> has changes cuno vendor would overwrite
  help: move the changes elsewhere, or remove vendor/<name>-<version>
  ```

- A directory in `vendor/` that cuno vendor did not make (one without the record) is left alone, with an error (exit code 3).

  ```text
  error: vendor/<name> was not made by cuno vendor
  help: move it out of vendor/
  ```

- A copy is made under a temporary name and only then put in place, and copies no longer used are removed once every copy is made. A failure partway leaves no half-made copy.
- Edits are found by comparing with the source and each file's path and SHA-256, recorded in `vendor/<name>-<version>/.cuno-vendor` when it was copied (a file added or removed is an edit too).
  - Reason: a dependency no longer used may have no source left on the machine, so it cannot be fetched again to compare with.

## Binary cache

- Built dependencies are cached on the machine and reused across projects.
- A shared cache for teams / CI is not implemented.

## Open questions

- Whether to replace fetching Git sources with the `git` command by a Rust git library (the equivalent of Cargo's libgit2). To be decided when an environment without git, or a need for cuno to handle authentication, comes up
- Rules for deciding license warnings
- How the index is fetched and refreshed once it is split off, and the version of the recipe format
- A way to remove the recipe builds gathered in cuno home (`builds/`)
