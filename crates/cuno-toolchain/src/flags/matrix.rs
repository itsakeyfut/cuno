//! The flags that hardening, the sanitizers and incremental linking give, in
//! every cell of compiler × target × output × profile × setting, held
//! against `matrix.txt`. A change to one cell shows which others moved, in
//! the file's diff, where a test that names a few cases would miss them.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::compiler::CompilerKind;
    use crate::flags::{
        BuildSettings, CompileInput, Hardening, Lang, LibraryKind, LinkInput, Linked, Linker, Mode,
        OptLevel, ProfileSettings, Runtime, Sanitizer, Sanitizers, Standard, Subsystem, Warnings,
        compile_flags, link_args, links_incrementally, sanitizer_refusal,
    };
    use crate::{HostOs, Target, Version};

    /// What a cell builds.
    #[derive(Clone, Copy)]
    enum Output {
        Executable,
        Shared,
        Static,
    }

    /// The setting a cell turns on, over the defaults.
    #[derive(Clone, Copy)]
    enum Setting {
        Plain,
        Hardening,
        Sanitize(Sanitizer),
    }

    /// Every compiler on each target it builds for.
    fn compilers() -> Vec<(HostOs, CompilerKind)> {
        vec![
            (HostOs::Windows, CompilerKind::Msvc),
            (HostOs::Windows, CompilerKind::ClangCl),
            (HostOs::Windows, CompilerKind::Clang),
            (HostOs::Windows, CompilerKind::Gcc),
            (HostOs::Linux, CompilerKind::Gcc),
            (HostOs::Linux, CompilerKind::Clang),
            (HostOs::Macos, CompilerKind::AppleClang),
            (HostOs::Macos, CompilerKind::Clang),
        ]
    }

    /// The built-in profiles' defaults (`docs/en/specs/build.md`,
    /// "Profiles").
    fn profiles() -> [(&'static str, ProfileSettings); 2] {
        let profile = |opt_level, debug| ProfileSettings {
            opt_level,
            debug_info: debug,
            debug_assertions: debug,
            lto: false,
            sanitize: Sanitizers::default(),
            coverage: false,
        };
        [
            ("dev", profile(OptLevel::O0, true)),
            ("release", profile(OptLevel::O3, false)),
        ]
    }

    fn settings() -> Vec<(&'static str, Setting)> {
        vec![
            ("none", Setting::Plain),
            ("hardening", Setting::Hardening),
            ("address", Setting::Sanitize(Sanitizer::Address)),
            ("undefined", Setting::Sanitize(Sanitizer::Undefined)),
            ("thread", Setting::Sanitize(Sanitizer::Thread)),
        ]
    }

    /// `[build]`'s defaults (`docs/en/specs/manifest.md`, "`[build]`").
    fn build() -> BuildSettings {
        BuildSettings {
            warnings: Warnings::All,
            warnings_as_errors: false,
            hardening: Hardening::None,
            defines: vec![],
            include_dirs: vec![],
            links: vec![],
            lib_dirs: vec![],
            link_flags: vec![],
            flags: vec![],
            runtime: Runtime::Dynamic,
            linker: Linker::Default,
            exceptions: true,
            rtti: true,
        }
    }

    /// One cell's block: its name, then its compile and link arguments and
    /// whether it links incrementally, or why the setting is refused.
    fn cell(
        host: HostOs,
        kind: CompilerKind,
        output: (&str, Output),
        profile: (&str, &ProfileSettings),
        setting: (&str, Setting),
    ) -> String {
        let target = Target::native(host).unwrap();
        let mut build = build();
        let mut profile_settings = *profile.1;
        match setting.1 {
            Setting::Plain => {}
            Setting::Hardening => build.hardening = Hardening::Standard,
            Setting::Sanitize(s) => profile_settings.sanitize.insert(s),
        }
        let name = format!(
            "== {} {} {} {} {}",
            match host {
                HostOs::Windows => "windows",
                HostOs::Linux => "linux",
                HostOs::Macos => "macos",
                HostOs::Other(_) => "other",
            },
            kind.name(),
            output.0,
            profile.0,
            setting.0
        );
        if let Some(refused) =
            sanitizer_refusal(kind, target, profile_settings.sanitize, build.runtime, true)
        {
            return format!("{name}\nrefused: {refused:?}\n");
        }
        let library = match output.1 {
            Output::Executable => None,
            Output::Shared => Some(LibraryKind::Shared),
            Output::Static => Some(LibraryKind::Static),
        };
        let shown = |args: Vec<std::ffi::OsString>| -> String {
            (args.iter())
                .map(|a| a.to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let compile = shown(compile_flags(&CompileInput {
            kind,
            target,
            lang: Lang::Cxx,
            standard: Standard::Cxx20,
            build: &build,
            profile: &profile_settings,
            include_dirs: &[],
            system_include_dirs: &[],
            test: false,
            library,
            mode: Mode::Compile,
        }));
        let mut text = format!("{name}\ncompile: {compile}\n");
        let linked = match output.1 {
            Output::Executable => Some(Linked::Executable {
                subsystem: Subsystem::Console,
                of_shared: false,
                libraries_at: "",
            }),
            Output::Shared => Some(Linked::Shared {
                import: Some(Path::new("lib/app.lib")),
                pdb: Some(Path::new("lib/app.pdb")),
            }),
            Output::Static => None,
        };
        if let Some(output) = linked {
            let input = LinkInput {
                kind,
                target,
                version: Version::find_in("16.0.0").unwrap(),
                build: &build,
                profile: &profile_settings,
                output,
                cxx: true,
                lto_object: Path::new("obj/app.lto.o"),
                run_dirs: &[],
                // Where the build finds the sanitizer runtime it links
                // (`SanitizerSetup::driver_link_dir`): only the links that
                // read it (Windows clang's, Linux clang's) change with it.
                sanitizer_dir: Some(Path::new("sanitizer")),
                coverage: false,
            };
            let link = shown(link_args(
                &input,
                &[PathBuf::from("obj/main.o")],
                Path::new("out/app"),
            ));
            let incremental = if links_incrementally(&input) {
                "yes"
            } else {
                "no"
            };
            text.push_str(&format!("link: {link}\nincremental: {incremental}\n"));
        }
        text
    }

    /// Every cell, in a fixed order, one block each.
    fn cells() -> Vec<String> {
        let mut out = Vec::new();
        for (host, kind) in compilers() {
            for output in [
                ("executable", Output::Executable),
                ("shared", Output::Shared),
                ("static", Output::Static),
            ] {
                for (profile, settings_of) in &profiles() {
                    for setting in settings() {
                        out.push(cell(host, kind, output, (profile, settings_of), setting));
                    }
                }
            }
        }
        out
    }

    /// The blocks of `expected` that `computed` does not hold as written,
    /// each named with what it is now: every difference, not the first.
    fn differences(expected: &str, computed: &[String]) -> Vec<String> {
        let blocks: Vec<&str> = (expected.split("\n== "))
            .map(|b| b.strip_prefix("== ").unwrap_or(b))
            .filter(|b| !b.is_empty())
            .collect();
        let mut out = Vec::new();
        for now in computed {
            let now_body = now.strip_prefix("== ").unwrap_or(now);
            let header = now_body.lines().next().unwrap_or_default();
            match (blocks.iter()).find(|b| b.lines().next() == Some(header)) {
                Some(was) if was.trim_end() == now_body.trim_end() => {}
                Some(was) => out.push(format!("{header}\n  expected:\n{was}\n  now:\n{now_body}")),
                None => out.push(format!("{header}\n  not in the file; now:\n{now_body}")),
            }
        }
        for was in &blocks {
            let header = was.lines().next().unwrap_or_default();
            let kept = (computed.iter())
                .any(|c| c.strip_prefix("== ").unwrap_or(c).lines().next() == Some(header));
            if !kept {
                out.push(format!("{header}\n  in the file, no longer a cell"));
            }
        }
        out
    }

    /// The compile and link arguments of every cell are those written in
    /// `matrix.txt` (`docs/en/specs/build.md`, "Hardening", "Sanitizers",
    /// "Incremental linking"). After a change that means to move flags,
    /// rewrite the file with `CUNO_BLESS=1 cargo test -p cuno-toolchain
    /// matrix`, and read its diff: every cell that moved is in it, and a
    /// rewrite accepted unread makes a wrong flag the expected one.
    ///
    /// Mutations, each failing this test with the cells that moved:
    /// - give `_FORTIFY_SOURCE` at `-O0`
    /// - link MSVC incrementally under AddressSanitizer
    /// - drop `-fstack-protector-strong` from Linux clang
    /// - drop `-shared-libsan` from Linux clang's sanitizer link
    /// - write a cell twice in the file
    #[test]
    fn the_flags_of_every_cell_are_as_written() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/flags/matrix.txt");
        let computed = cells();
        let written = computed.concat();
        if std::env::var_os("CUNO_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(&file, &written).unwrap();
            return;
        }
        let expected = std::fs::read_to_string(&file).unwrap_or_default();
        // The file as a whole, so a cell written twice, out of order or
        // with lines added passes no more than a changed one; the cells
        // that differ name what moved.
        if expected != written {
            let found = differences(&expected, &computed);
            panic!(
                "{} differs from the flags computed now; {} cells differ:\n\n{}",
                file.display(),
                found.len(),
                if found.is_empty() {
                    "(each cell is as written; the file's order or spacing is not)".to_owned()
                } else {
                    found.join("\n\n")
                }
            );
        }
    }

    /// Every cell that differs is named, a changed one, a new one and one
    /// the file holds that is no longer a cell; an unchanged one is not.
    ///
    /// Mutation: stop at the first difference, or leave out the file's
    /// cells that are no longer computed; this test fails.
    #[test]
    fn a_difference_names_every_cell_that_moved() {
        let expected = "== a\ncompile: x\n== b\ncompile: y\n== gone\ncompile: z\n";
        let computed = vec![
            "== a\ncompile: x\n".to_owned(),
            "== b\ncompile: y2\n".to_owned(),
            "== new\ncompile: w\n".to_owned(),
        ];
        let found = differences(expected, &computed);
        let headers: Vec<&str> = found.iter().map(|d| d.lines().next().unwrap()).collect();
        assert_eq!(headers, ["b", "new", "gone"], "{found:#?}");
    }
}
