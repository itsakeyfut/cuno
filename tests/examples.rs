//! Every project under `examples/` builds, checks, runs and lints clean on
//! every compiler here, is formatted, and each executable prints what its
//! `expected/` file says. An example with tests also passes `cuno test`,
//! with the results its `expected/test.txt` says.
//!
//! An example is a directory under `examples/c/` or `examples/cpp/`, by its
//! package's language.
//! Every example is a module of one test per compiler (`c_hello::msvc`),
//! so the examples and their compilers run in parallel, and a new one fails
//! [`every_example_has_a_test`] until it is added to `examples!`.
//!
//! An example is copied into a fresh directory per compiler, and once more
//! to check its formatting: building in place could find an earlier build's
//! `target/` and compile nothing.
//!
//! On Linux the examples build, test and run with GCC and Clang; formatting
//! and lint there come with #613.

mod support;

use std::io::Write;
use std::path::Path;

use support::compilers::{Compiler, Language, require, require_llvm_tool};
use support::{Project, assert_compiled_with};

/// The compilers of this system: MSVC and clang-cl are Windows'.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(not(target_os = "macos"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// The profiles every example is run in, with the flag that picks each and
/// the directory its executables land in.
const PROFILES: [(&str, &[&str], &str); 2] = [
    ("dev", &[], "debug"),
    ("release", &["--release"], "release"),
];

fn here(compiler: Compiler) -> bool {
    require(compiler, Language::C, "x.c", "x.exe").is_some()
}

/// The language directories under `examples/`, each holding that
/// language's examples.
const LANGUAGES: [&str; 2] = ["c", "cpp"];

/// Every example directory, as `<language>/<example>`, sorted. A directory
/// beside the language directories, or one holding no `Cuno.toml`, is
/// named too, so an example put in the wrong place is not left unrun.
fn examples() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap_or_else(|e| panic!("{}: {e}", root.display())) {
        let dir = entry.unwrap().path();
        let language = dir.file_name().unwrap().to_string_lossy().into_owned();
        if !dir.is_dir() {
            continue;
        }
        if !LANGUAGES.contains(&language.as_str()) {
            found.push(language);
            continue;
        }
        for entry in std::fs::read_dir(&dir).unwrap() {
            let example = entry.unwrap().path();
            let name = example.file_name().unwrap().to_string_lossy().into_owned();
            found.push(format!("{language}/{name}"));
        }
    }
    found.sort();
    found
}

/// Every file under `dir`, as a `/`-separated path relative to it, leaving
/// out what a build there leaves behind and `expected/`.
fn files(dir: &Path, under: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let relative = path
            .strip_prefix(under)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if ["target", "expected", "compile_commands.json"].contains(&relative.as_str()) {
            continue;
        }
        if path.is_dir() {
            files(&path, under, out);
        } else {
            out.push(relative);
        }
    }
}

/// `example` copied into a project of its own, files that are not text
/// (an image an example reads) byte for byte.
fn copied(example: &Path) -> Project {
    let mut names = Vec::new();
    files(example, example, &mut names);
    let mut binary = Vec::new();
    let project =
        names.into_iter().fold(
            Project::new(),
            |project, name| match std::fs::read_to_string(example.join(&name)) {
                Ok(text) => project.file(&name, &text),
                Err(_) => {
                    binary.push(name);
                    project
                }
            },
        );
    for name in binary {
        let to = project.path().join(&name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(example.join(&name), to).unwrap();
    }
    project
}

/// What `bin` should print, built by `compiler` in `profile` on this
/// system (`linux`, `windows`): the most specific of
/// `<bin>.<compiler>.<profile>.txt`, `<bin>.<compiler>.txt`,
/// `<bin>.<system>.<profile>.txt`, `<bin>.<system>.txt`,
/// `<bin>.<profile>.txt` and `<bin>.txt` in `expected/`.
fn expected(example: &Path, bin: &str, compiler: &str, profile: &str) -> Option<String> {
    let system = std::env::consts::OS;
    [
        format!("{bin}.{compiler}.{profile}.txt"),
        format!("{bin}.{compiler}.txt"),
        format!("{bin}.{system}.{profile}.txt"),
        format!("{bin}.{system}.txt"),
        format!("{bin}.{profile}.txt"),
        format!("{bin}.txt"),
    ]
    .iter()
    .find_map(|name| std::fs::read_to_string(example.join("expected").join(name)).ok())
}

/// The `test result:` lines `cuno test` printed, one per test executable,
/// each without its `; finished in ...` time, which changes from run to run.
fn test_results(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| line.starts_with("test result:"))
        .map(|line| {
            line.split_once("; finished in ")
                .map_or(line, |(kept, _)| kept)
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

/// The first of `names` in `example`'s `expected/`, read.
fn first_expected(example: &Path, names: &[String]) -> Option<String> {
    names
        .iter()
        .find_map(|name| std::fs::read_to_string(example.join("expected").join(name)).ok())
}

/// The profiles `example`'s Cuno.toml defines besides `dev` and `release`:
/// each `[profile.<name>]` header, which `cuno test --profile <name>` runs.
fn custom_profiles(example: &Path) -> Vec<String> {
    let manifest = std::fs::read_to_string(example.join("Cuno.toml")).unwrap_or_default();
    manifest
        .lines()
        // A comment after the header is left out, so it hides no profile.
        .map(|line| line.split('#').next().unwrap_or(line).trim())
        .filter_map(|line| line.strip_prefix("[profile.")?.strip_suffix(']'))
        .filter(|name| !name.contains('.') && !["dev", "release"].contains(name))
        .map(str::to_owned)
        .collect()
}

/// The `error:` and `help:` lines of `stderr`, which a refusal is compared
/// by; a warning printed before it is not part of what is checked.
fn refusal_lines(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| line.starts_with("error:") || line.starts_with("help:"))
        .map(|line| format!("{line}\n"))
        .collect()
}

/// The lines a command printed that start with `prefix`, each without its
/// `; finished in ...` time.
fn lines_starting(stderr: &str, prefix: &str) -> String {
    stderr
        .lines()
        .filter(|line| line.starts_with(prefix))
        .map(|line| {
            line.split_once("; finished in ")
                .map_or(line, |(kept, _)| kept)
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Whether `example` has tests: a `tests/` directory, or a source that
/// includes a bundled test header. Such an example must say its results in
/// `expected/test.txt`, so one forgotten is an error rather than tests that
/// never run here.
fn has_tests(example: &Path) -> bool {
    let mut names = Vec::new();
    files(example, example, &mut names);
    names.iter().any(|name| {
        name.starts_with("tests/")
            || std::fs::read_to_string(example.join(name))
                .is_ok_and(|text| text.contains("<cuno/test.h"))
    })
}

/// The executables a build left in `dir`: its `.exe` files on Windows,
/// and elsewhere its files with no extension that may be run.
fn executables(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| is_executable(path))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

#[cfg(windows)]
fn is_executable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "exe")
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.extension().is_none()
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The `expected/<bin>.pe.txt` files of `example`, sorted. An example
/// whose Cuno.toml sets `runtime` or `subsystem` must have one: those are
/// the settings only the executable's PE can show.
fn pe_expectations(example: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(example.join("expected"))
        .map(|entries| {
            entries
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".pe.txt"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    let manifest = std::fs::read_to_string(example.join("Cuno.toml")).unwrap_or_default();
    let sets_pe = manifest.lines().map(str::trim_start).any(|line| {
        line.starts_with("runtime ")
            || line.starts_with("runtime=")
            || line.starts_with("subsystem")
    });
    assert!(
        !sets_pe || !found.is_empty(),
        "{}: Cuno.toml sets runtime or subsystem, and expected/ has no .pe.txt to check it",
        example.display()
    );
    found
}

/// Builds, checks, tests, runs and lints `example` on `name` (its label in
/// `COMPILERS`), if it is here, as the module comment says. Its `msvc` test
/// also checks that the example is formatted, which does not depend on the
/// compiler, whether or not MSVC is here. Lint and the format check need
/// clang-tidy and clang-format, missing ones failing or skipping as a
/// missing compiler does (`require_llvm_tool`).
fn check(example: &Path, name: &str, compiler: Compiler) {
    let label = example
        .strip_prefix(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples"))
        .unwrap_or(example)
        .to_string_lossy()
        .replace('\\', "/");
    let tests = std::fs::read_to_string(example.join("expected").join("test.txt")).ok();
    assert!(
        tests.is_some() || !has_tests(example),
        "{label} has tests and no expected/test.txt"
    );
    if compiler == Compiler::Msvc && require_llvm_tool("clang-format").is_some() {
        let copy = copied(example);
        let run = copy.cuno(&["fmt", "--check"]);
        assert_eq!(
            run.code,
            Some(0),
            "{label} is not formatted:\n{}",
            run.stderr
        );
        // A check, not a format: every file is as the example has it.
        let mut names = Vec::new();
        files(example, example, &mut names);
        for name in names {
            assert_eq!(
                std::fs::read(copy.path().join(&name)).unwrap(),
                std::fs::read(example.join(&name)).unwrap(),
                "{label}: `cuno fmt --check` changed {name}"
            );
        }
    }
    if !here(compiler) {
        return;
    }
    let project = copied(example);
    // A PE is Windows' executable; elsewhere what it shows is not there.
    let pe_files = if cfg!(windows) {
        pe_expectations(example)
    } else {
        Vec::new()
    };
    let mut applied = std::collections::BTreeSet::new();
    let at = |what: &str| format!("{label} on {name}, {what}");
    // A workspace's programs are its members', each chosen by its package
    // (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
    // targets").
    let workspace = std::fs::read_to_string(example.join("Cuno.toml"))
        .is_ok_and(|text| text.starts_with("[workspace]"));
    let choose = if workspace { "-p" } else { "--bin" };
    for command in ["build", "check"] {
        let run = project.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(0), "{}: {}", at(command), run.stderr);
    }
    assert_compiled_with(project.path(), compiler, &at("build"));
    // A committed Cuno.lock is what cuno writes: the build left it as the
    // example has it (`docs/en/specs/dependencies.md`, "`Cuno.lock`").
    if let Ok(committed) = std::fs::read(example.join("Cuno.lock")) {
        assert!(
            std::fs::read(project.path().join("Cuno.lock")).ok() == Some(committed),
            "{}: the build rewrote Cuno.lock",
            at("build")
        );
    }
    if let Some(want) = &tests {
        let run = project.cuno(&["-q", "test", "--compiler", name]);
        let err = run.stderr.replace("\r\n", "\n");
        assert_eq!(run.code, Some(0), "{}:\n{err}", at("test"));
        assert_eq!(
            &test_results(&err),
            want,
            "{} reported other results:\n{err}",
            at("test")
        );
    }
    // Each profile the example defines runs `cuno test --profile`. Its
    // expectation is either the results, `expected/test.<profile>.txt`, or
    // the refusal this compiler gives, `test.<profile>.<compiler>.refused.txt`
    // (narrowed by system where the refusal is one system's). A compiler
    // with neither fails here: a combination is never skipped unsaid. A
    // coverage profile's report is `coverage.<profile>.txt`, or
    // `coverage.<profile>.<compiler>.txt` where a compiler counts otherwise.
    let system = std::env::consts::OS;
    for profile in custom_profiles(example) {
        let refused = first_expected(
            example,
            &[
                format!("test.{profile}.{name}.{system}.refused.txt"),
                format!("test.{profile}.{name}.refused.txt"),
            ],
        );
        let results = first_expected(example, &[format!("test.{profile}.txt")]);
        let run = project.cuno(&["-q", "test", "--compiler", name, "--profile", &profile]);
        let err = run.stderr.replace("\r\n", "\n");
        let what = at(&format!("test --profile {profile}"));
        match (refused, results) {
            (Some(want), _) => {
                assert_eq!(run.code, Some(3), "{what} was not refused:\n{err}");
                assert_eq!(refusal_lines(&err), want, "{what} was refused otherwise");
            }
            (None, Some(want)) => {
                // A compiler whose coverage tools are missing is treated as
                // a missing compiler is (`support::compilers::on_missing`):
                // a failure on CI, and elsewhere unless skipping is allowed.
                // Only the missing-tool refusals (`build.rs`): another
                // refusal, such as a profile without debug information, is
                // a failure like any other.
                let first = err.lines().next().unwrap_or("");
                if run.code == Some(3)
                    && first.starts_with("error: coverage with ")
                    && (first.contains(", which is not beside ")
                        || first.contains(", which this Visual Studio does not have"))
                {
                    let ci = std::env::var_os("CI").is_some_and(|v| v == "true");
                    let allow =
                        std::env::var_os("CUNO_TEST_ALLOW_MISSING").is_some_and(|v| v == "1");
                    let missing = first;
                    assert!(
                        allow && !ci,
                        "{what}: {missing}; install the compiler's coverage tools, or set CUNO_TEST_ALLOW_MISSING=1 to skip"
                    );
                    // Written to stderr directly: `eprintln!` is captured
                    // and shown only for failing tests.
                    let _ = writeln!(std::io::stderr(), "{what}: skipped, {missing}");
                    continue;
                }
                assert_eq!(run.code, Some(0), "{what}:\n{err}");
                assert_eq!(
                    test_results(&err),
                    want,
                    "{what} reported other results:\n{err}"
                );
                // A run that reports coverage must have its report
                // expected, so a missing file cannot pass unchecked.
                let coverage = lines_starting(&err, "coverage:");
                let want = first_expected(
                    example,
                    &[
                        format!("coverage.{profile}.{name}.txt"),
                        format!("coverage.{profile}.txt"),
                    ],
                );
                match want {
                    Some(want) => {
                        assert_eq!(coverage, want, "{what} reported other coverage:\n{err}")
                    }
                    None => assert!(
                        coverage.is_empty(),
                        "{what} reported coverage and expected/ has no coverage.{profile}.txt"
                    ),
                }
            }
            (None, None) => {
                panic!("{what}: expected/ has neither test.{profile}.txt nor a refusal for {name}")
            }
        }
    }
    // An example with benchmarks runs them, and says how many were measured
    // in `expected/bench.txt`. The times are not compared: they differ
    // from run to run.
    if example.join("benches").is_dir() {
        let want = first_expected(example, &["bench.txt".to_owned()])
            .unwrap_or_else(|| panic!("{label} has benches/ and no expected/bench.txt"));
        let run = project.cuno(&["-q", "bench", "--compiler", name]);
        let err = run.stderr.replace("\r\n", "\n");
        assert_eq!(run.code, Some(0), "{}:\n{err}", at("bench"));
        assert_eq!(
            lines_starting(&err, "bench result:"),
            want,
            "{} reported other results:\n{err}",
            at("bench")
        );
    }
    for (profile, flags, dir) in PROFILES {
        let built = project.cuno(&[&["build", "--compiler", name][..], flags].concat());
        assert_eq!(built.code, Some(0), "{}: {}", at(profile), built.stderr);
        let bins = executables(&project.path().join("target").join(dir));
        assert!(!bins.is_empty(), "{}: nothing was built", at(profile));
        for bin in bins {
            let want = expected(example, &bin, name, profile).unwrap_or_else(|| {
                panic!(
                    "{}: no expected output for `{bin}` in expected/",
                    at(profile)
                )
            });
            // What the executable's PE says, where `expected/<bin>.pe.txt`
            // says what it should (`support::pe::check`). Written there
            // rather than read from Cuno.toml, so that a setting cuno
            // misreads cannot move the expectation with it.
            let pe = example.join("expected").join(format!("{bin}.pe.txt"));
            // Read on Windows alone: elsewhere the executable is no PE.
            if let Some(expectations) = std::fs::read_to_string(&pe).ok().filter(|_| cfg!(windows))
            {
                let exe = project
                    .path()
                    .join("target")
                    .join(dir)
                    .join(format!("{bin}.exe"));
                support::pe::check(&exe, compiler, &expectations, &at(profile));
                applied.insert(format!("{bin}.pe.txt"));
            }
            let args = [&["-q", "run", "--compiler", name, choose, &bin][..], flags].concat();
            let run = project.cuno(&args);
            assert_eq!(run.code, Some(0), "{} `{bin}`: {}", at(profile), run.stderr);
            assert_eq!(
                run.stdout.replace("\r\n", "\n"),
                want,
                "{} `{bin}` printed something else",
                at(profile)
            );
        }
    }
    // Every `.pe.txt` named an executable that was built and checked, so a
    // misnamed one is not silently skipped.
    assert_eq!(
        applied.into_iter().collect::<Vec<_>>(),
        pe_files,
        "{label}: a .pe.txt in expected/ names no executable built"
    );
    // Every example passes its `[lint]` (the default, where it writes none)
    // on every compiler: the code people copy lints clean wherever they
    // build it. At least one file is linted, and with this compiler's
    // commands, which `cuno lint` writes to compile_commands.json. Lint on
    // Linux comes with #613.
    if cfg!(windows) && require_llvm_tool("clang-tidy").is_some() {
        let run = project.cuno(&["lint", "--compiler", name]);
        assert!(
            run.code == Some(0)
                && run.stderr.contains(": 0 warnings, 0 errors")
                && !run.stderr.contains("Linted 0 files"),
            "{}:\n{}",
            at("lint"),
            run.stderr
        );
        assert_compiled_with(project.path(), compiler, &at("lint"));
    }
}

/// `layered-settings` turns warnings into errors in `release` only: with
/// an unused local variable added, which `warnings = "all"` reports on every
/// compiler, the `dev` build passes and the `release` build fails.
///
/// Mutation: drop `warnings-as-errors` from `[profile.release.build]`,
/// move it to `[profile.dev.build]`, or have cuno ignore the profile's
/// single values; this test fails.
#[test]
fn layered_settings_errors_on_warnings_in_release_only() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp/layered-settings");
    let main = std::fs::read_to_string(example.join("src/main.cpp")).unwrap();
    let warned = main.replace("int main() {", "int main() {\n    int unused = 1;");
    assert_ne!(warned, main, "the warning was not added");
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = copied(&example).file("src/main.cpp", &warned);
        let dev = project.cuno(&["build", "--compiler", name]);
        assert_eq!(dev.code, Some(0), "{name} dev:\n{}", dev.stderr);
        let release = project.cuno(&["build", "--release", "--compiler", name]);
        assert_ne!(release.code, Some(0), "{name} release:\n{}", release.stderr);
    }
}

/// `custom-rule`'s rule runs on the first build, not on a second one with
/// nothing changed, and again once its input changes, whose new version
/// the program then prints (the custom rules guide, under "Running only
/// on change").
///
/// Mutation: make the rule's command differ on each run, or keep the old
/// header after the input changed; this test fails.
#[test]
fn custom_rule_runs_only_when_its_input_changes() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c/custom-rule");
    let Some(&(name, _)) = COMPILERS.iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project = copied(&example);
    let rule_ran = |stderr: &str| {
        stderr
            .lines()
            .any(|l| l.contains("Running") && l.contains("config/version.h.in"))
    };
    let first = project.cuno(&["build", "-v", "--compiler", name]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert!(rule_ran(&first.stderr), "{}", first.stderr);
    let second = project.cuno(&["build", "-v", "--compiler", name]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    assert!(!rule_ran(&second.stderr), "{}", second.stderr);
    std::fs::write(
        project.path().join("config/version.h.in"),
        "#define APP_VERSION \"2.0.0\"\n",
    )
    .unwrap();
    let run = project.cuno(&["run", "-v", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(rule_ran(&run.stderr), "{}", run.stderr);
    assert_eq!(run.stdout.replace("\r\n", "\n"), "custom-rule 2.0.0\n");
}

/// `fmt-lint`'s settings take effect: with its `exclude`s removed, `cuno
/// fmt --check` names the vendored file, and `cuno lint` reports its two
/// `modernize-use-nullptr` findings as errors, which `deny` makes them
/// (the default preset reports them as warnings) and exits 1.
///
/// Mutations:
/// - drop `deny`
/// - widen either `exclude` to the whole package
/// - leave the vendored file formatted
/// - leave the vendored file free of the finding
///
/// Each of these makes this test fail.
// Windows only: it lints with `--compiler msvc`, which Linux does not
// have, and `cuno fmt` and `cuno lint` on Linux come with #613.
#[cfg(windows)]
#[test]
fn fmt_lint_settings_take_effect() {
    if require_llvm_tool("clang-format").is_none()
        || require_llvm_tool("clang-tidy").is_none()
        || !here(Compiler::Msvc)
    {
        return;
    }
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp/fmt-lint");
    let manifest = std::fs::read_to_string(example.join("Cuno.toml")).unwrap();
    let excludes: Vec<&str> = manifest
        .lines()
        .filter(|line| line.starts_with("exclude = "))
        .collect();
    assert_eq!(excludes.len(), 2, "{manifest}");
    // As its own settings have it, the package is still formatted and
    // linted outside src/vendor/: main.cpp, misformatted, is named, and is
    // the one file linted.
    let main = std::fs::read_to_string(example.join("src/main.cpp")).unwrap();
    let misformatted = copied(&example).file(
        "src/main.cpp",
        &main.replace("int main() {", "int  main()  {"),
    );
    let fmt = misformatted.cuno(&["fmt", "--check"]);
    assert!(
        fmt.code != Some(0) && fmt.stderr.contains("main.cpp"),
        "{}",
        fmt.stderr
    );
    let as_is = copied(&example).cuno(&["lint", "--compiler", "msvc"]);
    assert!(
        as_is.stderr.contains("Linted 1 file: 0 warnings, 0 errors"),
        "{}",
        as_is.stderr
    );
    let unexcluded = excludes
        .iter()
        .fold(manifest.clone(), |text, line| text.replace(line, ""));
    let project = copied(&example).file("Cuno.toml", &unexcluded);
    let fmt = project.cuno(&["fmt", "--check"]);
    let err = fmt.stderr.replace('\\', "/");
    assert!(
        fmt.code != Some(0) && err.contains("src/vendor/legacy.cpp") && !err.contains("main.cpp"),
        "{}",
        fmt.stderr
    );
    let lint = project.cuno(&["lint", "--compiler", "msvc"]);
    assert!(
        lint.code == Some(1) && lint.stderr.contains("Linted 2 files: 0 warnings, 2 errors"),
        "{}",
        lint.stderr
    );
}

/// One test per example and compiler, so the harness runs them in
/// parallel; [`every_example_has_a_test`] holds this list to `examples/`.
///
/// An entry with `ignore "<why>"` is checked the same way, by its tests
/// ignored for that reason: `cargo test` lists them so, and
/// `cargo test --test examples <test> -- --ignored` runs them. One with
/// `windows_only "<why>"` is ignored so off Windows.
macro_rules! examples {
    ($($test:ident = $dir:literal $(ignore $why:literal)? $(windows_only $only:literal)?),+ $(,)?) => {
        /// The example directories with tests of their own.
        const TESTED: &[&str] = &[$($dir),+];
        $(
            support::per_compiler! {
                /// Mutations:
                /// - make the example's source not compile
                /// - change what it prints
                /// - remove one of its expected files
                /// - break one of its tests
                /// - change what `cuno test` counts
                ///
                /// Each of these makes a test here fail, naming the compiler
                /// and the profile or `test`. Misformat a source its `[fmt]`
                /// does not exclude; the `msvc` test fails. Add a lint
                /// finding outside its `[lint] exclude`; every compiler's
                /// test fails, naming `lint`. Lint with another compiler than
                /// the test's, or check by formatting; a test here fails.
                $test = |name, compiler| check(
                    &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join($dir),
                    name,
                    compiler,
                ),
                attrs = { $(#[ignore = $why])? $(#[cfg_attr(not(windows), ignore = $only)])? },
                [
                    #[cfg(windows)] msvc = Msvc,
                    clang = Clang,
                    #[cfg(windows)] clang_cl = ClangCl,
                    #[cfg(not(target_os = "macos"))]
                    gcc = Gcc,
                    #[cfg(target_os = "macos")]
                    apple_clang = AppleClang,
                ]
            }
        )+
    };
}

examples! {
    c_std_release = "c/std-release",
    c_expect_crash = "c/expect-crash",
    c_coverage = "c/coverage",
    c_bench = "c/bench",
    cpp_bench = "cpp/bench",
    cpp_sanitizers = "cpp/sanitizers",
    cpp_test_isolation = "cpp/test-isolation",
    cpp_test_timeout = "cpp/test-timeout",
    // Fetches doctest: run by hand with --ignored.
    cpp_doctest = "cpp/doctest" ignore "fetches doctest; run with --ignored",
    c_custom_rule = "c/custom-rule",
    c_hello = "c/hello",
    c_multi_file = "c/multi-file",
    c_system_library = "c/system-library" windows_only "links shlwapi, a Windows library",
    // Fetches and builds SDL3: run by hand with --ignored.
    c_sdl3 = "c/sdl3" ignore "fetches and builds SDL3, minutes per compiler; run with --ignored",
    // Fetches and builds GLFW: run by hand with --ignored.
    c_glfw = "c/glfw" ignore "fetches and builds GLFW; run with --ignored",
    // Fetches and builds Box2D: run by hand with --ignored.
    c_box2d = "c/box2d" ignore "fetches and builds Box2D; run with --ignored",
    // Fetches stb: run by hand with --ignored.
    c_stb = "c/stb" ignore "fetches stb; run with --ignored",
    // Fetches tinygltf and stb: run by hand with --ignored.
    c_gltf = "c/gltf" ignore "fetches tinygltf and stb; run with --ignored",
    c_testing = "c/testing",
    cpp_bin_path = "cpp/bin-path",
    // Fetches glm: run by hand with --ignored.
    cpp_glm = "cpp/glm" ignore "fetches glm; run with --ignored",
    // Fetches and builds Catch2: run by hand with --ignored.
    cpp_catch2 = "cpp/catch2" ignore "fetches and builds Catch2; run with --ignored",
    // Fetches and builds GoogleTest: run by hand with --ignored.
    cpp_googletest = "cpp/googletest" ignore "fetches and builds GoogleTest; run with --ignored",
    // Fetches EnTT: run by hand with --ignored.
    cpp_entt = "cpp/entt" ignore "fetches EnTT; run with --ignored",
    // Fetches nlohmann/json: run by hand with --ignored.
    cpp_json = "cpp/json" ignore "fetches nlohmann/json; run with --ignored",
    // Fetches spdlog: run by hand with --ignored.
    cpp_logging = "cpp/logging" ignore "fetches spdlog; run with --ignored",
    // Fetches and builds GLFW and Dear ImGui, and needs Vulkan installed:
    // run by hand with --ignored.
    cpp_imgui_vulkan = "cpp/imgui-vulkan" ignore "fetches and builds GLFW and Dear ImGui, needs Vulkan; run with --ignored",
    cpp_c_in_cpp = "cpp/c-in-cpp",
    cpp_std_release = "cpp/std-release",
    cpp_fmt_lint = "cpp/fmt-lint",
    cpp_gui_subsystem = "cpp/gui-subsystem",
    cpp_hello = "cpp/hello",
    cpp_include_dirs = "cpp/include-dirs",
    cpp_layered_settings = "cpp/layered-settings",
    // Fetches and builds SDL3: run by hand with --ignored.
    cpp_sdl3 = "cpp/sdl3" ignore "fetches and builds SDL3, minutes per compiler; run with --ignored",
    cpp_libraries = "cpp/libraries",
    cpp_multi_file = "cpp/multi-file",
    cpp_per_compiler_flags = "cpp/per-compiler-flags",
    cpp_several_bins = "cpp/several-bins",
    cpp_testing = "cpp/testing",
    cpp_workspace = "cpp/workspace",
}

/// Words that speak of what cuno does not do yet. An example shows only
/// what cuno does now, so its README has none of them; what is coming
/// belongs in the guides and the roadmap. Compared without case.
const FUTURE_WORDS: [&str; 11] = [
    "planned",
    "not yet",
    "until then",
    "coming soon",
    "will be",
    "in the future",
    "later version",
    "予定",
    "未対応",
    "今後",
    "まだ",
];

/// No example's README speaks of the future: a feature that has shipped is
/// not called planned, and none is worked around until it comes (#1001).
/// Every line of every `README.md` under `examples/`, the index included, is
/// read, code included.
///
/// Mutation: write "Running this with cuno test is planned." into an
/// example's README, or drop "planned" from `FUTURE_WORDS` and keep that
/// line; this test fails, naming the file and line.
#[test]
fn no_example_readme_speaks_of_the_future() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found = Vec::new();
    let readmes = (examples().into_iter())
        .map(|example| format!("{example}/README.md"))
        .chain(["README.md".to_owned()]);
    for readme in readmes {
        let Ok(text) = std::fs::read_to_string(root.join(&readme)) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            if let Some(word) = FUTURE_WORDS.iter().find(|w| lower.contains(*w)) {
                found.push(format!("examples/{readme}:{}: `{word}`: {line}", n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "an example's README speaks of the future:\n{}",
        found.join("\n")
    );
}

/// The `(target)` of every Markdown link `[text](target)` in `text`.
fn link_targets(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let after = &rest[at + 2..];
        let Some(end) = after.find(')') else { break };
        out.push(&after[..end]);
        rest = &after[end..];
    }
    out
}

/// The headings of a Markdown `text`, without their `#`s: a `#` line
/// inside a fenced code block is code, not a heading.
fn headings(text: &str) -> impl Iterator<Item = &str> {
    let mut fenced = false;
    text.lines().filter_map(move |line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            return None;
        }
        let rest = line.strip_prefix('#')?.trim_start_matches('#');
        (!fenced).then_some(rest.strip_prefix(' ')?)
    })
}

/// The anchor GitHub gives a heading: lower case, spaces as `-`, and every
/// other character but letters, digits, `-` and `_` left out.
fn heading_anchor(heading: &str) -> String {
    (heading.trim().to_lowercase().chars())
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// `examples/README.md` links every example once, and every example it
/// links is one (`examples()` finds them, so one put in the wrong place is
/// named too).
///
/// Mutation: remove one example's line from the index, list one twice, or
/// add a line for a directory that does not exist; this test fails.
#[test]
fn the_index_lists_every_example_once() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let index = std::fs::read_to_string(root.join("README.md")).expect("examples/README.md");
    let mut linked: Vec<String> = (link_targets(&index).into_iter())
        .map(|t| t.trim_end_matches('/').to_owned())
        .collect();
    linked.sort();
    let mut twice = linked.clone();
    twice.dedup();
    assert_eq!(twice.len(), linked.len(), "listed twice: {linked:?}");
    assert_eq!(
        linked,
        examples(),
        "examples/README.md and the directories differ"
    );
}

/// Every example's README links the guide section it shows: a file under
/// `docs/en/guides/` that is there, and a heading in it with that anchor.
///
/// Mutation: point one README at `docs/en/guides/nope.md`, at an anchor no
/// heading has, or at one only a `#` comment in a code block would give, or
/// leave the link out; this test fails.
#[test]
fn every_example_readme_links_its_guide() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut wrong = Vec::new();
    for example in examples() {
        let readme = repo.join("examples").join(&example).join("README.md");
        let text = std::fs::read_to_string(&readme).unwrap_or_default();
        let guides: Vec<&str> = (link_targets(&text).into_iter())
            .filter(|t| t.starts_with("../../../docs/en/guides/"))
            .collect();
        if guides.is_empty() {
            wrong.push(format!("{example}: no link to a guide"));
        }
        for target in guides {
            let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
            let path = readme.parent().unwrap().join(file);
            let Ok(guide) = std::fs::read_to_string(&path) else {
                wrong.push(format!("{example}: {file} is not there"));
                continue;
            };
            let headed = headings(&guide).any(|h| heading_anchor(h) == anchor);
            if !anchor.is_empty() && !headed {
                wrong.push(format!("{example}: {file} has no heading #{anchor}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The anchor is GitHub's: case and punctuation go, spaces become `-`.
///
/// Mutation: keep the backticks or brackets, or keep the case; this test
/// fails.
#[test]
fn a_heading_anchor_is_github_s() {
    assert_eq!(heading_anchor("`Cuno.toml` basics"), "cunotoml-basics");
    assert_eq!(
        heading_anchor("Using an installed library (Vulkan SDK and the like)"),
        "using-an-installed-library-vulkan-sdk-and-the-like"
    );
    assert_eq!(
        heading_anchor("Rules per OS or profile"),
        "rules-per-os-or-profile"
    );
}

/// Every example under `examples/c/` and `examples/cpp/` has a test of its
/// own above, and every test names one; a directory beside `c/` and `cpp/`
/// is named as missing too.
///
/// Mutation: add an example under either language without adding it to
/// `examples!`, name one that is not there, or search one language only;
/// this test fails, naming it.
#[test]
fn every_example_has_a_test() {
    let found = examples();
    assert!(!found.is_empty(), "no examples found");
    let mut tested: Vec<&str> = TESTED.to_vec();
    tested.sort_unstable();
    assert_eq!(found, tested, "examples/ and the tests differ");
}

/// Each example sits under its package's language: `c/` for `lang = "c"`,
/// `cpp/` for C++, the default.
///
/// Mutation: put a C package under `cpp/`, or a C++ one under `c/`; this
/// test fails, naming it.
#[test]
fn each_example_sits_under_its_language() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for example in examples() {
        let Some((language, _)) = example.split_once('/') else {
            continue;
        };
        let manifest = std::fs::read_to_string(root.join(&example).join("Cuno.toml"))
            .unwrap_or_else(|e| panic!("{example}: {e}"));
        // `c-std` alone makes a C package; no example writes both keys.
        let c = manifest
            .lines()
            .any(|line| line.trim().starts_with("c-std = "));
        let want = if c { "c" } else { "cpp" };
        assert_eq!(language, want, "{example} is a {want} package");
    }
}
