//! The linker a project chooses with `[build] linker`, on Linux
//! (`docs/en/specs/build.md`, "The linker on Linux").

#![cfg(target_os = "linux")]

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::here::{self, Here};
use support::{Project, Run};

/// Where `driver` finds `ld.<name>`, or `None` when it does not: then the
/// case that needs it is skipped on this machine.
fn found(driver: &Path, name: &str) -> Option<PathBuf> {
    let out = Command::new(driver)
        .arg(format!("-print-prog-name=ld.{name}"))
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if path.is_absolute() && path.is_file() {
        return Some(path);
    }
    // GCC names only its own directories; its collect2 also searches PATH.
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(format!("ld.{name}")))
        .find(|candidate| candidate.is_file())
}

/// A program `app` using a shared library `geo`, a path dependency, with
/// `linker` written in `app`'s `[build]` and `geo` choosing another.
fn project(linker: &str) -> Project {
    Project::new()
        .file(
            "geo/Cuno.toml",
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"shared\"\n\n[build]\nlinker = \"default\"\n",
        )
        .file("geo/include/geo/geo.h", "#pragma once\nGEO_API int geo_area(int w, int h);\n")
        .file("geo/src/geo.c", "#include <geo/geo.h>\nint geo_area(int w, int h) { return w * h; }\n")
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\ngeo = {{ path = \"../geo\" }}\n\n[build]\nlinker = \"{linker}\"\n\n[profile.release]\nlto = true\n"
            ),
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <geo/geo.h>\nint main(void) { printf(\"%d\\n\", geo_area(2, 3)); return 0; }\n",
        )
}

/// cuno with `args` in the project's `app`, with the test machine's
/// compilers first on `PATH`.
fn cuno_in_app(p: &Project, here: &Here, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join("app"));
    p.run_command_with(cmd, &[("PATH", &here.path)])
}

/// The linkers named in a file's `.comment` section.
fn comment(file: &Path) -> String {
    let out = Command::new("readelf")
        .args(["-p", ".comment"])
        .arg(file)
        .output()
        .expect("readelf should start");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// With `linker = "mold"` or `"lld"`, every link of the program and of a
/// dependency's shared library gets the matching `-fuse-ld`, the root's
/// choice over the dependency's, and that linker writes the executable and
/// the library; the program runs; doctor names the linker the driver
/// found. A linker this machine does not have is skipped.
///
/// Mutations run, each making this test fail:
/// - drop `-fuse-ld` from GCC's link
/// - keep the dependency's own `linker`
/// - leave doctor's line out
#[test]
fn a_chosen_linker_links_the_program_and_its_shared_dependency() {
    let Some(here) = here::here() else { return };
    let mut ran = 0;
    for (compiler, driver) in [("gcc", &here.gcc), ("clang", &here.clang)] {
        // What each writes into `.comment`: mold its name and version, lld
        // `Linker: ` and its own (`Linker: Ubuntu LLD 18.1.3`). GNU ld
        // writes neither.
        for (linker, mark) in [("mold", "mold"), ("lld", "Linker: ")] {
            let Some(path) = found(driver, linker) else {
                continue;
            };
            ran += 1;
            let p = project(linker);
            let run = cuno_in_app(&p, &here, &["run", "--compiler", compiler, "-v"]);
            assert_eq!(run.code, Some(0), "{compiler} {linker}: {}", run.stderr);
            assert_eq!(run.stdout.trim(), "6", "{compiler} {linker}");
            let flag = format!("-fuse-ld={linker}");
            let links: Vec<&str> = (run.stderr.lines())
                .filter(|l| l.contains("Running `") && l.contains(" -o ") && !l.contains(" -c "))
                .collect();
            assert_eq!(links.len(), 2, "{compiler} {linker}: {}", run.stderr);
            for link in links {
                assert!(link.contains(&flag), "{compiler} {linker}: {link}");
            }
            let debug = p.path().join("app/target/debug");
            for file in [debug.join("app"), debug.join("libgeo.so")] {
                let shown = comment(&file);
                assert!(
                    shown.contains(mark),
                    "{compiler} {linker} {}: {shown}",
                    file.display()
                );
            }
            let doctor = cuno_in_app(&p, &here, &["doctor", "--compiler", compiler]);
            let line = format!("Using linker {linker} ");
            assert!(
                doctor.stderr.contains(&line)
                    && doctor.stderr.contains(&path.display().to_string()),
                "{compiler} {linker}: {}",
                doctor.stderr
            );
        }
    }
    // CI installs both linkers, so there every case runs.
    if std::env::var_os("CI").is_some() {
        assert_eq!(ran, 4, "mold and lld should both be found on CI");
    }
}

/// GCC's LTO with `linker = "lld"`, chosen for the release profile alone,
/// stops the release build before anything is built, with cuno's error and
/// exit code 3, not lld's, and leaves the dev build alone.
///
/// Mutations run, each making this test fail:
/// - drop the LTO check
/// - check the dev profile's settings whatever the build's
#[test]
fn lld_with_gcc_s_lto_is_refused_before_the_build() {
    let Some(here) = here::here() else { return };
    let p = project("default");
    let manifest = p.path().join("app/Cuno.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text + "\n[profile.release.build]\nlinker = \"lld\"\n",
    )
    .unwrap();
    let dev = cuno_in_app(&p, &here, &["build", "--compiler", "gcc"]);
    assert_eq!(dev.code, Some(0), "{}", dev.stderr);
    let run = cuno_in_app(&p, &here, &["build", "--compiler", "gcc", "--release"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "error: linker = \"lld\" cannot link GCC's LTO objects (lto = true in profile `release`)"
        ) && run.stderr.contains("help: set linker = \"mold\" or \"default\" for this profile, in [profile.release.build]"),
        "{}",
        run.stderr
    );
    assert!(
        !p.path().join("app/target/release/obj").exists(),
        "nothing was compiled"
    );
}

/// A workspace of `app` and `tool`, both using `geo` (a library of `kind`),
/// with `app_linker` written in `app` and `shared` in `[workspace.build]`.
fn workspace(kind: &str, app_linker: &str, shared: &str) -> Project {
    let linker = |value: &str| match value {
        "" => String::new(),
        value => format!("\n[build]\nlinker = \"{value}\"\n"),
    };
    let member = |name: &str, extra: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\ngeo = {{ path = \"../geo\" }}\n{extra}"
        )
    };
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[workspace]\nmembers = [\"app\", \"tool\", \"geo\"]\n{}",
                match shared {
                    "" => String::new(),
                    value => format!("\n[workspace.build]\nlinker = \"{value}\"\n"),
                }
            ),
        )
        .file(
            "geo/Cuno.toml",
            &format!("[package]\nname = \"geo\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"{kind}\"\n"),
        )
        .file("geo/include/geo/geo.h", "#pragma once\nGEO_API int geo_area(int w, int h);\n")
        .file("geo/src/geo.c", "#include <geo/geo.h>\nint geo_area(int w, int h) { return w * h; }\n")
        .file("app/Cuno.toml", &member("app", &linker(app_linker)))
        .file("app/src/main.c", "#include <geo/geo.h>\nint main(void) { return geo_area(2, 3) == 6 ? 0 : 1; }\n")
        .file("tool/Cuno.toml", &member("tool", ""))
        .file("tool/src/main.c", "#include <geo/geo.h>\nint main(void) { return geo_area(1, 1) == 1 ? 0 : 1; }\n")
}

/// Members built together that would link a shared library they share
/// with different linkers are refused with the setting, the members and
/// their values; a static library they share, which is not linked, is
/// not; `[workspace.build] linker` reaches every member's links
/// (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutations run, each making this test fail:
/// - leave `linker` out of the members' comparison
/// - compare it for a static library too
/// - leave `linker` out of the settings' layering, so `[workspace.build]` does not reach a member
#[test]
fn members_must_agree_on_the_linker_of_a_shared_library_they_share() {
    let Some(here) = here::here() else { return };
    let Some(_) = found(&here.gcc, "mold") else {
        return;
    };
    let build = |p: &Project| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", "gcc", "-v"]);
        p.run_command_with(cmd, &[("PATH", &here.path)])
    };
    let refused = build(&workspace("shared", "mold", ""));
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused.stderr.contains(
            "the members `app` and `tool` of the workspace both use `geo`, but would build it with `linker` mold and unset"
        ),
        "{}",
        refused.stderr
    );
    let statically = build(&workspace("static", "mold", ""));
    assert_eq!(statically.code, Some(0), "{}", statically.stderr);
    let agreed = build(&workspace("shared", "", "mold"));
    assert_eq!(agreed.code, Some(0), "{}", agreed.stderr);
    let links: Vec<&str> = (agreed.stderr.lines())
        .filter(|l| l.contains("Running `") && l.contains(" -o ") && !l.contains(" -c "))
        .collect();
    assert_eq!(links.len(), 3, "{}", agreed.stderr);
    assert!(
        links.iter().all(|l| l.contains("-fuse-ld=mold")),
        "{links:#?}"
    );
}

/// A chosen linker the driver cannot find, on `PATH` or beside it, stops
/// the build before anything compiles, with exit code 3 and the spec's
/// error and help. The machine's GCC is reached through a directory of
/// links that holds no `ld.mold`.
///
/// Mutation: drop the refusal from the build; this test fails.
#[test]
fn a_chosen_linker_that_cannot_be_found_stops_the_build() {
    let Some(here) = here::here() else { return };
    let p = project("mold");
    let bin = p.path().join("no-mold-bin");
    std::fs::create_dir(&bin).unwrap();
    for tool in ["gcc", "g++", "cc", "as", "ld", "ar"] {
        let Some(path) = std::env::split_paths(&here.path)
            .map(|dir| dir.join(tool))
            .find(|candidate| candidate.is_file())
        else {
            continue;
        };
        std::os::unix::fs::symlink(path, bin.join(tool)).unwrap();
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "gcc"])
        .current_dir(p.path().join("app"));
    let run = p.run_command_with(cmd, &[("PATH", bin.to_str().unwrap())]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: linker = \"mold\" was chosen, but gcc cannot find ld.mold")
            && run
                .stderr
                .contains("help: install mold, or set linker = \"default\""),
        "{}",
        run.stderr
    );
    assert!(
        !p.path().join("app/target/debug/obj").exists(),
        "nothing was compiled"
    );
}
