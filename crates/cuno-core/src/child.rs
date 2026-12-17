//! Which variables of cuno's own environment each program cuno runs does
//! not inherit, decided for every kind of program in one `match`
//! (`docs/en/specs/architecture.md`, "What goes in `cuno-core`", its
//! "Environment of a child program" row). A new kind does not compile until
//! its variables are decided.
//!
//! What a caller *sets* for a program (`GIT_TERMINAL_PROMPT`, `LC_ALL` for a
//! compiler whose output cuno reads, a toolset's `INCLUDE`) stays with the
//! caller: that is how cuno drives the program, not what it must not
//! inherit.

use crate::Env;

/// A kind of program cuno runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// A compiler or linker, in the build and in its detection alike.
    Compiler,
    /// CMake building a recipe. It loses what a compiler loses, since CMake
    /// runs the compilers, and also what CMake itself reads. The caller passes
    /// the compiler's prepared environment; what preparing it set (a
    /// toolset's `INCLUDE`, `SDKROOT`) must survive this, which
    /// cuno-toolchain's tests hold.
    Cmake,
    /// git, for every Git operation.
    Git,
    /// `tar`, extracting a download or cuno's own archive.
    Tar,
    /// Info-ZIP's `unzip`, extracting a `.zip` off Windows.
    Unzip,
}

/// The environment a child runs with, and the variables that were set and
/// left out that cuno warns about.
#[derive(Clone, Debug)]
pub struct ChildEnv {
    /// `env` with the variables `child` must not inherit removed.
    pub env: Env,
    /// The left-out variables that were set and are warned about, in the
    /// order [`Child::warned`] lists them.
    pub ignored: Vec<&'static str>,
}

impl Child {
    /// The variables left out for this kind and warned about when set.
    pub fn warned(self) -> &'static [&'static str] {
        match self {
            Child::Compiler => TOOL_OPTION_VARIABLES,
            Child::Cmake | Child::Git | Child::Tar | Child::Unzip => &[],
        }
    }

    /// The variables left out for this kind without a warning, by name;
    /// CMake also loses the families [`package_search`] names.
    fn silent(self) -> &'static [&'static str] {
        match self {
            Child::Compiler => DEVELOPER_PROMPT_VARIABLES,
            Child::Cmake => CMAKE_READS,
            Child::Git => REPOSITORY_VARIABLES,
            Child::Tar => TAR_VARIABLES,
            Child::Unzip => UNZIP_VARIABLES,
        }
    }
}

/// `env` as `child` is run with it.
pub fn child_env(env: &Env, child: Child) -> ChildEnv {
    let ignored: Vec<&'static str> = child
        .warned()
        .iter()
        .copied()
        .filter(|name| env.get(name).is_some())
        .collect();
    let env = match child {
        Child::Cmake => {
            let env = child_env(env, Child::Compiler).env;
            let named: Vec<String> = env
                .vars()
                .filter_map(|(name, _)| name.to_str())
                .filter(|name| package_search(&name.to_ascii_uppercase()))
                .map(str::to_owned)
                .collect();
            let names: Vec<&str> = named
                .iter()
                .map(String::as_str)
                .chain(CMAKE_READS.iter().copied())
                .collect();
            env.without(&names)
        }
        Child::Compiler | Child::Git | Child::Tar | Child::Unzip => {
            env.without(child.warned()).without(child.silent())
        }
    };
    ChildEnv { env, ignored }
}

/// Variables compilers and linkers read options or include paths from by
/// themselves, which would add flags no command line shows
/// (`docs/en/specs/toolchain.md`, "How it is resolved").
const TOOL_OPTION_VARIABLES: &[&str] = &[
    "CL",
    "_CL_",
    "LINK",
    "_LINK_",
    // Edits clang and clang-cl make to their own command line.
    "CCC_OVERRIDE_OPTIONS",
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    // GCC's: where its linker finds libraries and it finds its own
    // programs, and a second dependency file it would write.
    "LIBRARY_PATH",
    "GCC_EXEC_PREFIX",
    "COMPILER_PATH",
    "DEPENDENCIES_OUTPUT",
    "SUNPRO_DEPENDENCIES",
    // GCC's: compiles each file twice, adding `-fcompare-debug`.
    "GCC_COMPARE_DEBUG",
];

/// What a Developer Command Prompt sets that clang and clang-cl read to find
/// a toolset and a linker: left in place, a prompt for another Visual Studio
/// would win over the toolset cuno chose (`docs/en/specs/toolchain.md`,
/// "How it is resolved").
const DEVELOPER_PROMPT_VARIABLES: &[&str] = &[
    "VSINSTALLDIR",
    "VCINSTALLDIR",
    "VCToolsInstallDir",
    "EXTERNAL_INCLUDE",
    "WindowsSdkDir",
    "WindowsSDKVersion",
    "UniversalCRTSdkDir",
    "UCRTVersion",
];

/// Variables CMake reads besides the families [`package_search`] matches.
/// Each would make a recipe build something other than what `Cuno.toml`
/// asks for: flags it starts from, another compiler, another install prefix
/// (`docs/en/specs/dependencies.md`, "Building").
const CMAKE_READS: &[&str] = &[
    "CC",
    "CXX",
    "CFLAGS",
    "CXXFLAGS",
    "CPPFLAGS",
    "LDFLAGS",
    "RC",
    "RCFLAGS",
    "OBJC",
    "OBJCFLAGS",
    "OBJCXX",
    "OBJCXXFLAGS",
    "CUDACXX",
    "CUDAFLAGS",
    "CUDAHOSTCXX",
    "CUDAARCHS",
    "HIPCXX",
    "HIPFLAGS",
    "HIPHOSTCXX",
    "HIPARCHS",
    "ISPC",
    "ISPCFLAGS",
    "SYCLCXX",
    "SYCLFLAGS",
    "ACPP_TARGETS",
    "HIPSYCL_TARGETS",
    "SWIFTC",
    "CSFLAGS",
    "FC",
    "FFLAGS",
    // The options ml64 reads itself, as cl reads `CL`.
    "ML",
    "DESTDIR",
    "VERBOSE",
    "MAKEFLAGS",
];

/// Whether `name`, in upper case, is one of a family CMake or pkg-config
/// reads: `CMAKE_PREFIX_PATH` and the like, `find_package`'s
/// `<package>_ROOT` and `<package>_DIR`, pkg-config's own, and the
/// assembler of each dialect with its flags (`ASM_MASMFLAGS`).
fn package_search(name: &str) -> bool {
    name.starts_with("CMAKE_")
        || name.starts_with("ASM")
        || name.ends_with("_ROOT")
        || name.ends_with("_DIR")
        || name.starts_with("PKG_CONFIG")
}

/// Variables that point git at a repository other than the one named, which
/// git sets for its hooks and aliases: inherited, they would make cuno's
/// commands act on the user's own repository (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache").
const REPOSITORY_VARIABLES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// The variables that change what GNU `tar` does: they could make it
/// extract something else, or somewhere else (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache").
const TAR_VARIABLES: &[&str] = &["TAR_OPTIONS", "TAR_READER_OPTIONS", "TAR_WRITER_OPTIONS"];

/// The variables Info-ZIP's `unzip` reads its options from, in its own mode
/// and as `zipinfo` (`unzip -Z`): they could make it extract something
/// else, or somewhere else (`docs/en/specs/dependencies.md`, "Fetching and
/// the cache").
const UNZIP_VARIABLES: &[&str] = &["UNZIP", "UNZIPOPT", "ZIPINFO", "ZIPINFOOPT"];

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::NameCase;

    /// Every name any kind leaves out, set, plus one no kind does.
    fn everything() -> Env {
        let names = [
            TOOL_OPTION_VARIABLES,
            DEVELOPER_PROMPT_VARIABLES,
            CMAKE_READS,
            REPOSITORY_VARIABLES,
            TAR_VARIABLES,
            UNZIP_VARIABLES,
            &[
                "CMAKE_PREFIX_PATH",
                "zlib_ROOT",
                "Foo_DIR",
                "PKG_CONFIG_PATH",
                "ASM_MASM",
            ],
            &["PATH"],
        ];
        names
            .iter()
            .flat_map(|list| list.iter())
            .fold(Env::from_pairs([], NameCase::Sensitive), |env, name| {
                env.with(name, OsString::from("x"))
            })
    }

    /// The names a kind's environment no longer holds, sorted.
    fn left_out(child: Child) -> Vec<String> {
        let all = everything();
        let kept = child_env(&all, child).env;
        let mut gone: Vec<String> = all
            .vars()
            .filter(|(name, _)| kept.get(&name.to_string_lossy()).is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        gone.sort();
        gone
    }

    /// Each kind leaves out exactly the names written here, an independent
    /// copy of the spec's lists, and only a compiler warns
    /// (`docs/en/specs/toolchain.md`, "How it is resolved";
    /// `dependencies.md`, "Fetching and the cache", "Building").
    ///
    /// Mutation: drop, add or reorder a name in any list, give CMake less
    /// than a compiler loses, or warn for another kind; this test fails.
    #[test]
    fn each_kind_leaves_out_what_the_spec_lists() {
        let compiler = [
            "CCC_OVERRIDE_OPTIONS",
            "CL",
            "COMPILER_PATH",
            "CPATH",
            "CPLUS_INCLUDE_PATH",
            "C_INCLUDE_PATH",
            "DEPENDENCIES_OUTPUT",
            "EXTERNAL_INCLUDE",
            "GCC_COMPARE_DEBUG",
            "GCC_EXEC_PREFIX",
            "LIBRARY_PATH",
            "LINK",
            "SUNPRO_DEPENDENCIES",
            "UCRTVersion",
            "UniversalCRTSdkDir",
            "VCINSTALLDIR",
            "VCToolsInstallDir",
            "VSINSTALLDIR",
            "WindowsSDKVersion",
            "WindowsSdkDir",
            "_CL_",
            "_LINK_",
        ];
        let mut sorted = compiler.map(str::to_owned).to_vec();
        sorted.sort();
        assert_eq!(left_out(Child::Compiler), sorted);

        let cmake_own = [
            "ACPP_TARGETS",
            "ASM_MASM",
            "CC",
            "CFLAGS",
            "CMAKE_PREFIX_PATH",
            "CPPFLAGS",
            "CSFLAGS",
            "CUDAARCHS",
            "CUDACXX",
            "CUDAFLAGS",
            "CUDAHOSTCXX",
            "CXX",
            "CXXFLAGS",
            "DESTDIR",
            "FC",
            "FFLAGS",
            "Foo_DIR",
            // `_DIR` names git's too, as CMake would read them.
            "GIT_COMMON_DIR",
            "GIT_DIR",
            "HIPARCHS",
            "HIPCXX",
            "HIPFLAGS",
            "HIPHOSTCXX",
            "HIPSYCL_TARGETS",
            "ISPC",
            "ISPCFLAGS",
            "LDFLAGS",
            "MAKEFLAGS",
            "ML",
            "OBJC",
            "OBJCFLAGS",
            "OBJCXX",
            "OBJCXXFLAGS",
            "PKG_CONFIG_PATH",
            "RC",
            "RCFLAGS",
            "SWIFTC",
            "SYCLCXX",
            "SYCLFLAGS",
            "VERBOSE",
            "zlib_ROOT",
        ];
        // CMake runs the compilers, so it loses what they lose too.
        let mut cmake: Vec<String> = compiler
            .iter()
            .chain(cmake_own.iter())
            .map(|s| (*s).to_owned())
            .collect();
        cmake.sort();
        assert_eq!(left_out(Child::Cmake), cmake);

        for (child, names) in [
            (
                Child::Git,
                &[
                    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                    "GIT_COMMON_DIR",
                    "GIT_DIR",
                    "GIT_INDEX_FILE",
                    "GIT_NAMESPACE",
                    "GIT_OBJECT_DIRECTORY",
                    "GIT_PREFIX",
                    "GIT_WORK_TREE",
                ][..],
            ),
            (
                Child::Tar,
                &["TAR_OPTIONS", "TAR_READER_OPTIONS", "TAR_WRITER_OPTIONS"][..],
            ),
            (
                Child::Unzip,
                &["UNZIP", "UNZIPOPT", "ZIPINFO", "ZIPINFOOPT"][..],
            ),
        ] {
            assert_eq!(
                left_out(child),
                names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
                "{child:?}"
            );
        }

        let all = everything();
        // Every warned name, in the order the warnings come.
        assert_eq!(
            child_env(&all, Child::Compiler).ignored,
            [
                "CL",
                "_CL_",
                "LINK",
                "_LINK_",
                "CCC_OVERRIDE_OPTIONS",
                "CPATH",
                "C_INCLUDE_PATH",
                "CPLUS_INCLUDE_PATH",
                "LIBRARY_PATH",
                "GCC_EXEC_PREFIX",
                "COMPILER_PATH",
                "DEPENDENCIES_OUTPUT",
                "SUNPRO_DEPENDENCIES",
                "GCC_COMPARE_DEBUG",
            ]
        );
        for child in [Child::Cmake, Child::Git, Child::Tar, Child::Unzip] {
            assert!(child_env(&all, child).ignored.is_empty(), "{child:?}");
        }
    }

    /// A compiler warns only about what was set, in the listed order, and
    /// keeps everything else.
    ///
    /// Mutation: warn about a name that was not set, or drop `PATH`; this
    /// test fails.
    #[test]
    fn only_what_was_set_is_warned_about() {
        let env = Env::from_pairs([], NameCase::Sensitive)
            .with("CPATH", OsString::from("a"))
            .with("CL", OsString::from("/W4"))
            .with("PATH", OsString::from("p"));
        let child = child_env(&env, Child::Compiler);
        assert_eq!(child.ignored, ["CL", "CPATH"]);
        assert_eq!(child.env.get("PATH"), Some(std::ffi::OsStr::new("p")));
    }

    /// A recipe's CMake runs without every `CMAKE_*` variable, in any case,
    /// and without each other variable CMake reads; the rest are kept
    /// (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutations:
    /// - keep `CMAKE_*`, `ASM*`, `*_ROOT`, `*_DIR` or `PKG_CONFIG*`
    /// - compare their names case-sensitively
    /// - drop any row of `CMAKE_READS`
    /// - remove a name ending `InstallDir` (no `_` before `Dir`), as
    ///   `VCToolsInstallDir` does
    ///
    /// Each makes this test fail.
    #[test]
    fn a_recipe_build_runs_without_the_user_s_cmake_settings() {
        let removed = [
            "CMAKE_GENERATOR",
            "cmake_toolchain_file",
            "Zlib_Root",
            "OpenSSL_DIR",
            "pkg_config_libdir",
            "PKG_CONFIG_PATH",
            "asm_masmflags",
            "ASM_NASM",
            "ASMFLAGS",
        ];
        let kept = ["PATH", "INCLUDE", "CMAKEX", "ToolInstallDir", "ROOT"];
        let user: Vec<(OsString, OsString)> = removed
            .iter()
            .chain(CMAKE_READS)
            .chain(&kept)
            .map(|name| (OsString::from(name), OsString::from("x")))
            .collect();
        let env = Env::from_pairs(user, NameCase::Insensitive);
        let cleaned = child_env(&env, Child::Cmake).env;
        let left: Vec<String> = cleaned
            .vars()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.len(), kept.len(), "{left:?}");
        for kept in kept {
            assert!(cleaned.get(kept).is_some(), "{kept}: {left:?}");
        }
    }
}
