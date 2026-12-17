//! A compile as the Clang-based tools read it: compile_commands.json, which
//! clangd and `cuno lint` read, and `cuno doctor`'s clang-tidy check, which
//! checks what `cuno lint` will run. Both build the command here: only
//! [`for_clang_tools`] makes a [`ToolCommand`], so the two cannot drift
//! apart and give a tool different arguments, as they once did (`docs/en/specs/
//! build.md`, "Output"; `docs/en/specs/toolchain.md`, "Minimum compiler
//! versions").

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::Standard;
use super::compile::{std_flag, target_switch};
use crate::compiler::{CompilerKind, Family, Syntax};
use crate::select::Selected;
use crate::{Target, TargetOs, Version};

/// What a Clang-based tool is told about the compiler a build ran with,
/// besides its arguments.
#[derive(Clone, Copy, Debug)]
pub struct ToolContext<'a> {
    /// The compiler.
    pub kind: CompilerKind,
    /// What the build compiles for, which decides the target a tool is
    /// told where the command does not name it.
    pub target: Target,
    /// The resolved `INCLUDE`, in order (`Prepared::include_dirs`).
    pub include: &'a [PathBuf],
    /// The cl version of the MSVC toolset, whose `_MSC_VER` the build sees;
    /// `None` without a toolset, when no version is written.
    pub msvc: Option<&'a Version>,
    /// GCC's version, whose `__GNUC__` the build sees, for GCC on Windows;
    /// `None` otherwise ([`ToolContext::of`]).
    pub gnuc: Option<&'a Version>,
}

impl<'a> ToolContext<'a> {
    /// What a tool is told about `selected` building for `target`, whose
    /// environment gives `include` (`Prepared::include_dirs`). Which
    /// versions the build sees, and through which macro, are read from
    /// `selected` here, once for every caller: a tool told the wrong one
    /// analyses other code than the build compiles.
    ///
    /// On Windows a tool is told `include`: an MSVC toolset's headers are
    /// in an environment the tool may not run in, and MinGW's are where a
    /// tool reading for the MSVC ABI would not look. On Linux a `clang` or
    /// `gcc` command is given no include directories, and GCC's version is
    /// not written (`docs/en/specs/build.md`, "Output"). The tool finds the
    /// system headers as the Clang driver does. The driver's own list (which
    /// the build still records, to notice a header appearing) would put the
    /// driver's builtin headers behind the tool's. Claiming GCC's version
    /// makes clang read glibc's and libstdc++'s headers as GCC does, which it
    /// cannot (`__malloc__` with arguments in `<stdio.h>`).
    pub fn of(selected: &'a Selected, include: &'a [PathBuf], target: Target) -> ToolContext<'a> {
        let (include, gnuc) = match (target.os(), selected.kind.family()) {
            (TargetOs::Windows, Family::Gnu) => (include, Some(&selected.version)),
            (TargetOs::Windows, Family::Msvc | Family::Llvm)
            | (TargetOs::Linux | TargetOs::Macos, Family::Msvc) => (include, None),
            // macOS as Linux: the tool finds the SDK's headers as the
            // driver does, from the SDK the command names (`-isysroot`).
            (TargetOs::Linux | TargetOs::Macos, Family::Llvm | Family::Gnu) => (&[][..], None),
        };
        ToolContext {
            kind: selected.kind,
            target,
            include,
            msvc: selected.msvc.as_ref().map(|toolset| &toolset.cl_version),
            gnuc,
        }
    }
}

/// One compile as a Clang-based tool reads it. Only [`for_clang_tools`]
/// makes one, so compile_commands.json and doctor's check cannot build it
/// differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCommand {
    args: Vec<OsString>,
    kind: CompilerKind,
    target: Target,
}

impl ToolCommand {
    /// The arguments after the compiler's program, as compile_commands.json
    /// writes them: a tool there learns from the program which driver and
    /// target to read them as. Given after `--` instead, they need
    /// [`ToolCommand::after_double_dash`].
    pub fn args(&self) -> &[OsString] {
        &self.args
    }

    /// The arguments as given after `--`, where there is no program. A
    /// cl-style command is read as clang-cl's only with `--driver-mode=cl`,
    /// and cl's own flags name no target, so an MSVC command gets the target
    /// it builds for, where there is one ([`triple`](crate::triple)). An LLVM
    /// driver's flags already name it. The source is among the arguments; a
    /// caller that gives the tool the source before `--` must leave it out
    /// here, or the tool gets it twice.
    pub fn after_double_dash(&self) -> Vec<OsString> {
        let mut out = Vec::new();
        match self.kind.syntax() {
            Syntax::Cl => out.push("--driver-mode=cl".into()),
            Syntax::Gnu => {}
        }
        match self.kind.family() {
            Family::Msvc => out.extend(target_switch(self.target, self.kind).map(OsString::from)),
            // GCC's is in the command itself (`for_clang_tools`).
            Family::Llvm | Family::Gnu => {}
        }
        out.extend(self.args.iter().cloned());
        out
    }
}

/// `args`, a compile's arguments for `context.kind` from
/// [`compile_args`](super::compile_args), rewritten so that the Clang-based
/// tools analyse what the compiler builds:
/// - `/c` is written `-c`. For cl, a standard switch clang-cl does not
///   know is written as clang-cl's own, and `/GL` is left out.
/// - `INCLUDE` goes after the tool's own headers (`/imsvc`, or for clang
///   `-nostdlibinc` and then `-idirafter`, since clang would otherwise
///   search the environment's headers first). It is written before the
///   compile's arguments, so a user's own `-idirafter` is searched after
///   it, as in the build.
/// - The MSVC version is added, so a tool run anywhere sees what the
///   build saw.
///
/// The reasons for each are in `docs/en/specs/build.md`, "Output".
pub fn for_clang_tools(context: ToolContext<'_>, args: &[OsString]) -> ToolCommand {
    let kind = context.kind;
    let mut include: Vec<OsString> = Vec::new();
    match kind.syntax() {
        Syntax::Gnu if !context.include.is_empty() => include.push("-nostdlibinc".into()),
        Syntax::Gnu | Syntax::Cl => {}
    }
    for dir in context.include {
        match kind.syntax() {
            Syntax::Cl => {
                let mut arg = OsString::from("/imsvc");
                arg.push(dir);
                include.push(arg);
            }
            Syntax::Gnu => {
                include.push("-idirafter".into());
                include.push(dir.into());
            }
        }
    }
    let mut out = args.to_vec();
    match kind.syntax() {
        Syntax::Cl => {
            for arg in &mut out {
                if arg == "/c" {
                    *arg = "-c".into();
                }
            }
        }
        Syntax::Gnu => {}
    }
    match kind {
        CompilerKind::Msvc => {
            out.retain(|arg| arg != "/GL");
            for arg in &mut out {
                let same = Standard::ALL
                    .iter()
                    .find(|(standard, _)| *arg == std_flag(CompilerKind::Msvc, *standard));
                if let Some((standard, _)) = same {
                    *arg = std_flag(CompilerKind::ClangCl, *standard).into();
                }
            }
        }
        CompilerKind::ClangCl
        | CompilerKind::Clang
        | CompilerKind::Gcc
        | CompilerKind::AppleClang => {}
    }
    // A tool reading `gcc`'s command learns no target from its name, and
    // on Windows would otherwise read MinGW's headers as the MSVC ABI's
    // (build.md, "Output"). On Linux no target is named: the tool's default
    // is GCC's.
    match kind.family() {
        Family::Gnu => {
            if let Some(switch) = target_switch(context.target, kind) {
                include.insert(0, switch.into());
            }
        }
        Family::Msvc | Family::Llvm => {}
    }
    out.splice(0..0, include);
    if let Some(version) = context.msvc {
        out.push(format!("-fms-compatibility-version={version}").into());
    }
    // Clang otherwise claims GCC 4.2.1, and `#if __GNUC__ >= 10` would
    // evaluate differently than in the build.
    if let Some(version) = context.gnuc {
        out.push(format!("-fgnuc-version={version}").into());
    }
    ToolCommand {
        args: out,
        kind,
        target: context.target,
    }
}

/// The directories of an `INCLUDE` value, in order. An empty entry (`a;;b`,
/// or a trailing `;`) names no directory and is left out, rather than
/// written as an empty include directory.
pub(crate) fn include_dirs(include: Option<&OsStr>) -> Vec<PathBuf> {
    include
        .map(|dirs| {
            std::env::split_paths(dirs)
                .filter(|dir| !dir.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each compiler's tools are told the version macros its builds see,
    /// read from the selection: GCC's version as `__GNUC__`, and the cl
    /// version of the toolset a compiler builds with as `_MSC_VER`. Every
    /// kind is tested, with and without a toolset.
    ///
    /// Mutation: give GCC no version, or give a compiler other than GCC
    /// one, or drop or misread the toolset's version; this test fails.
    #[test]
    fn each_compiler_s_tools_are_told_the_versions_its_builds_see() {
        use crate::msvc::MsvcToolset;
        use crate::select::Source;
        let version = Version::find_in("16.2.0").unwrap();
        let cl = Version::find_in("19.44.35207").unwrap();
        for kind in CompilerKind::ALL {
            for with_toolset in [false, true] {
                let selected = Selected {
                    kind,
                    executable: PathBuf::from("C:/bin/cc.exe"),
                    version,
                    msvc: with_toolset.then(|| MsvcToolset {
                        dir: PathBuf::from("C:/VS/VC/Tools/MSVC/14.44.35207"),
                        cl_version: cl,
                    }),
                    source: Source::CommandLine,
                };
                let context = ToolContext::of(&selected, &[], windows());
                let what = format!("{} with_toolset={with_toolset}", kind.name());
                assert_eq!(context.kind, kind, "{what}");
                assert_eq!(
                    context.gnuc.map(ToString::to_string),
                    (kind == CompilerKind::Gcc).then(|| "16.2.0".to_owned()),
                    "{what}"
                );
                assert_eq!(
                    context.msvc.map(ToString::to_string),
                    with_toolset.then(|| "19.44.35207".to_owned()),
                    "{what}"
                );
            }
        }
    }

    fn windows() -> Target {
        Target::native(crate::HostOs::Windows).unwrap()
    }

    fn linux() -> Target {
        Target::native(crate::HostOs::Linux).unwrap()
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// The include directories come after the tool's own headers, in the
    /// form each driver reads, clang's alone with `-nostdlibinc` so the
    /// environment's are not searched first, then the MSVC version when
    /// there is a toolset (`docs/en/specs/build.md`, "Output").
    ///
    /// Mutations:
    /// - give clang `/imsvc` or `-isystem`
    /// - give a cl-style driver `-idirafter` or `-nostdlibinc`
    /// - leave `-nostdlibinc` out for clang, or give it without include
    ///   directories
    /// - drop a directory
    /// - change their order
    /// - write them after the compile's arguments (a user's `-idirafter` is
    ///   then searched first)
    /// - leave out the version, or add one without a toolset
    ///
    /// Each makes this test fail.
    #[test]
    fn include_and_version_follow_the_driver() {
        let include = [
            PathBuf::from("C:/sdk/ucrt"),
            PathBuf::from("C:/msvc/include"),
        ];
        let version = Version::find_in("19.52.37029").unwrap();
        let context = |kind, msvc| ToolContext {
            kind,
            target: windows(),
            include: &include,
            msvc,
            gnuc: None,
        };
        let args = os(&["-c", "a.cpp"]);
        for kind in [CompilerKind::Msvc, CompilerKind::ClangCl] {
            assert_eq!(
                strings(for_clang_tools(context(kind, Some(&version)), &args).args()),
                [
                    "/imsvcC:/sdk/ucrt",
                    "/imsvcC:/msvc/include",
                    "-c",
                    "a.cpp",
                    "-fms-compatibility-version=19.52.37029"
                ],
                "{kind:?}"
            );
        }
        assert_eq!(
            strings(for_clang_tools(context(CompilerKind::Clang, None), &args).args()),
            [
                "-nostdlibinc",
                "-idirafter",
                "C:/sdk/ucrt",
                "-idirafter",
                "C:/msvc/include",
                "-c",
                "a.cpp"
            ]
        );
        // A user's own `-idirafter` in the compile's arguments stays after
        // the toolset's, as the build searches it.
        let user = os(&["-idirafter", "extra", "-c", "a.cpp"]);
        assert_eq!(
            strings(for_clang_tools(context(CompilerKind::Clang, None), &user).args()),
            [
                "-nostdlibinc",
                "-idirafter",
                "C:/sdk/ucrt",
                "-idirafter",
                "C:/msvc/include",
                "-idirafter",
                "extra",
                "-c",
                "a.cpp"
            ]
        );
        let none = ToolContext {
            kind: CompilerKind::Clang,
            target: windows(),
            include: &[],
            msvc: None,
            gnuc: None,
        };
        assert_eq!(
            strings(for_clang_tools(none, &args).args()),
            ["-c", "a.cpp"]
        );
    }

    /// Mutation: keep cl's `/c`, `/std:c++23`, `/std:clatest` or `/GL`, or
    /// rewrite them for clang-cl, which takes its own; this test fails.
    #[test]
    fn a_cl_command_is_rewritten_as_clang_cl_reads_it() {
        let context = |kind| ToolContext {
            kind,
            target: windows(),
            include: &[],
            msvc: None,
            gnuc: None,
        };
        for (switch, as_clang_cl) in [
            ("/std:c++23", "/clang:-std=c++23"),
            ("/std:clatest", "/clang:-std=c2x"),
            ("/std:c++20", "/std:c++20"),
        ] {
            let args = os(&["/c", switch, "/GL", "a.cpp"]);
            assert_eq!(
                strings(for_clang_tools(context(CompilerKind::Msvc), &args).args()),
                ["-c", as_clang_cl, "a.cpp"],
                "{switch}"
            );
        }
        let args = os(&["/c", "/clang:-std=c++23", "a.cpp"]);
        assert_eq!(
            strings(for_clang_tools(context(CompilerKind::ClangCl), &args).args()),
            ["-c", "/clang:-std=c++23", "a.cpp"]
        );
    }

    /// After `--`, a cl-style command is read as clang-cl's, and an MSVC
    /// command gets its target named; a clang command already names its own
    /// (`docs/en/specs/toolchain.md`, "Minimum compiler versions").
    ///
    /// Mutations:
    /// - leave out `--driver-mode=cl` for MSVC or clang-cl
    /// - give `--driver-mode=cl` to clang
    /// - leave out the target for MSVC, or add it for an LLVM driver
    /// - put them after the arguments
    ///
    /// Each makes this test fail.
    #[test]
    fn after_double_dash_names_the_driver_and_target_a_program_would() {
        let expected: [(CompilerKind, &[&str]); 4] = [
            (
                CompilerKind::Msvc,
                &["--driver-mode=cl", "--target=x86_64-pc-windows-msvc", "-c"],
            ),
            (CompilerKind::ClangCl, &["--driver-mode=cl", "-c"]),
            (CompilerKind::Clang, &["-c"]),
            // GCC's target is in its command, once.
            (CompilerKind::Gcc, &["--target=x86_64-w64-mingw32", "-c"]),
        ];
        for (kind, want) in expected {
            let context = ToolContext {
                kind,
                target: windows(),
                include: &[],
                msvc: None,
                gnuc: None,
            };
            let command = for_clang_tools(context, &os(&["-c"]));
            assert_eq!(strings(&command.after_double_dash()), want, "{kind:?}");
        }
    }

    /// GCC's command names its target, MinGW-w64, before its include
    /// directories, which are written as clang's are, and GCC's version
    /// after: a tool reading `gcc` learns no target from the name and would
    /// read MinGW's headers as the MSVC ABI's, and would claim GCC 4.2.1
    /// (`docs/en/specs/build.md`, "Output").
    ///
    /// Mutations:
    /// - leave the target out
    /// - leave the version out
    /// - write the target for another driver
    /// - write GCC's directories in another form than clang's
    ///
    /// Each makes this test fail.
    #[test]
    fn gcc_s_command_names_its_target() {
        let include = [PathBuf::from("C:/m/include")];
        let gcc = Version::find_in("16.2.0").unwrap();
        let context = |kind| ToolContext {
            kind,
            target: windows(),
            include: &include,
            msvc: None,
            gnuc: (kind == CompilerKind::Gcc).then_some(&gcc),
        };
        let args = os(&["-c", "a.c"]);
        assert_eq!(
            strings(for_clang_tools(context(CompilerKind::Gcc), &args).args()),
            [
                "--target=x86_64-w64-mingw32",
                "-nostdlibinc",
                "-idirafter",
                "C:/m/include",
                "-c",
                "a.c",
                "-fgnuc-version=16.2.0"
            ]
        );
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::ClangCl,
            CompilerKind::Clang,
        ] {
            let args = strings(for_clang_tools(context(kind), &args).args());
            assert!(
                !args.iter().any(|a| a.contains("mingw32")),
                "{kind:?} {args:?}"
            );
        }
    }

    /// On Linux a `gcc` or `clang` command is written as the build ran it,
    /// and nothing more: no target, no include directories and no
    /// `-nostdlibinc`, whatever the environment gave, and no
    /// `-fgnuc-version`, so clang finds GCC's headers itself and reads them
    /// as clang; cl gets no target after `--`. On Windows every compiler's
    /// command carries its include directories, and GCC's its version.
    ///
    /// Mutation: write the include list for a Linux GCC (or a Linux Clang),
    /// write GCC's version or any target on Linux, or drop the include
    /// directories on Windows; this test fails.
    #[test]
    fn a_linux_command_is_written_as_the_build_ran_it() {
        use crate::select::Source;
        let include = [
            PathBuf::from("/usr/include/c++/13"),
            PathBuf::from("/usr/include"),
        ];
        for kind in CompilerKind::ALL {
            let selected = Selected {
                kind,
                executable: PathBuf::from("/usr/bin/cc"),
                version: Version::find_in("13.3.0").unwrap(),
                msvc: None,
                source: Source::CommandLine,
            };
            let on_windows = ToolContext::of(&selected, &include, windows());
            assert_eq!(on_windows.include, include, "{kind:?}");
            assert_eq!(
                on_windows.gnuc.is_some(),
                kind == CompilerKind::Gcc,
                "{kind:?}"
            );
            let context = ToolContext::of(&selected, &include, linux());
            let command = for_clang_tools(context, &os(&["-c", "a.c"]));
            match kind.syntax() {
                Syntax::Gnu => {
                    assert_eq!(strings(command.args()), ["-c", "a.c"], "{kind:?}");
                    assert_eq!(
                        strings(&command.after_double_dash()),
                        ["-c", "a.c"],
                        "{kind:?}"
                    );
                }
                Syntax::Cl => {
                    let after = strings(&command.after_double_dash());
                    assert_eq!(after[0], "--driver-mode=cl", "{kind:?}");
                    assert!(
                        !after.iter().any(|a| a.starts_with("--target")),
                        "{after:?}"
                    );
                }
            }
        }
    }

    /// An `INCLUDE` value, joined with the host's separator, is read back
    /// in order without its empty entries.
    ///
    /// Mutation: keep an empty entry, or change the order; this test fails.
    #[test]
    fn include_dirs_keep_the_order_and_drop_empty_entries() {
        let value = std::env::join_paths(["inc_a", "", "inc_b", ""]).unwrap();
        assert_eq!(
            include_dirs(Some(&value)),
            [PathBuf::from("inc_a"), PathBuf::from("inc_b")]
        );
        assert!(include_dirs(None).is_empty());
    }
}
