# Distribution and Operation of cuno Itself

This page decides how cuno itself is distributed and run as a project. It covers the license, installation, the cuno home directory, fetching from the network, self-update, versions and the release process, and accepting contributions.

## License

**Dual-licensed under MIT and Apache-2.0** (users can choose either).

- Reason: bundled headers such as `cuno/test.h` are compiled together with users' code, so they need a permissive license that poses no problem even when game companies and others use them in product development. The patent clause of Apache-2.0 gives companies peace of mind.

## Distribution format

**A single binary**. Bundled headers such as `cuno/test.h` are also embedded in the binary and extracted into the cuno home directory on first run.

## Installation

- Binaries are distributed via GitHub Releases.
  - Each release is tagged `v<version>`, and the section of `CHANGELOG.md` for that version becomes the release notes.
  - The release attaches `cuno-<version>-x86_64-pc-windows-msvc.zip` (with `cuno.exe`, `README.md`, `LICENSE-MIT` and `LICENSE-APACHE` at its top level) and `cuno-<version>-x86_64-pc-windows-msvc.zip.sha256`, which holds its SHA-256.
  - The binary is not code-signed. Windows SmartScreen may show a warning the first time it is run.
    - Reason: signing requires obtaining and managing a certificate, which would become a prerequisite for every release. We think it should be reconsidered when supporting winget and similar channels.
  - The zip, its `.sha256` and `install.ps1` carry GitHub's build provenance attestation. The following command confirms that a file was made by this repository's release workflow.

    ```text
    gh attestation verify cuno-<version>-x86_64-pc-windows-msvc.zip -R itsakeyfut/cuno --signer-workflow itsakeyfut/cuno/.github/workflows/release.yml
    ```

    - Reason: the `.sha256` is served from the same place as the zip, so whoever can rewrite the one can rewrite the other. The attestation is recorded by GitHub, and checked apart from what is served.
    - Without `--signer-workflow`, an attestation from any workflow of this repository passes.
    - `install.ps1` does not check it (so that `gh` is not required).
  - A final release also publishes all crates to crates.io (installable with `cargo install --locked cuno`). Release candidates are not published to crates.io ([Release process](#release-process)).
- Windows: a PowerShell one-liner ([below](#the-powershell-one-liner)). Distribution through winget / Scoop is not implemented.
- Linux and macOS: a shell one-liner ([below](#the-shell-one-liner-linux-and-macos)).
  - The release also attaches `cuno-<version>-x86_64-unknown-linux-musl.tar.gz` and `cuno-<version>-aarch64-apple-darwin.tar.gz` (each with `cuno`, `README.md`, `LICENSE-MIT` and `LICENSE-APACHE` at its top level), their `.sha256` files, and `install.sh`, which carry the attestation as the Windows ones do.
- For Rust users: `cargo install --locked cuno`.
  - Reason: `--locked` installs with the dependency versions cuno was tested with (the `Cargo.lock` included in the published package). Without it, cargo picks the newest compatible versions at install time, which may be untested or include a malicious update.

## cuno home directory

The cuno home directory is `~/.cuno` on all OSes (`%USERPROFILE%\.cuno` on Windows).

- Reason: a single location is easy to explain and easy to delete. OS-specific locations (`%LOCALAPPDATA%` on Windows, XDG on Linux) follow platform conventions, but are not adopted because the location changes per OS and becomes scattered.

On Linux, `~` is the environment variable `HOME`; `USERPROFILE` is not read.

- Reason: when Windows' `USERPROFILE` is carried over into Linux, as under WSL, the place `install.sh` installed to and the place cuno removes would differ.

It can be changed with the `CUNO_HOME` environment variable (same as cargo's `CARGO_HOME`). It must be an absolute path; a relative path, or on Windows a path that depends on the current drive (`/x`, `C:x`), is an error (exit code 3).

- Reason: with a relative path, the cuno home (and the user-level config) would change with the directory cuno is run from.

| Contents | Description |
|---|---|
| `config.toml` | User-level configuration ([Configuration files specification](manifest.md)) |
| `bin/` | cuno itself (when installed with cuno's own installer, such as the PowerShell one-liner. When installed via `cargo install`, it is placed in cargo's location, and `cuno self update` directs users to update it with cargo) |
| `include/<cuno version>/` | Extraction destination for bundled headers. Separated per cuno version so that updating cuno does not break builds of existing projects |
| `registry/` | Recipe index |
| `sources/` | Dependency sources |
| `builds/` | Cache of built dependencies |
| `tools/` | CMake and Ninja at pinned versions, for building recipes ([Dependencies specification](dependencies.md#building)) |
| `toolchains/` | Automatically installed compilers (not implemented) |

A command that builds writes the bundled headers before it builds. A file whose content is already the same is not rewritten. If they cannot be written, it is an error (exit code 3).

### The PowerShell one-liner

```text
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

`install.ps1` sits at the root of the repository and is attached to each release beside the zip. The URL always points at the latest release's.

- Reason: the script and the binary are always from the same release. Serving the script from `main` would let a change made before a release disagree with the releases already published.

The steps are as follows.

1. Decide the cuno home: `CUNO_HOME` if set (as in cuno, a path that is not absolute is an error and nothing is done), otherwise `%USERPROFILE%\.cuno`.
2. Learn the latest version from where `https://github.com/itsakeyfut/cuno/releases/latest` redirects to (`…/releases/tag/v<version>`).
3. Download the zip and its `.sha256` into a temporary directory, and check the SHA-256.
4. Take `cuno.exe` from the zip and put it at `<cuno home>\bin\cuno.exe`, replacing one already there.
5. If `<cuno home>\bin` is not on the user's `PATH` (`Path` under `HKCU\Environment` in the registry), append it and tell other processes of the change. The value's type (`REG_EXPAND_SZ`) and unexpanded forms such as `%USERPROFILE%` are kept as they are.
6. Print the version installed and where, and say that `cuno` works in a newly opened terminal.

On failure, it removes the temporary directory, leaves any `cuno.exe` already there and `PATH` unchanged, prints the error and stops. A checksum that does not match puts nothing in place either.

A saved `install.ps1` takes arguments (`irm … | iex` cannot pass them).

- `-Version <x.y.z>`: the version to install, skipping step 2.
  - A release candidate (`x.y.z-rc.n`) can be given too. This is how to try a release candidate.
- `-Releases <URL>`: where releases are fetched from. The default is `https://github.com/itsakeyfut/cuno/releases`.
  - The zip is fetched from `<URL>/download/v<version>/`.
  - For a company mirror, or for testing the installer.
  - Anything but `https://` or `file://` is an error (the SHA-256 checked against comes from the same place, so `http://`, which can be rewritten on the way, is not accepted).

It downloads with `curl.exe`, as cuno does ([Downloads](#downloads)), and unpacks the zip with `tar.exe`. Both are the ones Windows includes, run from `%SystemRoot%\System32`.

- Reason: in PowerShell 5.1, `curl` is an alias of `Invoke-WebRequest`, and a `PATH` with Git for Windows' tools first finds a GNU tar that cannot read a zip.

### The shell one-liner (Linux and macOS)

```text
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

`install.sh` sits at the root of the repository, as `install.ps1` does, and is attached to each release. It runs in POSIX `sh`.

The steps are those of `install.ps1` (the cuno home is `CUNO_HOME` or `~/.cuno`; learn the latest version; check the tar.gz against its `.sha256`; put `cuno` at `<cuno home>/bin/cuno`). Only the way it adds to `PATH` differs.

- It writes `<cuno home>/env`, a `sh` script that adds `<cuno home>/bin` at the front of `PATH` if it is not there.
  - Reason: so that the installed `cuno` is the one used even when another `cuno`, such as one from a distribution package, comes earlier on `PATH`. Appended at the end, a `cuno` other than the installed version would run without a word.
- To each of `~/.profile`, `~/.bashrc` and `~/.zshenv` that exists, it adds one line that reads that script (`. "<cuno home>/env"`), unless the line is already there. `cuno self uninstall` removes this line.

Reason: as with rewriting `PATH` on Windows, cuno works in a new terminal right after installing. Only one line is added, and the installer prints what it did.

A saved `install.sh` takes `--version <x.y.z>` and `--releases <URL>` (the same as `install.ps1`'s `-Version` and `-Releases`). When piping, use `sh -s -- --version <x.y.z>`.

It downloads and unpacks with the `curl` and `tar` on `PATH`, and checks with `sha256sum` or `shasum -a 256`. If any of them is missing, it stops with an error naming what is missing and puts nothing in place. It never skips the check.

cuno for Linux is statically linked with musl (`x86_64-unknown-linux-musl`).

- Reason: one file runs on any distribution, whatever its glibc version (design principle 7 in [concept](../concept.md)). cuno does little computation and mostly starts other programs, so musl's slow memory allocation does not matter.

cuno for macOS is arm64 (`aarch64-apple-darwin`). `install.sh` recognizes arm64 macOS with `uname` and takes that tar.gz. On any other macOS (Intel), it stops with an error and puts nothing in place.

cuno for macOS is not signed with an Apple Developer ID and not notarized. It is distributed with only the ad-hoc signature that the arm64 linker adds.

- Reason: `install.sh` and `cuno self update` both download with `curl`, so the file gets no quarantine attribute (`com.apple.quarantine`), and Gatekeeper does not block it from starting. Signing and notarization would require enrolling in the Apple Developer Program (a yearly fee) and holding the certificate as a CI secret.
- A tar.gz downloaded in a browser and unpacked gets the quarantine attribute and is blocked from starting. The installation instructions say to remove it with `xattr -d com.apple.quarantine <path to cuno>`, or to install with the one-liner.

## Downloads

When cuno fetches from the network (`cuno self update`, fetching for dependency management), it runs `curl`. On Windows, it runs `%SystemRoot%\System32\curl.exe`, which Windows 10 1803 and later include, by its location, and otherwise the `curl.exe` found on `PATH`.

- Reason: an older curl earlier on `PATH` (Git for Windows') would otherwise be run. `PATH` is searched too, so that where Windows' own has been removed, a curl the user installed works.
- Reason: Windows' `curl.exe` verifies TLS against the Windows certificate store and follows the proxy variables such as `HTTPS_PROXY`, so it works behind a company proxy or TLS inspection without the user configuring anything. Building a Rust HTTP library in would leave cuno to handle these itself, and make the binary larger.

On Linux, it runs the `curl` on `PATH`. The same goes for the `tar` used for unpacking.

If there is neither, it is an error (exit code 3), with a `help:` saying that Windows 10 1803 and later include it, and that otherwise `winget install cURL.cURL` installs it. On Linux, the `help:` says to install it with the distribution's package. On macOS, curl and tar are part of the OS, so it says to put them on `PATH`. The same goes for a missing `tar`, and on Linux for a missing `unzip`, which extracts `.zip` archives.

`curl` is started with `-q` as its first argument, so it reads no user configuration file (`.curlrc`).

- Reason: a `.curlrc` can say `insecure`, which turns off certificate checks, or name another place to connect to. cuno checks what it downloads, and a configuration file must not quietly change what that check rests on.
- A proxy is given through environment variables (`HTTPS_PROXY` and the like), not a `.curlrc`. Where a proxy or a certificate is set only in a `.curlrc`, the download fails with curl's error.

Only `https://` is used, and a redirect is followed only to `https://`. A connection that takes 30 seconds, or a transfer slower than 1 byte a second for 30 seconds in a row, is stopped as a failure (the whole download has no time limit).

- Reason: so that cuno never waits forever on a connection that does not answer, while a large download that is slow but moving is not stopped.

A failed download (an HTTP error included) is an error (exit code 3) naming the URL and the error from `curl`.

## Self-update

`cuno self update` updates cuno to the latest release ([Commands specification](commands.md#cuno-self-update)).

How cuno was installed is told by where the running `cuno.exe` (`cuno` on Linux) is (compared by path identity). On Linux, read `\bin\cuno.exe` below as `/bin/cuno`.

- `<cuno home>\bin\cuno.exe`: installed by cuno's own installer (the one-liner). cuno updates and removes it.
- `<CARGO_HOME>\bin\cuno.exe` (`%USERPROFILE%\.cargo` when `CARGO_HOME` is not set, `~/.cargo` on Linux): installed by `cargo install`. cuno points to cargo for updating and removing it.
- When the two are the same place (`CARGO_HOME` is the cuno home), it counts as installed by cuno's own installer.
- Anywhere else (a zip unpacked by hand, for example): cuno does not rewrite itself, and points to installing again with the one-liner.

Reason: if the installer recorded how cuno was installed, a record that disagrees with where cuno actually is (when a cuno elsewhere is run, for example) could have the wrong `cuno.exe` rewritten. Telling by location leaves no record to disagree.

Uninstalling is `cuno self uninstall` ([Commands specification](commands.md#cuno-self-uninstall)).

## Platforms supported by cuno itself

Supported on Windows x64, Linux x64 and macOS (arm64). Intel macOS (x86_64) is not a target.

## Versioning policy

cuno itself uses semantic versioning.

The only versions released are final releases, `x.y.z`, and their release candidates, `x.y.z-rc.n` (`n` an integer from 1) ([Release process](#release-process)). Other pre-release forms and versions with build metadata are not released. `0.0.0` means "not released yet" and is never released.

- Reason: tools that compare versions disagree on where a pre-release sorts (`0.2.0-rc.1` comes before `0.2.0`). The form is narrowed to one, and only cuno's release scripts and cuno itself compare release candidates. Release candidates are not published to crates.io, and GitHub never makes a release candidate the latest release, so neither cargo nor the installer ever picks one.

From 1.0 onward, backward compatibility of `Cuno.toml` is guaranteed (an old `Cuno.toml` works as is with a newer cuno).

We think whether to release 1.0 should be considered once production adoption is reported. Completing milestones alone does not make a 1.0 ([roadmap](../roadmap.md)).

## Release process

- The version is `[workspace.package].version` in `Cargo.toml`, and every crate has the same version. Which versions have already been released is told by the repository's `v*` tags.
- Each version to be released gets a `release-<x.y.z>` branch. A new minor version (such as `0.3.0`) branches from `main`; a patch version branches from the branch of the last version released in the same release line (`x.y`) (`release-0.2.1` for `0.2.2`).
- The version number and the `CHANGELOG.md` section are written on the release branch. Every other fix goes into `main` first through a PR, and the ones needed are cherry-picked onto the release branch.
  - Reason: a fix that is only in a release and not in `main` disappears in the next version.
- Before a final release, release candidates `<x.y.z>-rc.<n>` are released. Numbering starts at `rc.1` and goes up by 1. When a release candidate turns up something to fix, the fix is taken in and the next release candidate is released.
  - The release branch's `CHANGELOG.md` holds a single section for the version, whose heading is rewritten as `## [<x.y.z>-rc.<n>]` to match the release candidate being released. When a fix is taken in, it is added to that section.
  - When nothing is left to fix, the final release is the last release candidate's content with `-rc.<n>` taken off the version number and the section's heading changed to `## [<x.y.z>]`.
- A release candidate is published on GitHub Releases as a pre-release, with the same attachments as a final release.
  - The tag is `v<x.y.z>-rc.<n>`, and the attachments are `cuno-<x.y.z>-rc.<n>-x86_64-pc-windows-msvc.zip`, its `.sha256`, and `install.ps1`. For Linux, `cuno-<x.y.z>-rc.<n>-x86_64-unknown-linux-musl.tar.gz`, and for macOS `cuno-<x.y.z>-rc.<n>-aarch64-apple-darwin.tar.gz`, each with its `.sha256`, and `install.sh`.
  - The release notes are the section as it stands at that point.
  - It is not published to crates.io.
    - Reason: versions on crates.io cannot be withdrawn, and every candidate would leave a version of every crate behind.
  - GitHub never makes a pre-release the latest release, so the PowerShell one-liner and `cuno self update` do not take a release candidate unless a version is given.
- Publishing starts by running the release workflow by hand on the release branch.

  ```text
  gh workflow run release.yml --ref release-0.2.0
  ```

  - Both release candidates and final releases wait for the owner's approval in the `crates-io` environment before publishing.
  - After approval, a final release is first published to crates.io; then the tag is created, and last the GitHub release. A release candidate is tagged, then its GitHub release is created.
  - If the workflow stops partway, running it again on the same commit of the same branch continues from what has not finished. A tag of the same version on this commit whose GitHub release is not yet published is taken as that unfinished run: it counts neither as an already released version below nor in the comparison for the latest release.
- It fails without publishing anything if any of the following holds.
  - The branch's name is not of the form `release-<x.y.z>`.
  - The version in `Cargo.toml` is neither `x.y.z` nor `x.y.z-rc.n`, or its `x.y.z` differs from the version in the branch name. Each part is a decimal number of at most nine digits not starting with 0 (0 itself is allowed), and `n` is 1 or more.
  - `CHANGELOG.md` has no section whose heading is the version in `Cargo.toml`, or that section is empty.
  - A final release of that `x.y.z` or higher has already been released in the same release line. This holds whether a release candidate or a final release is being released.
  - The release candidate's number is not the one after the last release candidate released for that version (the first is `rc.1`).
  - It would release a final release before any release candidate of that version has been released, or while the last release candidate's GitHub release is not published.
  - A file other than `CHANGELOG.md` differs between the final release's commit and the last release candidate's tag, except that `Cargo.toml` and `Cargo.lock` may differ by the release candidate's version (`"x.y.z-rc.n"`) written as the final release's (`"x.y.z"`) and nothing else.
    - Reason: a fix taken in after the last release candidate must not reach a final release untried.
  - The tests of `install.sh` do not pass on Linux or macOS.
    - Reason: a release attaches `install.sh` without waiting for CI's result. The same tests run before publishing, so that a broken `install.sh` is never attached.
- Tags starting with `v` that are not of the form `v<x.y.z>` or `v<x.y.z>-rc.<n>` are not counted as released versions. A tag of that form with a part longer than nine digits, though, makes the run fail without publishing anything, so that no released version is overlooked.
- A final release is made the latest release only when its version is higher than every final release already released. Otherwise (`0.2.1` after `0.3.0`, for example), GitHub is told explicitly not to make it the latest release.
  - Reason: the one-liner installs the latest release, so if a patch version of an older release line became the latest, new installs would get the older release line. Unless told otherwise, GitHub makes a newly created release the latest.
- Publishing to crates.io does not run the build scripts or procedural macros of cuno's crates and their dependencies while holding the publishing credentials.
  - The build is checked first, in a separate job that holds no credentials.
  - The release-plz that publishes is not built in the job holding the credentials either. Its official prebuilt release binary is used, after checking it against a SHA-256 written in the workflow (if it does not match, nothing is published).
    - The check finds a binary replaced after the SHA-256 was written, not a release that was malicious when it was written.
- Publishing to crates.io is normally done by Trusted Publishing, holding no credential.
  - Trusted Publishing cannot publish a crate's first version, though, so before a final release that includes a crate added since the previous final release, the owner puts a crates.io API token that can publish new crates in the `crates-io` environment's `CARGO_REGISTRY_TOKEN`, then runs it. After publishing, the new crates are set up for Trusted Publishing and the token is deleted.
  - Run without a token, the release fails at the new crate, since the crates are published in dependency order, leaving only the crates before it published. The owner then publishes the remaining crates by hand, in dependency order, from the same commit of the release branch, sets the new crates up for Trusted Publishing, and runs the workflow again to make the tag and the release.
    - Reason: a final release that adds a crate is rare, and every final release runs only after the owner approves it. A check in the workflow against a forgotten token would also stop a final release with no new crate whenever crates.io cannot be asked.
- After a final release, the owner brings its `CHANGELOG.md` section back to `main` through a PR. If the version is higher than every final release already released, the version number is brought back too.
  - Release candidate numbers and release candidate headings do not go into `main`.
  - Between releases, `main` holds the version number of the highest final release released.

## Accepting contributions

- Accepted via GitHub Issues / PRs.
- CONTRIBUTING.md is not implemented. When it is added, it includes the procedure for adding a compiler ([Toolchain specification](toolchain.md)).

## Open questions

- Code of Conduct, and whether a DCO / CLA is required
