//! `[build] linker` where the build is not for Linux: refused in `[build]`
//! by the commands that link, accepted in `[platform.linux.build]`
//! (`docs/en/specs/build.md`, "The linker on Linux").

#![cfg(not(target_os = "linux"))]

mod support;

use support::Project;

/// A program with `linker = "mold"` in `table`, `[build]` or
/// `[platform.linux.build]`.
fn project(table: &str) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[{table}]\nlinker = \"mold\"\n"
            ),
        )
        .file("src/main.cpp", "int main() { return 0; }\n")
}

/// On a target that is not Linux, `linker = "mold"` in `[build]` stops a
/// build and a release build before anything compiles, with exit code 3
/// and the spec's error and help, and doctor reports it as a problem;
/// check and lint, which link nothing, are not refused. In
/// `[platform.linux.build]` it is no error.
///
/// Mutations run, each making this test fail:
/// - check the linker only when the target is Linux
/// - read the settings of the Linux layer whatever the target
/// - drop the refusal from the build, or from doctor
/// - refuse it in check
#[test]
fn a_linker_for_linux_is_refused_elsewhere_and_accepted_in_its_platform_table() {
    let Some(compiler) = support::selectable_compilers().into_iter().next() else {
        return;
    };
    let refused = project("build");
    let error = "error: linker = \"mold\" is only for GCC and Clang on Linux";
    let help = "help: write it in [platform.linux.build]";
    for args in [&["build"][..], &["build", "--release"][..]] {
        let args: Vec<&str> = args
            .iter()
            .copied()
            .chain(["--compiler", &compiler])
            .collect();
        let run = refused.cuno(&args);
        assert_eq!(run.code, Some(3), "{args:?}: {}", run.stderr);
        assert!(
            run.stderr.contains(error) && run.stderr.contains(help),
            "{args:?}: {}",
            run.stderr
        );
        assert!(
            !refused.path().join("target/debug/obj").exists(),
            "{args:?} compiled"
        );
    }
    let doctor = refused.cuno(&["doctor", "--compiler", &compiler]);
    assert_eq!(doctor.code, Some(1), "{}", doctor.stderr);
    assert!(doctor.stderr.contains(error), "{}", doctor.stderr);
    let check = refused.cuno(&["check", "--compiler", &compiler]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);

    let accepted = project("platform.linux.build");
    let run = accepted.cuno(&["build", "--compiler", &compiler]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}
