//! The checks a package's settings decide, made once for every command
//! that plans the package with them: the build, and compile_commands.json
//! (`docs/en/specs/build.md`, "Sanitizers", "Linking" and "Build
//! settings").

use std::path::{Path, PathBuf};

use cuno_toolchain::Target;
use cuno_toolchain::flags::Hardening;
use cuno_toolchain::select::Selected;

use cuno_manifest::{Profile, ResolvedPackage};

use crate::BuildError;
use crate::pipeline::{precompiled_header, refuse_sanitizers};
use crate::recipe::static_runtime_available;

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
}
