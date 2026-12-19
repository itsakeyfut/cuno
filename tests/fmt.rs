//! `cuno fmt` run as a process: what it formats, leaves, prints and exits
//! with (`docs/en/specs/commands.md`, "`cuno fmt`";
//! `docs/en/specs/dev-tools.md`, "Target files"). It needs clang-format
//! and no compiler.

mod support;

use support::Project;
use support::compilers::require_llvm_tool;

const MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

/// Unformatted C++ that clang-format rewrites.
const UGLY: &str = "int  main( ){int* p=0;return 0;}\n";

/// A package with an unformatted entry file, an excluded file, and a
/// header beside a `[[bin]] path` outside `src/`.
fn package() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}[[bin]]\nname = \"app\"\npath = \"src/main.cpp\"\n\
                 [[bin]]\nname = \"tool\"\npath = \"tools/tool.cpp\"\n\
                 [fmt]\nexclude = [\"src/third_party/**\"]\n"
            ),
        )
        .file("src/main.cpp", UGLY)
        .file("src/third_party/x.cpp", "int  x;\n")
        .file("tools/tool.cpp", "int main() { return 0; }\n")
        .file("tools/tool.hpp", "int  f( );\n")
}

/// `cuno fmt --check` writes nothing, names each unformatted file and exits
/// 1; `cuno fmt` formats those and only those, counts them, and writes
/// `.clang-format`; afterwards both find nothing to do.
///
/// Mutations:
/// - ignore `exclude`
/// - leave out the `[[bin]]` directory
/// - write under `--check`
/// - exit 0 with an unformatted file
/// - count unchanged files
///
/// Each of these makes this test fail.
#[test]
fn fmt_formats_the_package_s_code_and_check_names_what_is_not() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package();
    let root = project.path();
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();

    project.cuno(&["fmt", "--check"]).assert(
        1,
        "",
        "error: `src/main.cpp` is not formatted\n\
         error: `tools/tool.hpp` is not formatted\n\
         help: run cuno fmt to format them\n",
    );
    assert_eq!(read("src/main.cpp"), UGLY);
    assert!(!root.join(".clang-format").exists());

    project
        .cuno(&["fmt"])
        .assert(0, "", "   Formatted 2 files\n");
    assert_eq!(
        read("src/main.cpp"),
        "int main() {\n    int* p = 0;\n    return 0;\n}\n"
    );
    assert_eq!(read("tools/tool.hpp"), "int f();\n");
    assert_eq!(read("src/third_party/x.cpp"), "int  x;\n");
    assert!(root.join(".clang-format").is_file());

    project
        .cuno(&["fmt"])
        .assert(0, "", "   Formatted 0 files\n");
    project.cuno(&["fmt", "--check"]).assert(0, "", "");
    project.cuno(&["fmt", "-q"]).assert(0, "", "");
}

/// A C package's code, `.h` included, takes the C pointer side, whatever
/// `.clang-format` the root holds (`dev-tools.md`, "Target files").
///
/// Mutation: style C as C++, or format with the root's file; this test
/// fails.
#[test]
fn fmt_styles_in_the_package_s_language_from_cuno_toml() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", &format!("{MANIFEST}c-std = \"c17\"\n"))
        .file("src/main.c", "int  main(void){int* p=0;return 0;}\n")
        .file("src/util.h", "int* f(void);\n")
        .file(".clang-format", "BasedOnStyle: Google\n");
    let run = project.cuno(&["fmt"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let read = |path: &str| std::fs::read_to_string(project.path().join(path)).unwrap();
    assert_eq!(
        read("src/main.c"),
        "int main(void) {\n    int *p = 0;\n    return 0;\n}\n"
    );
    assert_eq!(read("src/util.h"), "int *f(void);\n");
    assert_eq!(read(".clang-format"), "BasedOnStyle: Google\n");
}

/// On Windows an `exclude` pattern matches without regard to case, as the
/// file system does: a pattern written `SRC/Third_Party/**` leaves
/// `src/third_party/` alone (`dev-tools.md`, "`[fmt]` / `[lint]` keys").
///
/// Mutation: hand `targets::select` a case-sensitive comparison; this test
/// fails. macOS compares names as Windows does (`toolchain.md`, "macOS").
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn exclude_matches_without_regard_to_case_on_windows_and_macos() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}[fmt]
exclude = [\"SRC/Third_Party/**\"]
"
            ),
        )
        .file(
            "src/main.cpp",
            "int main() { return 0; }
",
        )
        .file("src/third_party/x.cpp", UGLY);
    project.cuno(&["fmt", "--check"]).assert(0, "", "");
}

/// On Linux an `exclude` pattern matches with regard to case, since the
/// spec makes matching case-insensitive on Windows and macOS alone:
/// `SRC/Third_Party/**` does not leave `src/third_party/` alone
/// (`dev-tools.md`, "`[fmt]` / `[lint]` keys").
///
/// Mutation: hand `targets::select` a case-insensitive comparison on
/// Linux; this test fails.
#[cfg(target_os = "linux")]
#[test]
fn exclude_is_case_sensitive_on_linux() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!("{MANIFEST}[fmt]\nexclude = [\"SRC/Third_Party/**\"]\n"),
        )
        .file("src/main.cpp", "int main() { return 0; }\n")
        .file("src/third_party/x.cpp", UGLY);
    project.cuno(&["fmt", "--check"]).assert(
        1,
        "",
        "error: `src/third_party/x.cpp` is not formatted\n\
         help: run cuno fmt to format them\n",
    );
}

/// A source that is a link to a file is left as it is and warned about,
/// since its target may be outside the project (`dev-tools.md`, "Target
/// files"). Skipped where this account may not make file links.
///
/// Mutation: format through links; this test fails.
#[test]
fn fmt_leaves_a_link_and_says_so() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("shared.cpp");
    std::fs::write(&target, UGLY).unwrap();
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() { return 0; }\n");
    if !make_file_link(&project.path().join("src/shared.cpp"), &target) {
        eprintln!("skipped: this account cannot make file links");
        return;
    }
    project.cuno(&["fmt"]).assert(
        0,
        "",
        "warning: `src/shared.cpp` is a link; cuno fmt leaves it\n   Formatted 0 files\n",
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), UGLY);
}

/// A directory under `src/` with its own `Cuno.toml` is another package:
/// fmt names it with the build's warning and leaves its files alone
/// (`project-layout.md`, "Source collection and linking").
///
/// Mutation: stop printing the code's warnings in `cuno fmt`, or format the
/// nested package; this test fails.
#[test]
fn fmt_leaves_a_nested_package_and_says_so() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file(
            "src/main.cpp",
            "int main() { return 0; }
",
        )
        .file("src/sub/Cuno.toml", MANIFEST)
        .file("src/sub/x.cpp", UGLY);
    project.cuno(&["fmt", "--check"]).assert(
        0,
        "",
        "warning: src/sub is not built: it has its own Cuno.toml (another package)
",
    );
}

/// A temporary directory that does not exist stops fmt with the error
/// every command gives for it: what the directory was for, and how to fix
/// it (`architecture.md`, "What goes in `cuno-core`"). No source is rewritten.
///
/// Mutation: give fmt its own error again, without the help, or give
/// Linux the Windows help (`TMP` and `TEMP`); this test fails.
#[test]
fn a_missing_temporary_directory_stops_fmt_with_the_shared_help() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package();
    let temp = project.home().join("missing").join("temp");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.arg("fmt")
        .env("TEMP", &temp)
        .env("TMP", &temp)
        .env("TMPDIR", &temp);
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    let error = format!(
        "error: cannot create {}{}cuno-fmt-",
        temp.display(),
        std::path::MAIN_SEPARATOR
    );
    assert!(run.stderr.contains(&error), "{}", run.stderr);
    assert!(run.stderr.contains(" to format: "), "{}", run.stderr);
    assert!(
        run.stderr.ends_with(if cfg!(windows) {
            "help: set TMP and TEMP to a directory that exists and can be written\n"
        } else {
            "help: set TMPDIR to a directory that exists and can be written\n"
        }),
        "{}",
        run.stderr
    );
    assert_eq!(
        std::fs::read_to_string(project.path().join("src/main.cpp")).unwrap(),
        UGLY
    );
}

/// A `[fmt.clang-format]` clang-format refuses is a settings problem, exit
/// 3, before any file is formatted, and names neither a source nor a
/// scratch file (`commands.md`, "`cuno fmt`").
///
/// Mutation: format without checking the configuration first; this test
/// fails.
#[test]
fn a_refused_configuration_is_exit_3_before_formatting() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package().file(".cuno/config.toml", "");
    std::fs::write(
        project.path().join("Cuno.toml"),
        format!("{MANIFEST}[fmt.clang-format]\nBogusKey = 1\n"),
    )
    .unwrap();
    let run = project.cuno(&["fmt"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: clang-format refuses the configuration from [fmt] in Cuno.toml: "),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("BogusKey"), "{}", run.stderr);
    assert!(!run.stderr.contains("cuno-fmt-"), "{}", run.stderr);
    assert!(
        run.stderr
            .ends_with("help: correct [fmt.clang-format] in Cuno.toml\n"),
        "{}",
        run.stderr
    );
    assert_eq!(
        std::fs::read_to_string(project.path().join("src/main.cpp")).unwrap(),
        UGLY
    );
}

/// A clang-format that is not there is an environment problem, exit 3,
/// before anything is formatted.
///
/// Mutation: format without a clang-format, or exit with another code;
/// this test fails.
#[test]
fn fmt_without_clang_format_is_exit_3() {
    let project = package();
    std::fs::write(
        project.home().join("config.toml"),
        if cfg!(windows) {
            "[toolchain.paths]\nclang-format = \"C:/nope/clang-format.exe\"\n"
        } else {
            "[toolchain.paths]\nclang-format = \"/nope/clang-format\"\n"
        },
    )
    .unwrap();
    let run = project.cuno(&["fmt"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains("clang-format"), "{}", run.stderr);
    assert_eq!(
        std::fs::read_to_string(project.path().join("src/main.cpp")).unwrap(),
        UGLY
    );
}

/// The clang-format a project's `.cuno/config.toml` names is never run,
/// even by `--check`; fmt says so once and finds one as if the line were
/// not there (`manifest.md`, "A project's settings and trust").
///
/// Mutation: keep the project's tool paths in fmt, or drop the warning;
/// this test fails.
#[test]
fn fmt_runs_no_clang_format_the_project_names() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package().file(
        ".cuno/config.toml",
        "[toolchain.paths]\nclang-format = \"tools/clang-format.exe\"\n",
    );
    let run = project.cuno(&["fmt", "--check"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr.starts_with(
            "warning: cuno fmt does not run the clang-format .cuno/config.toml names; \
             it is chosen as if that line were not there\n\
             error: `src/main.cpp` is not formatted\n"
        ),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.matches("warning:").count(), 1, "{}", run.stderr);
}

/// The project naming the user's own clang-format, spelled otherwise (in
/// another case on Windows; through `..` elsewhere, where case tells files
/// apart), is not another clang-format: no warning, and that one runs.
///
/// Mutation: compare the two paths as written; this test fails.
#[test]
fn the_user_s_clang_format_spelled_otherwise_earns_no_warning() {
    let Some(tool) = require_llvm_tool("clang-format") else {
        return;
    };
    let toml = |path: &str| format!("[toolchain.paths]\nclang-format = '{path}'\n");
    let written = tool.to_string_lossy().into_owned();
    let otherwise = if cfg!(windows) {
        written.to_uppercase()
    } else {
        let dir = tool.parent().unwrap();
        dir.join("..")
            .join(dir.file_name().unwrap())
            .join(tool.file_name().unwrap())
            .to_string_lossy()
            .into_owned()
    };
    let project = package().file(".cuno/config.toml", &toml(&otherwise));
    std::fs::write(project.home().join("config.toml"), toml(&written)).unwrap();
    let run = project.cuno(&["fmt", "--check"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(!run.stderr.contains("warning:"), "{}", run.stderr);
}

/// Another LLVM tool a project names is not run by fmt either, and only a
/// clang-format earns the warning.
///
/// Mutation: drop only the project's clang-format, or warn for any tool;
/// this test fails.
#[test]
fn fmt_runs_no_llvm_tool_the_project_names_and_warns_only_for_clang_format() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package().file(
        ".cuno/config.toml",
        "[toolchain.paths]\nclang = \"tools/clang.exe\"\n",
    );
    let run = project.cuno(&["fmt", "--check"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: `src/main.cpp` is not formatted\n"),
        "{}",
        run.stderr
    );
}

/// Makes `link` a symbolic link to the file `to`; `false` where this
/// account may not make one (Windows without the right to).
#[cfg(windows)]
fn make_file_link(link: &std::path::Path, to: &std::path::Path) -> bool {
    std::os::windows::fs::symlink_file(to, link).is_ok()
}

/// Makes `link` a symbolic link to the file `to`; any account may, so it
/// always does (and panics if it cannot).
#[cfg(unix)]
fn make_file_link(link: &std::path::Path, to: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(to, link).unwrap();
    true
}

/// A `[toolchain.paths]` entry for a tool `cuno fmt` does not run is not
/// checked by it: a missing clang-tidy does not stop it
/// (docs/en/specs/toolchain.md, "Detection").
///
/// Mutation: look for every tool in `cuno fmt`; this test fails.
#[test]
fn fmt_does_not_check_the_tools_it_does_not_run() {
    if require_llvm_tool("clang-format").is_none() {
        return;
    }
    let project = package();
    let missing = project.path().join("nope").join("clang-tidy");
    std::fs::create_dir_all(project.home()).unwrap();
    std::fs::write(
        project.home().join("config.toml"),
        format!(
            "[toolchain.paths]\nclang-tidy = \"{}\"\n",
            missing.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    let run = project.cuno(&["fmt"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}
