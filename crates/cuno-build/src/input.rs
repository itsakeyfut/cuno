//! The one place a compile's input is assembled from the settings: which
//! layers of `Cuno.toml` apply, the standard for the source's language, and
//! the include directories cuno always adds (`docs/en/specs/build.md`,
//! "Default include paths"). `cuno doctor`'s standard library check and the
//! build both take their flags from here, so they cannot disagree.

use std::path::{Path, PathBuf};

use cuno_manifest::{CompilerName, LibKind, Manifest, Os, Profile, ResolvedPackage};
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{
    BuildSettings, CompileInput, Lang, LibraryKind, Mode, ProfileSettings, Standard,
};
use cuno_toolchain::{Target, TargetOs};

/// Everything one compile is made from, owned, so a [`CompileInput`] can be
/// borrowed from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileSettings {
    /// The compiler.
    pub kind: CompilerKind,
    /// What it builds for.
    pub target: Target,
    /// The source's language.
    pub lang: Lang,
    /// The standard for the source.
    pub standard: Standard,
    /// The layered build settings.
    pub build: BuildSettings,
    /// The profile's settings.
    pub profile: ProfileSettings,
    /// The include directories cuno adds, before `include-dirs`.
    pub include_dirs: Vec<PathBuf>,
    /// A recipe library's public headers, as system headers, after all the
    /// others (`docs/en/specs/dependencies.md`, "Building together with
    /// dependencies").
    pub system_include_dirs: Vec<PathBuf>,
    /// Whether `CUNO_TEST` is defined.
    pub test: bool,
    /// The library the source's package builds from its body, if any.
    pub library: Option<LibraryKind>,
    /// Compile or check.
    pub mode: Mode,
}

impl CompileSettings {
    /// The input the flag translation reads.
    pub fn input(&self) -> CompileInput<'_> {
        CompileInput {
            kind: self.kind,
            target: self.target,
            lang: self.lang,
            standard: self.standard,
            build: &self.build,
            profile: &self.profile,
            include_dirs: &self.include_dirs,
            system_include_dirs: &self.system_include_dirs,
            test: self.test,
            library: self.library,
            mode: self.mode,
        }
    }
}

/// The settings compile_commands.json's commands are made with, whatever is
/// built: `compile_settings` in the `dev` profile, compiled, with
/// `CUNO_TEST` defined (`docs/en/specs/build.md`, "Output"). The pipeline
/// writes the file with them and `cuno doctor`'s clang-tidy check analyses
/// with them, so they come from one function: a second copy of the three
/// values could drift apart (`docs/en/specs/toolchain.md`, "Minimum compiler
/// versions").
pub fn editor_settings(
    package: Option<&ResolvedPackage>,
    kind: CompilerKind,
    lang: Lang,
    target: Target,
    bundled: &Path,
) -> CompileSettings {
    compile_settings(
        package,
        kind,
        Profile::DEV,
        lang,
        target,
        bundled,
        true,
        Mode::Compile,
    )
}

/// The settings for compiling a `lang` source of the project at `root` with
/// `manifest` (or, with no project, the defaults) with `kind` in `profile`,
/// for `target`: `[build]`, `[platform.<os>.build]`,
/// `[build.<compiler>]` and the profile, layered as `manifest.md` says;
/// `lang`'s own standard, its key as written or its default
/// (`project-layout.md`, "Target files"); `src/`, a library's
/// public headers and then `bundled`, the directory of cuno's bundled
/// headers, on the include path; and for a library, its `<NAME>_API`
/// (`project-layout.md`, "Libraries").
// Each argument is a separate input; bundling them in a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn compile_settings(
    package: Option<&ResolvedPackage>,
    kind: CompilerKind,
    profile: Profile,
    lang: Lang,
    target: Target,
    bundled: &Path,
    test: bool,
    mode: Mode,
) -> CompileSettings {
    let project = package.map(|p| (p.root(), &p.manifest));
    let defaults;
    let (root, manifest) = match project {
        Some((root, manifest)) => (Some(root), manifest),
        None => {
            defaults = default_manifest();
            (None, &defaults)
        }
    };
    let standard = manifest.package.standard(lang);
    let mut build =
        manifest.build_settings(Os::from(target.os()), CompilerName::from(kind), profile);
    // Only a project's own `[lib]` defines the macro: outside a project the
    // defaults have none. It comes after the user's own defines, which may
    // not define it (the manifest refuses that).
    let lib = manifest.lib.as_ref().filter(|_| root.is_some());
    // On Linux and macOS a shared library's macro has the same value for
    // the library and its dependents: what it marks is visible, and the
    // library's sources compile with everything else hidden (`project-layout.md`, "Libraries").
    let (export, import) = match target.os() {
        TargetOs::Windows => ("__declspec(dllexport)", "__declspec(dllimport)"),
        TargetOs::Linux | TargetOs::Macos => (VISIBLE, VISIBLE),
    };
    if let Some(lib) = lib {
        let value = match lib.kind {
            // The package's own compiles export nothing from a static or
            // header-only library.
            LibKind::Static | LibKind::HeaderOnly => "",
            // Exported throughout the package itself: its body is compiled once,
            // for the library and its own executables and tests alike
            // (`project-layout.md`, "Libraries").
            LibKind::Shared => export,
        };
        build
            .defines
            .push(format!("{}={value}", manifest.package.api_macro()));
    }
    let public_headers = lib.map(|lib| &lib.public_headers[..]).unwrap_or_default();
    // What a dependent receives from every package it depends on, directly
    // or not: the public headers, never `src/`, and the macro it imports
    // through (`docs/en/specs/dependencies.md`, "Building together with
    // dependencies").
    let dependencies = package
        .map(|p| p.dependencies_in_build_order())
        .unwrap_or_default();
    let mut dependency_headers = Vec::new();
    let mut system_headers = Vec::new();
    for dependency in &dependencies {
        // The test framework that `[test]` names is used by the test build only
        // (`docs/en/specs/testing.md`, "Requirements for B").
        let for_tests_alone = (package.into_iter())
            .flat_map(|p| {
                p.manifest
                    .dependencies
                    .get(&dependency.manifest.package.name)
            })
            .any(|d| d.table == "test");
        if for_tests_alone && !test {
            continue;
        }
        let Some(lib) = &dependency.manifest.lib else {
            continue;
        };
        // A library from the recipe index: headers the user cannot edit,
        // and no `<NAME>_API`, which they do not use. They are not system
        // headers where exceptions or RTTI are off, because compilers do
        // not report code that uses them in system headers
        // (`docs/en/specs/dependencies.md`, "Building together with
        // dependencies").
        if dependency.kind.from_index() {
            let headers = if build.exceptions && build.rtti {
                &mut system_headers
            } else {
                &mut dependency_headers
            };
            headers.extend(lib.public_headers.iter().cloned());
            continue;
        }
        let value = match lib.kind {
            LibKind::Shared => import,
            LibKind::Static | LibKind::HeaderOnly => "",
        };
        build.defines.push(format!(
            "{}={value}",
            dependency.manifest.package.api_macro()
        ));
        dependency_headers.extend(lib.public_headers.iter().cloned());
    }
    CompileSettings {
        kind,
        target,
        lang,
        standard,
        build,
        profile: manifest.profile_settings(profile),
        include_dirs: root
            .map(|r| r.join(crate::sources::SRC_DIR))
            .into_iter()
            .chain(public_headers.iter().cloned())
            .chain(dependency_headers)
            .chain([bundled.to_owned()])
            .collect(),
        system_include_dirs: system_headers,
        test,
        library: lib.and_then(|lib| match lib.kind {
            LibKind::Static => Some(LibraryKind::Static),
            LibKind::Shared => Some(LibraryKind::Shared),
            LibKind::HeaderOnly => None,
        }),
        mode,
    }
}

/// What `<NAME>_API` is on Linux, for a shared library and its dependents
/// alike.
const VISIBLE: &str = "__attribute__((visibility(\"default\")))";

/// The manifest of a project with nothing written: what a command run
/// outside a project builds with.
fn default_manifest() -> Manifest {
    cuno_manifest::parse_manifest(
        "[package]\nname = \"default\"\nversion = \"0.0.0\"\n",
        Path::new(cuno_manifest::MANIFEST),
        Path::new("."),
    )
    .expect("a manifest with only [package] name and version is valid")
    .value
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cuno_manifest::PackageKind;
    use cuno_toolchain::HostOs;
    use cuno_toolchain::flags::compile_flags;

    /// A bundled include directory for the tests' settings. Only compared,
    /// never looked at on disk.
    pub(crate) const BUNDLED: &str = "C:/home/include/0.0.0";

    fn manifest(toml: &str) -> Manifest {
        cuno_manifest::parse_manifest(toml, Path::new("Cuno.toml"), Path::new("C:/p"))
            .unwrap()
            .value
    }

    const LAYERED: &str = r#"
[package]
name = "app"
version = "0.1.0"
cxx-std = "c++17"

[build]
defines = ["SHARED"]

[platform.windows.build]
defines = ["ON_WINDOWS"]

[platform.linux.build]
defines = ["ON_LINUX"]

[build.clang-cl]
flags = ["/DCLANG_CL_ONLY"]

[build.msvc]
flags = ["/DMSVC_ONLY"]

[profile.release.build]
defines = ["RELEASE_ONLY"]
"#;

    fn settings(m: &Manifest, kind: CompilerKind, profile: Profile, lang: Lang) -> CompileSettings {
        compile_settings(
            Some(&ResolvedPackage::new("C:/p", m.clone())),
            kind,
            profile,
            lang,
            Target::native(HostOs::Windows).unwrap(),
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        )
    }

    /// Mutations:
    /// - drop any layer (`[build]`, the host's `[platform]`, the compiler's
    ///   own table, the profile's)
    /// - take another OS's or another compiler's table
    /// - leave `src/` or the bundled headers off the include path
    /// - put them in the other order
    ///
    /// Each makes this test fail.
    #[test]
    fn every_layer_for_this_host_compiler_and_profile_applies() {
        let m = manifest(LAYERED);
        let dev = settings(&m, CompilerKind::ClangCl, Profile::DEV, Lang::Cxx);
        assert_eq!(dev.build.defines, ["SHARED", "ON_WINDOWS"]);
        assert_eq!(dev.build.flags, ["/DCLANG_CL_ONLY"]);
        assert_eq!(
            dev.include_dirs,
            [PathBuf::from("C:/p/src"), PathBuf::from(BUNDLED)]
        );
        assert_eq!(dev.profile, m.profile_settings(Profile::DEV));

        let release = settings(&m, CompilerKind::Msvc, Profile::RELEASE, Lang::Cxx);
        assert_eq!(
            release.build.defines,
            ["SHARED", "ON_WINDOWS", "RELEASE_ONLY"]
        );
        assert_eq!(release.build.flags, ["/DMSVC_ONLY"]);
        assert_eq!(release.profile, m.profile_settings(Profile::RELEASE));
    }

    /// A library from the recipe index, reached directly or through a
    /// cuno package, has its headers as system headers and no macro, while
    /// the cuno package keeps both as before; with `rtti` or `exceptions`
    /// off, its headers are ordinary ones (`docs/en/specs/dependencies.md`,
    /// "Building together with dependencies").
    ///
    /// Mutations:
    /// - treat only a direct dependency as from the index
    /// - define its macro
    /// - make the cuno package's headers system ones
    /// - keep the system headers with RTTI or exceptions off
    ///
    /// Each makes this test fail.
    #[test]
    fn a_recipe_library_s_headers_are_system_ones_however_it_is_reached() {
        let package = |name: &str, root: &str, extra: &str| {
            let toml = format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\npublic-headers = [\"include\"]\n{extra}"
            );
            let m = cuno_manifest::parse_manifest(
                &toml,
                &Path::new(root).join("Cuno.toml"),
                Path::new(root),
            )
            .unwrap()
            .value;
            ResolvedPackage::new(root, m)
        };
        let mut fake = package("fake", "C:/sdk", "");
        fake.kind = PackageKind::Installed;
        let mut mid = package("mid", "C:/mid", "");
        mid.dependencies = vec![std::sync::Arc::new(fake)];
        let app = |extra: &str| {
            let mut app = package("app", "C:/p", extra);
            app.dependencies = vec![std::sync::Arc::new(mid.clone())];
            app
        };
        let of = |p: &ResolvedPackage| {
            compile_settings(
                Some(p),
                CompilerKind::Gcc,
                Profile::DEV,
                Lang::Cxx,
                Target::native(HostOs::Windows).unwrap(),
                Path::new(BUNDLED),
                false,
                Mode::Compile,
            )
        };
        let on = of(&app(""));
        assert_eq!(on.system_include_dirs, [PathBuf::from("C:/sdk/include")]);
        assert!(on.include_dirs.contains(&PathBuf::from("C:/mid/include")));
        assert!(!on.include_dirs.contains(&PathBuf::from("C:/sdk/include")));
        assert!(
            on.build.defines.iter().any(|d| d == "MID_API="),
            "{:?}",
            on.build.defines
        );
        assert!(
            !on.build.defines.iter().any(|d| d.starts_with("FAKE_API")),
            "{:?}",
            on.build.defines
        );
        for off in [
            "\n[build]\nrtti = false\n",
            "\n[build]\nexceptions = false\n",
        ] {
            let off = of(&app(off));
            assert!(off.system_include_dirs.is_empty(), "{off:?}");
            assert!(off.include_dirs.contains(&PathBuf::from("C:/sdk/include")));
            assert!(!off.build.defines.iter().any(|d| d.starts_with("FAKE_API")));
        }
    }

    /// A library's compiles define `<NAME>_API` empty, after the user's
    /// defines, and put its public headers after `src/`, in the order
    /// written; a package without `[lib]`, or no package, gets neither.
    ///
    /// Mutations:
    /// - define the macro without `[lib]`
    /// - give it a value
    /// - put it before the user's defines
    /// - put the public headers anywhere but after `src/`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_library_defines_its_api_and_reads_its_public_headers() {
        let m = manifest(
            "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\n\n[build]\ndefines = [\"USER\"]\n\n[lib]\npublic-headers = [\"b\", \"a\"]\n",
        );
        let lib = settings(&m, CompilerKind::Gcc, Profile::DEV, Lang::Cxx);
        assert_eq!(lib.build.defines, ["USER", "MY_LIB_API="]);
        assert_eq!(
            lib.include_dirs,
            ["C:/p/src", "C:/p/b", "C:/p/a", BUNDLED].map(PathBuf::from)
        );

        let program = manifest("[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\n");
        let program = settings(&program, CompilerKind::Gcc, Profile::DEV, Lang::Cxx);
        assert!(
            program.build.defines.is_empty(),
            "{:?}",
            program.build.defines
        );
        let outside = compile_settings(
            None,
            CompilerKind::Gcc,
            Profile::DEV,
            Lang::Cxx,
            Target::native(HostOs::Windows).unwrap(),
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        );
        assert!(outside.build.defines.is_empty());
    }

    /// A source in the package's language gets the package's standard; one in
    /// the other language gets that language's default and none of the C++-only
    /// flags (`project-layout.md`, "Target files").
    ///
    /// Mutation: give every source the package's standard, or its language;
    /// this test fails.
    #[test]
    fn each_language_gets_its_own_standard() {
        let m = manifest(LAYERED);
        let cxx = settings(&m, CompilerKind::Msvc, Profile::DEV, Lang::Cxx);
        assert_eq!((cxx.lang, cxx.standard), (Lang::Cxx, Standard::Cxx17));
        let c = settings(&m, CompilerKind::Msvc, Profile::DEV, Lang::C);
        assert_eq!((c.lang, c.standard), (Lang::C, Standard::C17));
        let flags: Vec<_> = compile_flags(&c.input())
            .into_iter()
            .map(|f| f.into_string().unwrap())
            .collect();
        assert!(flags.contains(&"/std:c17".to_owned()), "{flags:?}");
        assert!(!flags.contains(&"/EHsc".to_owned()), "{flags:?}");
    }

    /// Outside a project there is nothing to layer and no `src/`: the defaults,
    /// C++20, and only the bundled headers on the include path. `test` and the
    /// mode reach the command line.
    ///
    /// Mutation: add another include directory, or another standard, outside a
    /// project, or drop `test` or the mode in `input()`; this test fails.
    #[test]
    fn outside_a_project_the_defaults_apply() {
        let s = compile_settings(
            None,
            CompilerKind::Clang,
            Profile::DEV,
            Lang::Cxx,
            Target::native(HostOs::Windows).unwrap(),
            Path::new(BUNDLED),
            true,
            Mode::Check,
        );
        assert_eq!((s.lang, s.standard), (Lang::Cxx, Standard::Cxx20));
        assert_eq!(s.include_dirs, [PathBuf::from(BUNDLED)]);
        assert!(s.build.defines.is_empty());
        assert_eq!((s.test, s.mode), (true, Mode::Check));
        // ... and reach the command line through `input()`.
        let args: Vec<_> =
            cuno_toolchain::flags::compile_args(&s.input(), Path::new("a.cpp"), None)
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect();
        assert!(args.contains(&"-DCUNO_TEST".to_owned()), "{args:?}");
        assert!(args.contains(&"-fsyntax-only".to_owned()), "{args:?}");
    }

    /// On Linux a shared library's own compiles and its dependents' define
    /// `<NAME>_API` as default visibility, and only its own are compiled as
    /// a shared library's (`-fPIC -fvisibility=hidden`); on Windows the
    /// marks are `dllexport` and `dllimport` (`project-layout.md`,
    /// "Libraries").
    ///
    /// Mutation: give Linux the `__declspec` values, mark the dependent's
    /// compiles shared, or leave the library's own unmarked; this test
    /// fails.
    #[test]
    fn a_linux_shared_library_is_visible_by_its_mark() {
        let geo = cuno_manifest::parse_manifest(
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"shared\"\n",
            Path::new("C:/geo/Cuno.toml"),
            Path::new("C:/geo"),
        )
        .unwrap()
        .value;
        let geo = ResolvedPackage::new("C:/geo", geo);
        let mut app = ResolvedPackage::new(
            "C:/p",
            manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
        );
        app.dependencies = vec![std::sync::Arc::new(geo.clone())];
        let of = |p: &ResolvedPackage, host| {
            compile_settings(
                Some(p),
                CompilerKind::Gcc,
                Profile::DEV,
                Lang::Cxx,
                Target::native(host).unwrap(),
                Path::new(BUNDLED),
                false,
                Mode::Compile,
            )
        };
        let visible = "GEO_API=__attribute__((visibility(\"default\")))";
        let own = of(&geo, HostOs::Linux);
        assert_eq!(own.build.defines, [visible]);
        assert_eq!(own.library, Some(LibraryKind::Shared));
        let dependent = of(&app, HostOs::Linux);
        assert_eq!(dependent.build.defines, [visible]);
        assert_eq!(dependent.library, None);
        assert_eq!(
            of(&geo, HostOs::Windows).build.defines,
            ["GEO_API=__declspec(dllexport)"]
        );
        assert_eq!(
            of(&app, HostOs::Windows).build.defines,
            ["GEO_API=__declspec(dllimport)"]
        );
    }

    /// A package's compiles know which library its body builds: a static
    /// one, which Linux compiles position-independent, or a header-only
    /// one, which builds no library, so its compiles are a program's
    /// (`docs/en/specs/build.md`, "Compiling").
    ///
    /// Mutation: give a static library's compiles no library, or a
    /// header-only one's a static one; this test fails.
    #[test]
    fn a_compile_knows_the_library_its_body_builds() {
        for (kind, library) in [
            ("static", Some(LibraryKind::Static)),
            ("shared", Some(LibraryKind::Shared)),
            ("header-only", None),
        ] {
            let lib = ResolvedPackage::new(
                "C:/geo",
                cuno_manifest::parse_manifest(
                    &format!(
                        "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"{kind}\"\n"
                    ),
                    Path::new("C:/geo/Cuno.toml"),
                    Path::new("C:/geo"),
                )
                .unwrap()
                .value,
            );
            let settings = compile_settings(
                Some(&lib),
                CompilerKind::Gcc,
                Profile::DEV,
                Lang::Cxx,
                Target::native(HostOs::Linux).unwrap(),
                Path::new(BUNDLED),
                false,
                Mode::Compile,
            );
            assert_eq!(settings.library, library, "{kind}");
        }
    }

    /// A Linux target reads `[platform.linux.build]`, as a Windows one
    /// reads `[platform.windows.build]`
    /// (`every_layer_for_this_host_compiler_and_profile_applies`).
    ///
    /// Mutation: read the layer of another OS than the target's; this test
    /// fails.
    #[test]
    fn a_target_reads_its_own_platform_layer() {
        let m = manifest(LAYERED);
        let other = compile_settings(
            Some(&ResolvedPackage::new("C:/p", m.clone())),
            CompilerKind::Clang,
            Profile::DEV,
            Lang::Cxx,
            Target::native(HostOs::Linux).unwrap(),
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        );
        assert_eq!(other.build.defines, ["SHARED", "ON_LINUX"]);
    }
}
