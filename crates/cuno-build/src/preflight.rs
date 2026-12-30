//! The checks a package's settings decide, made once for every command
//! that plans the package with them: the build, and compile_commands.json
//! (`docs/en/specs/build.md`, "Sanitizers", "Linking" and "Build
//! settings").

use std::path::{Path, PathBuf};

use cuno_toolchain::Target;
use cuno_toolchain::flags::Hardening;
use cuno_toolchain::select::Selected;

use cuno_manifest::{Profile, ResolvedPackage};

use cuno_manifest::Manifest;
use cuno_toolchain::TargetOs;
use cuno_toolchain::flags::Runtime;

use crate::BuildError;

/// What a package's settings allow for a profile. It is made only by
/// [`preflight`], in this module, so the plan of a package (`plan`,
/// `editor_graph`), which needs the precompiled header it holds, cannot be
/// made without the checks.
///
/// The checks the planned build decides (`ascii::check`, `too_long`,
/// `check_percent`) are not here: they need the graph and what the goal
/// links, and compile_commands.json writes no build output. `cuno ide`
/// writes no compile_commands.json and makes none of these checks; the
/// build it runs makes them.
pub(crate) struct Preflight {
    pch_header: Option<PathBuf>,
}

impl Preflight {
    /// The header the package precompiles, which is there.
    pub(crate) fn pch_header(&self) -> Option<&Path> {
        self.pch_header.as_deref()
    }
}

/// Checks `package`'s settings for `profile`, built by `selected` for
/// `target`: its sanitizers first, then its runtime, then its hardening,
/// then its precompiled header.
pub(crate) fn preflight(
    selected: &Selected,
    target: Target,
    package: &ResolvedPackage,
    profile: Profile,
) -> Result<Preflight, BuildError> {
    let (kind, manifest) = (selected.kind, &package.manifest);
    // A sanitizer the compiler cannot provide is refused before anything is
    // built, rather than left out of a build that then claims to have it.
    refuse_sanitizers(kind, target, package, profile)?;
    let build = manifest.build_settings(
        cuno_manifest::Os::from(target.os()),
        cuno_manifest::CompilerName::from(kind),
        profile,
    );
    static_runtime_available(target, build.runtime)?;
    hardening_available(selected, target, build.hardening)?;
    Ok(Preflight {
        pch_header: precompiled_header(manifest, target, profile)?,
    })
}

/// The oldest cl whose MSVC STL has the hardening `hardening = "standard"`
/// turns on: Visual Studio 2022 17.14's (`docs/en/specs/build.md`,
/// "Hardening").
const STL_HARDENING_CL: cuno_toolchain::Version = cuno_toolchain::Version {
    major: 19,
    minor: 44,
    patch: 0,
};

/// Refuses `hardening` where the standard library would ignore it: an
/// MSVC STL older than [`STL_HARDENING_CL`], whose build would succeed
/// without the checks. A compiler that borrows no MSVC toolset has no MSVC
/// STL to refuse. The root's value is its dependencies' too, so checking
/// the root checks every package of the program.
fn hardening_available(
    selected: &Selected,
    target: Target,
    hardening: Hardening,
) -> Result<(), BuildError> {
    let wants = match hardening {
        Hardening::None => false,
        Hardening::Standard => true,
    };
    match &selected.msvc {
        Some(toolset)
            if wants
                && selected.kind.uses_msvc_stl(target)
                && toolset.cl_version < STL_HARDENING_CL =>
        {
            Err(BuildError::HardeningNeedsNewerStl {
                cl: toolset.cl_version,
            })
        }
        _ => Ok(()),
    }
}

/// An error when `manifest`'s `profile` enables a sanitizer that `kind`
/// cannot provide for a program built for `target` (`docs/en/specs/build.md`,
/// "Sanitizers"): every command that compiles with the profile refuses it
/// alike, the editors' files included.
pub(crate) fn refuse_sanitizers(
    kind: cuno_toolchain::select::CompilerKind,
    target: Target,
    package: &ResolvedPackage,
    profile: Profile,
) -> Result<(), BuildError> {
    use cuno_toolchain::flags::SanitizerRefusal;
    match sanitizer_refusal_of(kind, target, package, profile) {
        None => Ok(()),
        Some(SanitizerRefusal::Incompatible(a, b)) => Err(BuildError::SanitizersIncompatible {
            sanitizers: [a, b],
            profile: profile.as_str().to_owned(),
        }),
        Some(SanitizerRefusal::Unsupported(sanitizer)) => Err(BuildError::SanitizerNotSupported {
            compiler: kind.name(),
            sanitizer,
            profile: profile.as_str().to_owned(),
        }),
        Some(SanitizerRefusal::UndefinedNeedsStaticRuntime) => {
            Err(BuildError::UndefinedNeedsStaticRuntime {
                compiler: kind.name(),
                profile: profile.as_str().to_owned(),
            })
        }
    }
}

/// Why `package`'s `profile` cannot be built by `kind` for `target` with
/// its sanitizers: `cuno_toolchain::flags::sanitizer_refusal`, given the
/// package's runtime and whether it or a dependency is C++ (a recipe's is
/// C++ unless it declares otherwise). The build refuses on it, and `cuno
/// run` and `cuno test` ask it before looking for a runtime they would not
/// use.
pub fn sanitizer_refusal_of(
    kind: cuno_toolchain::select::CompilerKind,
    target: Target,
    package: &ResolvedPackage,
    profile: Profile,
) -> Option<cuno_toolchain::flags::SanitizerRefusal> {
    let manifest = &package.manifest;
    let runtime = (manifest.build_settings(
        cuno_manifest::Os::from(target.os()),
        cuno_manifest::CompilerName::from(kind),
        profile,
    ))
    .runtime;
    let cxx = manifest.package.lang == cuno_manifest::Lang::Cxx
        || (package.dependencies_in_build_order().into_iter())
            .any(|d| d.manifest.package.lang == cuno_manifest::Lang::Cxx);
    cuno_toolchain::flags::sanitizer_refusal(
        kind,
        target,
        manifest.profile_settings(profile).sanitize,
        runtime,
        cxx,
    )
}

/// The header `manifest` precompiles for `target` in `profile`, which has
/// to be there (`docs/en/specs/build.md`, "Build settings").
pub(crate) fn precompiled_header(
    manifest: &Manifest,
    target: Target,
    profile: Profile,
) -> Result<Option<PathBuf>, BuildError> {
    let Some(header) = manifest.precompiled_header(cuno_manifest::Os::from(target.os()), profile)
    else {
        return Ok(None);
    };
    if !header.is_file() {
        return Err(BuildError::NoPrecompiledHeader {
            header: header.display().to_string(),
        });
    }
    Ok(Some(header))
}

/// Refuses `runtime` for `target` where it is not available: `static` on
/// macOS, whose C runtime and libc++ are the system's shared libraries
/// (`docs/en/specs/build.md`, "Linking").
pub(crate) fn static_runtime_available(target: Target, runtime: Runtime) -> Result<(), BuildError> {
    match (target.os(), runtime) {
        (TargetOs::Macos, Runtime::Static) => Err(BuildError::StaticRuntimeOnMacos),
        (TargetOs::Macos, Runtime::Dynamic) | (TargetOs::Windows | TargetOs::Linux, _) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuno_toolchain::msvc::MsvcToolset;
    use cuno_toolchain::select::{CompilerKind, Source};
    use cuno_toolchain::{HostOs, Version};
    use std::path::PathBuf;

    /// `hardening = "standard"` is refused where the MSVC STL is older than
    /// Visual Studio 2022 17.14's (cl 19.44), for every compiler that uses
    /// it, on the build and on compile_commands.json alike (both go through
    /// `preflight`); a newer toolset, a compiler with another library and
    /// `"none"` are not refused (`docs/en/specs/build.md`, "Hardening").
    ///
    /// Mutations, each failing this test:
    /// - require cl 19.45 or a patch number, or no version at all
    /// - refuse a compiler that does not use the MSVC STL
    /// - refuse `"none"`, or read another profile's value
    /// - give the refusal an exit class other than 3's
    #[test]
    fn an_msvc_stl_too_old_for_hardening_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let package = |hardening: &str| {
            let toml = format!(
                "[package]\nname = \"hard\"\nversion = \"0.1.0\"\n\n[build]\nhardening = \"{hardening}\"\n"
            );
            let manifest =
                cuno_manifest::parse_manifest(&toml, &dir.path().join("Cuno.toml"), dir.path())
                    .unwrap()
                    .value;
            ResolvedPackage::new(dir.path(), manifest)
        };
        let selected = |kind, cl: &str| Selected {
            kind,
            executable: PathBuf::from("cl.exe"),
            version: Version::find_in(cl).unwrap(),
            msvc: Some(MsvcToolset {
                dir: PathBuf::from("VC/Tools/MSVC/14.0"),
                cl_version: Version::find_in(cl).unwrap(),
            }),
            source: Source::CommandLine,
        };
        let windows = Target::native(HostOs::Windows).unwrap();
        let check = |kind, cl, hardening| {
            preflight(
                &selected(kind, cl),
                windows,
                &package(hardening),
                Profile::DEV,
            )
            .map(|_| ())
        };
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::ClangCl,
            CompilerKind::Clang,
        ] {
            match check(kind, "19.43.34808", "standard") {
                Err(BuildError::HardeningNeedsNewerStl { cl }) => {
                    assert_eq!(cl, Version::find_in("19.43.34808").unwrap())
                }
                other => panic!("{kind:?}: {:?}", other.err()),
            }
            assert!(check(kind, "19.44.35207", "standard").is_ok(), "{kind:?}");
            assert!(check(kind, "19.44.0", "standard").is_ok(), "{kind:?}");
            assert!(check(kind, "19.43.34808", "none").is_ok(), "{kind:?}");
        }
        assert!(check(CompilerKind::Gcc, "19.43.34808", "standard").is_ok());
        let refused = check(CompilerKind::Msvc, "19.43.34808", "standard").unwrap_err();
        assert_eq!(
            refused.to_string(),
            "`hardening = \"standard\"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is 19.43.34808"
        );
        assert_eq!(
            cuno_core::CunoError::help(&refused).as_deref(),
            Some("use Visual Studio 2022 17.14 or later, or set hardening = \"none\"")
        );
        assert_eq!(
            cuno_core::CunoError::exit_class(&refused),
            cuno_core::ExitClass::Setup
        );
        // The profile's own value is the one checked.
        let toml = "[package]\nname = \"hard\"\nversion = \"0.1.0\"\n\n[profile.release.build]\nhardening = \"standard\"\n";
        let release_only = ResolvedPackage::new(
            dir.path(),
            cuno_manifest::parse_manifest(toml, &dir.path().join("Cuno.toml"), dir.path())
                .unwrap()
                .value,
        );
        let old = selected(CompilerKind::Msvc, "19.43.34808");
        assert!(preflight(&old, windows, &release_only, Profile::DEV).is_ok());
        assert!(matches!(
            preflight(&old, windows, &release_only, Profile::RELEASE).map(|_| ()),
            Err(BuildError::HardeningNeedsNewerStl { .. })
        ));
    }

    /// `runtime = "static"` is refused on macOS, in the spec's words
    /// (`build.md`, "Linking"), and accepted on Windows and Linux.
    ///
    /// Mutation: let it through on macOS, or refuse it elsewhere; this
    /// test fails.
    #[test]
    fn a_static_runtime_is_refused_on_macos_only() {
        use cuno_core::CunoError;
        let target = |host| Target::native(host).unwrap();
        let refused = static_runtime_available(target(HostOs::Macos), Runtime::Static).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "`runtime = \"static\"` is not available on macOS"
        );
        assert_eq!(
            refused.help().as_deref(),
            Some(
                "set runtime = \"dynamic\" for macOS, in [platform.macos.build] to keep \"static\" elsewhere"
            )
        );
        assert!(static_runtime_available(target(HostOs::Macos), Runtime::Dynamic).is_ok());
        for host in [HostOs::Windows, HostOs::Linux] {
            assert!(static_runtime_available(target(host), Runtime::Static).is_ok());
        }
    }
}
