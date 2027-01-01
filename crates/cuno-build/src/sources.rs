//! Which files of a package are compiled, and into what: its executables'
//! entry files, the package body, and its integration tests and their
//! helpers under `tests/`, each source with its language
//! (`docs/en/specs/project-layout.md`, "Source collection and linking"), and
//! the test executables made from them.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use cuno_core::paths::{self, Place};

use cuno_core::NameCase;
use cuno_manifest::{LibKind, Manifest};
use cuno_toolchain::HostOs;
use cuno_toolchain::flags::{Lang, Subsystem};

use crate::BuildError;

/// A source to compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Its absolute path, spelled as found under `src/` or `tests/`.
    pub path: PathBuf,
    /// The language its extension gives.
    pub lang: Lang,
}

/// `src/`, which holds the package's sources.
pub const SRC_DIR: &str = "src";

/// `tests/`, which holds its integration tests and their helpers.
pub const TESTS_DIR: &str = "tests";

/// The directories [`classify`] walks, each by its own name above, whose
/// sources are the project's own even when the directory is a link leading
/// out of it (`docs/en/specs/project-layout.md`, "Source collection and
/// linking"): [`crate::layout::Layout`] places an object beside a source in
/// any of them.
pub const SOURCE_DIRS: [&str; 2] = [SRC_DIR, TESTS_DIR];

/// The directories where the package's code lives, which `cuno fmt` and
/// `cuno lint` act on (`docs/en/specs/project-layout.md`, "Where the
/// package's code lives").
pub const CODE_DIRS: [&str; 4] = [SRC_DIR, TESTS_DIR, "examples", BENCHES_DIR];

/// Where a package's benchmarks are, each file directly in it an executable
/// of its own (`docs/en/specs/testing.md`, "Benchmarks").
pub const BENCHES_DIR: &str = "benches";

/// A file of the package's code: its path, as found, and the language it is
/// read in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeFile {
    /// Its absolute path, spelled as found.
    pub path: PathBuf,
    /// Its language; a `.h` is the package's.
    pub lang: Lang,
}

/// The package's code, and what was skipped while finding it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Code {
    /// The files, sorted, each once.
    pub files: Vec<CodeFile>,
    /// Links to directories and other packages under `src/` and `tests/`,
    /// which are not read.
    pub warnings: Vec<SourceWarning>,
}

/// An executable: its name, its entry file and how it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin {
    /// The executable's name, without an extension.
    pub name: String,
    /// The file with its `main`.
    pub entry: Source,
    /// `[[bin]] subsystem`.
    pub subsystem: Subsystem,
}

/// A package's sources, classified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    /// The executables, in the order `[[bin]]` lists them, or the default
    /// one first and then `src/bin/` in name order.
    pub bins: Vec<Bin>,
    /// The package body: every source under `src/` that is not an entry
    /// file, `src/main.*` or under `src/bin/`, in path order.
    pub body: Vec<Source>,
    /// The integration tests: the sources directly under `tests/`, each a
    /// test executable of its own, in path order
    /// (`docs/en/specs/testing.md`, "Execution").
    pub integration_tests: Vec<Source>,
    /// The sources in `tests/`'s subdirectories: helpers linked into every
    /// executable made from `tests/`, in path order.
    pub test_helpers: Vec<Source>,
    /// What is not built and why.
    pub warnings: Vec<SourceWarning>,
}

/// Something under `src/` that is not built, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceWarning {
    /// The file or directory, as shown (`src/bin/tool.cpp`).
    pub path: String,
    /// Why it is not built.
    pub why: NotBuilt,
}

/// Why something under `src/` is not built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotBuilt {
    /// A `src/main.*` or `src/bin/` source a written `[[bin]]` does not list.
    NotListed,
    /// A link to a directory, which is not read.
    DirectoryLink,
    /// A directory under `src/` or `tests/` with its own manifest (its
    /// name as on disk), another package, which is not read.
    AnotherPackage(String),
    /// A C++20 module interface in a dependency (its name), which cuno does
    /// not build yet (`project-layout.md`, "Target files").
    ModuleInterface(String),
}

impl fmt::Display for SourceWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.why {
            NotBuilt::NotListed => write!(
                f,
                "{} is not built: [[bin]] is written and does not list it",
                self.path
            ),
            NotBuilt::DirectoryLink => {
                write!(f, "{} is not read: it is a link to a directory", self.path)
            }
            NotBuilt::ModuleInterface(package) => write!(
                f,
                "`{}` in `{package}` is not built: it is a C++20 module interface, \
                 which cuno does not build yet",
                self.path
            ),
            NotBuilt::AnotherPackage(manifest) => write!(
                f,
                "{} is not built: it has its own {manifest} (another package)",
                self.path
            ),
        }
    }
}

/// The language of a file of the package's code with this extension, or
/// `None` for a file that is not C or C++ code: the sources of
/// [`language`], their headers, and `.inl` (`docs/en/specs/dev-tools.md`,
/// "Target files"); a `.h` in `package`'s language.
fn code_language(path: &Path, package: Lang) -> Option<Lang> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "c" => Some(Lang::C),
        "h" => Some(package),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "inl" => Some(Lang::Cxx),
        _ => None,
    }
}

/// The files of the package's code at `root`: every C or C++ file under
/// [`CODE_DIRS`] and a library's public-header directories (which the
/// manifest holds under the root), and directly in the directory of each `[[bin]] path` outside
/// them, leaving out `target_dir` and any directory but the root
/// holding its own `Cuno.toml` (another package), walked as [`classify`]
/// walks (`docs/en/specs/project-layout.md`, "Where the package's code
/// lives").
pub fn code_files(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
) -> Result<Code, BuildError> {
    let case = host.name_case();
    let root = paths::lexical(root);
    code_dir_is_package(&root, case)?;
    let (root_place, src_place) = (Place::of(&root, case), Place::of(&root.join(SRC_DIR), case));
    let public_headers = manifest
        .lib
        .iter()
        .flat_map(|lib| &lib.public_headers)
        .map(|d| paths::lexical(d));
    let dirs: Vec<PathBuf> = CODE_DIRS
        .iter()
        .map(|d| root.join(d))
        .chain(public_headers)
        .collect();
    // The directory of a `[[bin]] path` outside them gives only the files
    // directly in it: at the root, the whole tree would be `.git/` and
    // `vendor/` too.
    let mut bin_dirs: Vec<PathBuf> = Vec::new();
    let code_places: Vec<Place> = dirs.iter().map(|d| Place::of(d, case)).collect();
    // Refused, as classification refuses it: an entry file outside the
    // project would have fmt rewrite files that are not the package's.
    for bin in manifest.bins.iter().flatten() {
        let (path, place) = checked_bin_path(&root, (&root_place, &src_place), bin, case)?;
        if !code_places.iter().any(|dir| place.within(dir))
            && let Some(dir) = path.parent()
        {
            bin_dirs.push(dir.to_owned());
        }
    }
    let dependencies = path_dependencies(manifest, case);
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    // A place that is itself a link is followed, as `src/` is; one holding
    // its own Cuno.toml is another package, unless it is the root.
    let places = dirs.iter().map(|d| (d, true));
    let places = places.chain(bin_dirs.iter().map(|d| (d, false)));
    for (dir, below) in places {
        let another_package =
            manifest_name(dir, case).is_some() && !Place::of(dir, case).same(&root_place);
        if !dir.is_dir() || another_package {
            continue;
        }
        let place = Place::of(dir, case);
        let mut walk = Walk {
            root: &root,
            target_dir: Place::of(target_dir.as_path(), case),
            dependencies: &dependencies,
            case,
            found: &mut found,
            warnings: &mut warnings,
            keep: Keep::Code,
        };
        if below {
            walk.dir(dir, place)?;
        } else {
            walk.files(dir, place)?;
        }
    }
    found.sort_by_cached_key(|(p, _)| case.fold(p.as_os_str()));
    let mut files: Vec<CodeFile> = Vec::new();
    let mut seen: HashSet<Place> = HashSet::new();
    for (path, place) in found {
        if !seen.insert(place) {
            continue;
        }
        let lang = code_language(&path, manifest.package.lang)
            .expect("the walk keeps C and C++ code only");
        files.push(CodeFile { path, lang });
    }
    Ok(Code { files, warnings })
}

/// The language of a source with this extension, or `None` for a file that
/// is not a C or C++ source.
pub fn language(path: &Path) -> Option<Lang> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "c" => Some(Lang::C),
        "cpp" | "cc" | "cxx" => Some(Lang::Cxx),
        _ => None,
    }
}

/// Whether `path` is a C++20 module interface by its extension, which cuno
/// refuses rather than skips (`docs/en/specs/project-layout.md`, "Target
/// files").
pub fn module_interface(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["cppm", "ixx", "mpp", "c++m"]
            .iter()
            .any(|m| e.eq_ignore_ascii_case(m))
    })
}

/// Every source under `src/` of the package at `root`, entry files and body
/// alike, as [`classify`] collects them, with its errors: `src/` holding its
/// own Cuno.toml, or a directory in it that cannot be read. `cuno init`
/// calls this to decide whether the directory already holds a program,
/// before there is a manifest that defines what an entry file is
/// (`docs/en/specs/commands.md`, "`cuno init [path]`").
pub fn sources_in_src(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
) -> Result<Vec<PathBuf>, BuildError> {
    let case = host.name_case();
    let root = paths::lexical(root);
    code_dir_is_package(&root, case)?;
    let (found, _) = walk_src(&root, manifest, target_dir, case)?;
    Ok(found.into_iter().map(|(path, _)| path).collect())
}

/// The sources under `root`'s `src/`, each with where it leads, and what is
/// not built there, by the one walk [`classify`] and [`sources_in_src`]
/// share.
fn walk_src(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    case: NameCase,
) -> Result<(Vec<Found>, Vec<SourceWarning>), BuildError> {
    let src = root.join(SRC_DIR);
    let dependencies = path_dependencies(manifest, case);
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    if src.is_dir() {
        Walk {
            root,
            target_dir: Place::of(target_dir.as_path(), case),
            dependencies: &dependencies,
            case,
            found: &mut found,
            warnings: &mut warnings,
            keep: Keep::Sources,
        }
        .dir(&src, Place::of(&src, case))?;
    }
    Ok((found, warnings))
}

/// Classifies the sources of the package at `root`: the entry files and the
/// body under `src/`, and the integration tests and their helpers under
/// `tests/`, both walked alike, skipping `target_dir` when it lies under
/// either and warning about links to directories and other packages in them.
/// On a Windows `host`, paths and names are compared without regard to case,
/// as its file systems do
/// (`project-layout.md`, "Entry files and package body").
pub fn classify(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
) -> Result<Sources, BuildError> {
    classify_as(root, manifest, target_dir, host, Holder::Own)
}

/// [`classify`] for a dependency of the package being built: a C++20 module
/// interface in its `src/` is warned about and not built, since the user
/// may not be able to change the dependency, and its `tests/`, which are
/// not built, are not looked at for one (`project-layout.md`, "Target
/// files").
pub fn classify_dependency(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
) -> Result<Sources, BuildError> {
    classify_as(root, manifest, target_dir, host, Holder::Dependency)
}

/// Whose sources [`classify_as`] reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// The package being built, or a member of its workspace.
    Own,
    /// A package it depends on.
    Dependency,
}

fn classify_as(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    holder: Holder,
) -> Result<Sources, BuildError> {
    let case = host.name_case();
    let root = paths::lexical(root);
    let src = root.join(SRC_DIR);
    let bin_dir = src.join("bin");
    let (root_place, src_place) = (Place::of(&root, case), Place::of(&src, case));
    let bin_place = Place::of(&bin_dir, case);
    code_dir_is_package(&root, case)?;
    let dependencies = path_dependencies(manifest, case);
    let (mut found, mut warnings) = walk_src(&root, manifest, target_dir, case)?;
    let tests_dir = root.join(TESTS_DIR);
    let mut found_tests = Vec::new();
    if tests_dir.is_dir() {
        Walk {
            root: &root,
            target_dir: Place::of(target_dir.as_path(), case),
            dependencies: &dependencies,
            case,
            found: &mut found_tests,
            warnings: &mut warnings,
            keep: Keep::Sources,
        }
        .dir(&tests_dir, Place::of(&tests_dir, case))?;
    }
    found_tests.sort_by_cached_key(|(p, _)| case.fold(p.as_os_str()));
    let package = &manifest.package.name;
    match holder {
        Holder::Own => {
            // The first in path order, whatever order the file system
            // lists them in: the same file is named on every host.
            if let Some((path, _)) = (found.iter().chain(&found_tests))
                .filter(|(path, _)| module_interface(path))
                .min_by_key(|(path, _)| case.fold(path.as_os_str()))
            {
                return Err(BuildError::ModuleInterface {
                    package: package.clone(),
                    path: shown(&root, path),
                });
            }
        }
        Holder::Dependency => {
            for (path, _) in found.iter().filter(|(path, _)| module_interface(path)) {
                warnings.push(SourceWarning {
                    path: shown(&root, path),
                    why: NotBuilt::ModuleInterface(package.clone()),
                });
            }
            found.retain(|(path, _)| !module_interface(path));
            found_tests.retain(|(path, _)| !module_interface(path));
        }
    }
    let tests_place = Place::of(&tests_dir, case);
    let (integration_tests, test_helpers): (Vec<Source>, Vec<Source>) = {
        let mut direct = Vec::new();
        let mut helpers = Vec::new();
        for (path, place) in found_tests {
            let lang = language(&path).expect("the walk keeps C and C++ sources only");
            let source = Source { path, lang };
            if place
                .parent()
                .is_some_and(|parent| parent.same(&tests_place))
            {
                direct.push(source);
            } else {
                helpers.push(source);
            }
        }
        (direct, helpers)
    };

    found.sort_by_cached_key(|(p, _)| case.fold(p.as_os_str()));
    let in_dir = |p: &Place, dir: &Place| p.parent().is_some_and(|parent| parent.same(dir));
    // A source the file system finds as `src/main.*`, compared as a place
    // so that a name spelled in another case still matches where the file
    // system treats it as the same file.
    let is_main = |path: &Path, place: &Place| {
        in_dir(place, &src_place)
            && path.extension().is_some_and(|ext| {
                place.same(&Place::of(&src.join("main").with_extension(ext), case))
            })
    };
    let is_in_bin = |p: &Place| p.within(&bin_place);
    // The spelling the search found, so one file is one path everywhere.
    let as_found = |p: &Place| {
        found
            .iter()
            .find(|(_, f)| f.same(p))
            .map(|(f, _)| f.clone())
    };

    let mut entries: Vec<Place> = Vec::new();
    let bins = match &manifest.bins {
        Some(listed) => {
            let mut bins = Vec::new();
            for bin in listed {
                let (path, place) = checked_bin_path(&root, (&root_place, &src_place), bin, case)?;
                if !path.is_file() {
                    return Err(BuildError::BinPathMissing {
                        name: bin.name.clone(),
                        path: shown(&root, &path),
                    });
                }
                let Some(lang) = language(&path) else {
                    return Err(BuildError::NotASource {
                        name: bin.name.clone(),
                        path: shown(&root, &path),
                    });
                };
                bins.push(Bin {
                    name: bin.name.clone(),
                    entry: Source {
                        path: as_found(&place).unwrap_or(path),
                        lang,
                    },
                    subsystem: bin.subsystem,
                });
                entries.push(place);
            }
            for (path, place) in &found {
                let listed = entries.iter().any(|e| e.same(place));
                if (is_main(path, place) || is_in_bin(place)) && !listed {
                    warnings.push(SourceWarning {
                        path: shown(&root, path),
                        why: NotBuilt::NotListed,
                    });
                }
            }
            bins
        }
        None => {
            let mut bins = Vec::new();
            let lang = manifest.package.lang;
            let default = Place::of(&root.join(lang.default_entry()), case);
            if let Some(path) = as_found(&default) {
                bins.push(Bin {
                    name: manifest.package.name.clone(),
                    entry: Source { path, lang },
                    subsystem: Subsystem::Console,
                });
                entries.push(default);
            }
            for (path, place) in found.iter().filter(|(_, p)| in_dir(p, &bin_place)) {
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                bins.push(Bin {
                    name,
                    entry: Source {
                        lang: language(path).unwrap_or(lang),
                        path: path.clone(),
                    },
                    subsystem: Subsystem::Console,
                });
                entries.push(place.clone());
            }
            bins
        }
    };
    // A library is something to build without an executable
    // (`project-layout.md`, "Libraries").
    if bins.is_empty() && manifest.lib.is_none() {
        return Err(BuildError::NoExecutable {
            default: manifest.package.lang.default_entry().to_owned(),
        });
    }
    for (i, bin) in bins.iter().enumerate() {
        if let Some(other) = bins[..i].iter().find(|b| case.same(&b.name, &bin.name)) {
            return Err(BuildError::DuplicateName {
                name: bin.name.clone(),
                entries: [
                    shown(&root, &other.entry.path),
                    shown(&root, &bin.entry.path),
                ],
            });
        }
    }

    let body = found
        .into_iter()
        .filter(|(path, place)| {
            !is_main(path, place) && !is_in_bin(place) && !entries.iter().any(|e| e.same(place))
        })
        .filter_map(|(path, _)| {
            let lang = language(&path)?;
            Some(Source { path, lang })
        })
        .collect::<Vec<_>>();
    Ok(Sources {
        bins,
        body,
        integration_tests,
        test_helpers,
        warnings,
    })
}

/// The sources of the package at `root` that the build accepts: [`classify`]'s,
/// its executables' names checked ([`check_executable_names`]), and its
/// body, with `generated` (what its rules make) added, checked
/// ([`check_body`]). The build, compile_commands.json and `cuno metadata`
/// all call this, so none of them describes a package that another refuses
/// (`docs/en/specs/project-layout.md`, "Entry files and package body").
pub fn accepted(
    root: &Path,
    manifest: &Manifest,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    generated: impl IntoIterator<Item = Source>,
) -> Result<Sources, BuildError> {
    let mut sources = classify(root, manifest, target_dir, host)?;
    check_executable_names(root, &sources.bins)?;
    sources.body.extend(generated);
    check_body(root, manifest, &sources.body)?;
    Ok(sources)
}

/// Refuses a library body its kind cannot use: any source in a
/// header-only library, none in a static or shared one (`project-layout.md`,
/// "Libraries"). `body` is the classified body with what the package's
/// rules generate added, which is why [`classify`] does not check this itself
/// (`build.md`, "Custom rules", "What is done with the files made").
pub fn check_body(root: &Path, manifest: &Manifest, body: &[Source]) -> Result<(), BuildError> {
    let root = paths::lexical(root);
    // None of the body would reach a package that depends on a header-only
    // library (`project-layout.md`, "Libraries"). The classified body is in
    // path order and comes first, so the source named is the package's own
    // first by path, or else the first one a rule made.
    if let Some(lib) = &manifest.lib
        && lib.kind == LibKind::HeaderOnly
        && let Some(first) = body.first()
    {
        return Err(BuildError::HeaderOnlyBody {
            source: shown(&root, &first.path),
        });
    }
    // A library with no sources: lib.exe and llvm-lib make no archive, `ar`
    // makes an empty one, and cl makes no import library, each reported as success
    // (`project-layout.md`, "Libraries").
    if let Some(lib) = &manifest.lib
        && matches!(lib.kind, LibKind::Static | LibKind::Shared)
        && body.is_empty()
    {
        return Err(BuildError::EmptyBody {
            kind: lib.kind.as_str(),
        });
    }
    Ok(())
}

/// Refuses an executable of the package at `root` named as a directory
/// the build makes beside the executables, in any case and on any target
/// ([`crate::layout::profile_subdir_named`]): on Linux the executable would
/// be that directory's path, and a project must not build on one system
/// and fail on another (`project-layout.md`, "Entry files and package
/// body"). Checked for the package whose executables are built, not for
/// its dependencies, whose executables are not built.
pub fn check_executable_names(root: &Path, bins: &[Bin]) -> Result<(), BuildError> {
    let root = paths::lexical(root);
    for bin in bins {
        if let Some(dir) = crate::layout::profile_subdir_named(&bin.name) {
            return Err(BuildError::ReservedName {
                name: bin.name.clone(),
                dir,
                entry: shown(&root, &bin.entry.path),
            });
        }
    }
    Ok(())
}

/// A test executable: the package's in-source tests, or one source
/// directly under `tests/` (`docs/en/specs/testing.md`, "Execution").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestExecutable {
    /// Its name, without an extension: the package's for its in-source
    /// tests, `tests-<stem>` for a source under `tests/`
    /// (`docs/en/specs/build.md`, "Output directory").
    pub name: String,
    /// The source under `tests/` it is made from; `None` for the in-source
    /// tests.
    pub file: Option<Source>,
    /// Whether it runs the cuno tests of a `tests/` file whose other
    /// executable runs another framework's (`tests-<stem>-cuno`):
    /// linked with cuno's runtime and its `main` (`docs/en/specs/testing.md`,
    /// "Requirements for B").
    pub cuno_beside: bool,
}

/// The test executables of `package`, whose sources at `root` are
/// `sources`: one for its in-source tests, then one per source directly
/// under `tests/`. Two with the same name, compared without case on a
/// Windows `host`, are an error naming both: one link would overwrite the
/// other and its tests would never run (`build.md`, "Output directory").
pub fn test_executables(
    root: &Path,
    package: &str,
    sources: &Sources,
    beside: bool,
    host: HostOs,
) -> Result<Vec<TestExecutable>, BuildError> {
    let case = host.name_case();
    let mut exes = vec![TestExecutable {
        name: package.to_owned(),
        file: None,
        cuno_beside: false,
    }];
    for source in &sources.integration_tests {
        let stem = source
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        exes.push(TestExecutable {
            name: format!("tests-{stem}"),
            file: Some(source.clone()),
            cuno_beside: false,
        });
        if beside {
            exes.push(TestExecutable {
                name: format!("tests-{stem}-cuno"),
                file: Some(source.clone()),
                cuno_beside: true,
            });
        }
    }
    let made_from = |exe: &TestExecutable| match &exe.file {
        Some(file) => shown(&paths::lexical(root), &file.path),
        None => "src/".to_owned(),
    };
    for (i, exe) in exes.iter().enumerate() {
        if let Some(other) = exes[..i].iter().find(|e| case.same(&e.name, &exe.name)) {
            return Err(BuildError::DuplicateTestName {
                name: exe.name.clone(),
                sources: [made_from(other), made_from(exe)],
            });
        }
    }
    Ok(exes)
}

/// A benchmark executable: one C or C++ file directly in `benches/`
/// (`docs/en/specs/testing.md`, "Benchmarks").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchExecutable {
    /// Its name, without an extension: `benches-<stem>`
    /// (`docs/en/specs/build.md`, "Output directory").
    pub name: String,
    /// The file it is made from.
    pub file: Source,
}

/// The benchmark executables of the package at `root`: one per C or C++
/// file directly in `benches/`, in path order; none when there is no
/// `benches/`. Two of one name (`a.c` and `a.cpp`), compared without case on
/// a Windows `host`, are an error naming both, as one link would overwrite
/// the other.
pub fn bench_executables(root: &Path, host: HostOs) -> Result<Vec<BenchExecutable>, BuildError> {
    let case = host.name_case();
    let root = paths::lexical(root);
    let dir = root.join(BENCHES_DIR);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let unreadable = |e: std::io::Error| BuildError::Unreadable {
        dir: shown(&root, &dir),
        reason: e.to_string(),
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        if let Some(lang) = language(&path).filter(|_| path.is_file()) {
            files.push(Source { path, lang });
        }
    }
    files.sort_by_cached_key(|s| case.fold(s.path.as_os_str()));
    let mut exes: Vec<BenchExecutable> = Vec::new();
    for file in files {
        let stem = file
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = format!("benches-{stem}");
        if let Some(other) = exes.iter().find(|e| case.same(&e.name, &name)) {
            return Err(BuildError::DuplicateBenchName {
                name,
                sources: [shown(&root, &other.file.path), shown(&root, &file.path)],
            });
        }
        exes.push(BenchExecutable { name, file });
    }
    Ok(exes)
}

/// A file a [`Walk`] kept, with where it leads. The place is worked out
/// once, when the file is found, so that sorting, dropping duplicates and
/// classifying ask nothing more of the file system.
type Found = (PathBuf, Place);

/// The search of `src/` for sources.
struct Walk<'a> {
    root: &'a Path,
    target_dir: Place,
    /// The package's own `path` dependencies. A nested package that is one
    /// of them is still not walked, and is not warned about: it is built as
    /// a dependency.
    dependencies: &'a [Place],
    case: NameCase,
    found: &'a mut Vec<Found>,
    warnings: &'a mut Vec<SourceWarning>,
    keep: Keep,
}

/// `bin`'s lexical path and where it leads, once it is known to belong to
/// the package: inside the project (`root`, or `src/`, which is the
/// project's own even when it is a link leading out of it; the two given
/// as `places`), and in no other package. [`classify`], for the build, and
/// [`code_files`], for fmt and lint, both call this, so a check added later
/// holds for the build, fmt and lint alike (`project-layout.md`, "Entry
/// files and package body").
fn checked_bin_path(
    root: &Path,
    places: (&Place, &Place),
    bin: &cuno_manifest::Bin,
    case: NameCase,
) -> Result<(PathBuf, Place), BuildError> {
    let (root_place, src_place) = places;
    let path = paths::lexical(&bin.path);
    let place = Place::of(&path, case);
    if !place.within(root_place) && !place.within(src_place) {
        return Err(BuildError::OutsideProject {
            name: bin.name.clone(),
            path,
        });
    }
    if let Some((package, manifest)) = another_package(places, &path, case) {
        let under = |p: &Path| shown_below(root, places, p, case);
        return Err(BuildError::InAnotherPackage {
            name: bin.name.clone(),
            path: under(&path),
            package: under(&package),
            manifest,
        });
    }
    Ok((path, place))
}

/// The directories `manifest` names as `path` dependencies, as the host's
/// file system compares names (`case`). They are read from `Cuno.toml`
/// alone, already absolute and lexically normal, so that `cuno fmt` needs
/// no resolution to know them; a Git or URL dependency lives in the cache,
/// never under the package, and is left out.
fn path_dependencies(manifest: &Manifest, case: NameCase) -> Vec<Place> {
    manifest
        .dependencies
        .values()
        .filter_map(|d| match &d.source {
            cuno_manifest::DependencySource::Path(path) => Some(Place::of(path, case)),
            cuno_manifest::DependencySource::Git { .. }
            | cuno_manifest::DependencySource::Url { .. }
            | cuno_manifest::DependencySource::Index => None,
        })
        .collect()
}

/// What a [`Walk`] collects.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// The sources a build compiles.
    Sources,
    /// The package's code, headers included.
    Code,
}

impl Walk<'_> {
    /// The files directly in `dir`, none below it. `place` must be
    /// `Place::of(dir)`: the caller holds it already, and every file found
    /// takes its place from it, so a wrong one is not an error but files
    /// compared as the wrong places.
    fn files(&mut self, dir: &Path, place: Place) -> Result<(), BuildError> {
        if place.same(&self.target_dir) {
            return Ok(());
        }
        for (path, kind) in listing(self.root, dir)? {
            self.file(path, kind, &place);
        }
        Ok(())
    }

    /// Keeps `path`, an entry of type `kind` in the directory whose place is
    /// `dir`, if it is a file this walk collects. A plain file's place is
    /// `dir` joined with the name the listing gives, which the file system
    /// spells, so it is what [`Place::of`] would give without asking the
    /// file system again. A link to a file is resolved whole with
    /// [`Place::of`], because its place is where it leads, not where it is
    /// listed. A plain file also falls back to [`Place::of`] when `dir` does
    /// not exist in full ([`Place::listed_child`] gives `None`).
    fn file(&mut self, path: PathBuf, kind: std::fs::FileType, dir: &Place) {
        if !self.keeps(&path) {
            return;
        }
        let place = if kind.is_file() {
            path.file_name().and_then(|name| dir.listed_child(name))
        } else if kind.is_symlink() && path.is_file() {
            None
        } else {
            return;
        };
        let place = place.unwrap_or_else(|| Place::of(&path, self.case));
        self.found.push((path, place));
    }

    /// Whether a file is one this walk collects.
    fn keeps(&self, path: &Path) -> bool {
        match self.keep {
            // A module interface is kept so that `classify` can refuse it.
            Keep::Sources => language(path).is_some() || module_interface(path),
            // The package's language does not decide whether a file is
            // kept, only what a `.h` is read as.
            Keep::Code => code_language(path, Lang::Cxx).is_some(),
        }
    }

    /// Every C or C++ source under `dir`, skipping the target directory. A
    /// link to a directory is warned about and not followed, so a link
    /// cycle cannot make this run forever and no file outside the project
    /// joins the build unannounced. A directory with its own Cuno.toml is
    /// another package and not walked; one that cannot be read is an
    /// error. Hidden directories are walked like any other.
    ///
    /// `place` must be `Place::of(dir)`, as for [`Walk::files`].
    fn dir(&mut self, dir: &Path, place: Place) -> Result<(), BuildError> {
        if place.same(&self.target_dir) {
            return Ok(());
        }
        for (path, kind) in listing(self.root, dir)? {
            if kind.is_symlink() && path.is_dir() {
                self.warnings.push(SourceWarning {
                    path: shown(self.root, &path),
                    why: NotBuilt::DirectoryLink,
                });
            } else if kind.is_dir() {
                // A directory with its own Cuno.toml is another package, for
                // the build and for fmt and lint alike: built by one and not
                // the others, its code would ship unformatted and unanalysed
                // while both report success (`docs/en/specs/project-layout.md`,
                // "Source collection and linking").
                //
                // Not a link, so its listed name joined to `dir`'s place is
                // where it leads.
                let child_place = (path.file_name().and_then(|name| place.listed_child(name)))
                    .unwrap_or_else(|| Place::of(&path, self.case));
                if let Some(manifest) = manifest_name(&path, self.case) {
                    // One the package names as a `path` dependency is built
                    // as that: no warning, and still not walked, as this
                    // branch never walks it (`project-layout.md`, "Entry
                    // files and package body"). Only the directory itself
                    // counts: one that merely holds a dependency is another
                    // package as before. An entry file inside a dependency
                    // stays an error (`another_package`), since the package's
                    // own code never comes from it.
                    let dependency = self.dependencies.iter().any(|d| d.same(&child_place));
                    if !dependency
                        && [SRC_DIR, TESTS_DIR]
                            .iter()
                            .any(|d| child_place.within(&Place::of(&self.root.join(d), self.case)))
                    {
                        self.warnings.push(SourceWarning {
                            path: shown(self.root, &path),
                            why: NotBuilt::AnotherPackage(manifest),
                        });
                    }
                } else {
                    self.dir(&path, child_place)?;
                }
            } else {
                self.file(path, kind, &place);
            }
        }
        Ok(())
    }
}

/// The entries of `dir` with their types, as its listing gives them; an
/// error names `dir` relative to `root`.
fn listing(root: &Path, dir: &Path) -> Result<Vec<(PathBuf, std::fs::FileType)>, BuildError> {
    let unreadable = |e: std::io::Error| BuildError::Unreadable {
        dir: shown(root, dir),
        reason: e.to_string(),
    };
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        entries.push((entry.path(), entry.file_type().map_err(unreadable)?));
    }
    Ok(entries)
}

/// The name of the manifest in `dir`, as on disk, when `dir` is a package.
/// On a case-sensitive file system this includes a manifest named in
/// another case, as finding the project treats it
/// (`docs/en/specs/manifest.md`, "File layout").
fn manifest_name(dir: &Path, case: NameCase) -> Option<String> {
    cuno_manifest::manifest_in(dir, case).file_name()
}

/// The directory below the project holding its own `Cuno.toml` that
/// `path` lies in (another package), the nearest first, if there is one
/// (`docs/en/specs/project-layout.md`, "Entry files and package body").
/// The walk goes up the directories of where `path` leads, links followed,
/// since a path is the place it leads to (the same section); it goes on
/// while each is inside the root or `src/`, which may lead out of the
/// project, compared as the host's file systems compare: the places
/// `checked_bin_path` accepted `path` in (`docs/en/specs/manifest.md`,
/// "File layout"). It stops at `src/` as at the root: a linked `src/` is
/// the project's own wherever it leads, and `code_dir_is_package` judges
/// `src/` itself. An entry file that is itself a link is judged by the
/// directory it sits in, as fmt and lint read it there, so the build and
/// they cannot disagree about it.
fn another_package(
    (root, src): (&Place, &Place),
    path: &Path,
    case: NameCase,
) -> Option<(PathBuf, String)> {
    let dir = path.parent().unwrap_or(path);
    paths::leads_to(dir)
        .join(path.file_name().unwrap_or_default())
        .ancestors()
        .skip(1)
        .take_while(|dir| {
            let place = Place::of(dir, case);
            !place.same(root) && !place.same(src) && (place.within(root) || place.within(src))
        })
        .find_map(|dir| manifest_name(dir, case).map(|m| (dir.to_owned(), m)))
}

/// `path`, below the project, as an error shows it. Written under `root`
/// as `root` is spelled, it is the rest as written, so a link in it is not
/// replaced by where it leads; otherwise (the root spelled another way, or
/// a path through `src/`) it is relative to the root, or under `src/`, as
/// the file system names it.
fn shown_below(
    root: &Path,
    (root_place, src_place): (&Place, &Place),
    path: &Path,
    case: NameCase,
) -> String {
    if let Ok(rest) = path.strip_prefix(root) {
        return shown(Path::new(""), rest);
    }
    let place = Place::of(path, case);
    if let Some(rest) = place.relative(root_place) {
        return shown(Path::new(""), &rest);
    }
    if let Some(rest) = place.relative(src_place) {
        return shown(Path::new(""), &Path::new(SRC_DIR).join(rest));
    }
    shown(root, path)
}

/// An error if `src/` or `tests/` holds its own `Cuno.toml`: the package's
/// code would be another package, which the build would compile and fmt and
/// lint leave out (`docs/en/specs/project-layout.md`, "Entry files and
/// package body").
fn code_dir_is_package(root: &Path, case: NameCase) -> Result<(), BuildError> {
    match [SRC_DIR, TESTS_DIR]
        .into_iter()
        .find_map(|d| manifest_name(&root.join(d), case).map(|m| (d, m)))
    {
        Some((dir, manifest)) => Err(BuildError::CodeDirIsPackage {
            dir: dir.to_owned(),
            manifest,
        }),
        None => Ok(()),
    }
}

/// `path` relative to `root` with `/` separators, as messages show it.
/// A path not under `root` as spelled is the path as written, with `/` for
/// `\\`, never its prefix and root joined as names.
pub(crate) fn shown(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) => relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.to_string_lossy().replace('\\', "/"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuno_toolchain::HostOs;

    /// A benchmark executable for each C and C++ file directly in
    /// `benches/`, in path order and named `benches-<stem>`: not its
    /// headers, nor what is in its subdirectories; none without `benches/`;
    /// and two files of one stem are an error naming both.
    ///
    /// Mutation: take headers or subdirectories' files; keep the order the
    /// directory gives; let two files of one stem through, or name them
    /// differently; this test fails.
    #[test]
    fn benches_are_the_files_directly_in_benches() {
        let (_dir, root, _) = project(
            "c",
            "",
            &[
                "benches/b.cpp",
                "benches/a.c",
                "benches/a.h",
                "benches/sub/c.c",
            ],
        );
        let exes = bench_executables(&root, HostOs::current()).unwrap();
        let named: Vec<(&str, Lang)> = exes
            .iter()
            .map(|e| (e.name.as_str(), e.file.lang))
            .collect();
        assert_eq!(named, [("benches-a", Lang::C), ("benches-b", Lang::Cxx)]);
        let (_none, bare, _) = project("c", "", &["src/lib.c"]);
        assert!(
            bench_executables(&bare, HostOs::current())
                .unwrap()
                .is_empty()
        );
        let (_twice, twice, _) = project("c", "", &["benches/a.c", "benches/a.cpp"]);
        let error = bench_executables(&twice, HostOs::current()).unwrap_err();
        assert_eq!(
            (error.to_string(), cuno_core::CunoError::help(&error)),
            (
                "two benchmark executables are named `benches-a`: benches/a.c and benches/a.cpp"
                    .to_owned(),
                Some("rename one of the files in benches/".to_owned())
            )
        );
    }

    /// A project at a temporary root with `files` (each empty) and a
    /// `Cuno.toml` of `[package]` plus `extra`.
    fn project(lang: &str, extra: &str, files: &[&str]) -> (tempfile::TempDir, PathBuf, Manifest) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let toml = format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}\n{extra}",
            match lang {
                "c" => "c-std = \"c17\"",
                _ => "cxx-std = \"c++20\"",
            }
        );
        let manifest = cuno_manifest::parse_manifest(&toml, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        (dir, root, manifest)
    }

    fn names(sources: &Sources) -> Vec<&str> {
        sources.bins.iter().map(|b| b.name.as_str()).collect()
    }

    fn body(root: &Path, sources: &Sources) -> Vec<(String, Lang)> {
        sources
            .body
            .iter()
            .map(|s| (shown(root, &s.path), s.lang))
            .collect()
    }

    /// Without `[[bin]]`: the default entry file named after the package, each
    /// source directly in `src/bin/` named after its stem, and the body is the
    /// rest of `src/`, each source in the language of its extension.
    ///
    /// Mutations:
    /// - leave `src/main.*` or anything under `src/bin/` in the body
    /// - detect `src/bin/` recursively
    /// - name a bin after its directory
    /// - give a source the package's language
    ///
    /// Each makes this test fail.
    #[test]
    fn without_bin_the_default_and_src_bin_are_the_executables() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/main.c",
                "src/bin/tool.cpp",
                "src/bin/nested/helper.cpp",
                "src/util.cpp",
                "src/a/legacy.c",
                "src/notes.txt",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(names(&s), ["app", "tool"]);
        assert_eq!(s.bins[0].entry.path, root.join("src/main.cpp"));
        assert_eq!(s.bins[1].entry.lang, Lang::Cxx);
        assert_eq!(
            body(&root, &s),
            [
                ("src/a/legacy.c".to_owned(), Lang::C),
                ("src/util.cpp".to_owned(), Lang::Cxx)
            ]
        );
        assert!(s.warnings.is_empty());
    }

    /// A C package's default entry file is `src/main.c`.
    ///
    /// Mutation: look for `src/main.cpp` whatever the package's language; this
    /// test fails.
    #[test]
    fn a_c_package_starts_at_main_c() {
        let (_d, root, m) = project("c", "", &["src/main.c", "src/util.c"]);
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(
            s.bins[0].entry,
            Source {
                path: root.join("src/main.c"),
                lang: Lang::C
            }
        );
        assert_eq!(body(&root, &s), [("src/util.c".to_owned(), Lang::C)]);
    }

    /// With `[[bin]]`: only what it lists is built, its entry files leave the
    /// body, and each unlisted `src/main.*` / `src/bin/` source is warned
    /// about.
    ///
    /// Mutation: keep detecting with `[[bin]]` written, leave a listed entry
    /// in the body, or warn about nothing; this test fails.
    #[test]
    fn bin_lists_the_executables_and_warns_about_the_rest() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"game\"\npath = \"src/game.cpp\"\nsubsystem = \"windows\"\n",
            &[
                "src/main.cpp",
                "src/bin/tool.cpp",
                "src/game.cpp",
                "src/util.cpp",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(names(&s), ["game"]);
        assert_eq!(s.bins[0].subsystem, Subsystem::Windows);
        assert_eq!(body(&root, &s), [("src/util.cpp".to_owned(), Lang::Cxx)]);
        let warned: Vec<String> = s.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(
            warned,
            [
                "src/bin/tool.cpp is not built: [[bin]] is written and does not list it",
                "src/main.cpp is not built: [[bin]] is written and does not list it"
            ]
        );
    }

    /// Every file of the package's code is listed, each once and in path
    /// order: the four directories, the directory of a `[[bin]] path` outside
    /// them with the header beside it, every extension `dev-tools.md` names
    /// and nothing else, a `.h` in the package's language
    /// (`project-layout.md`, "Where the package's code lives").
    ///
    /// Mutations:
    /// - leave out a directory, the `[[bin]]` directory or an extension
    /// - keep a file of another kind
    /// - read a `.h` as C++ in a C package
    /// - list a file twice
    ///
    /// Each makes this test fail.
    #[test]
    fn the_code_is_every_c_and_cpp_file_where_the_package_keeps_it() {
        let (_d, root, m) = project(
            "c",
            "[[bin]]
name = \"tool\"
path = \"tools/tool.c\"
",
            &[
                "src/main.c",
                "src/a.h",
                "tests/t.cpp",
                "tests/t.hpp",
                "examples/e.cc",
                "examples/e.hh",
                "benches/b.cxx",
                "benches/b.hxx",
                "benches/b.inl",
                "tools/tool.c",
                "tools/tool.h",
                "src/notes.txt",
                "docs/x.c",
            ],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<(String, Lang)> = code
            .files
            .iter()
            .map(|f| (shown(&root, &f.path), f.lang))
            .collect();
        let want = [
            ("benches/b.cxx", Lang::Cxx),
            ("benches/b.hxx", Lang::Cxx),
            ("benches/b.inl", Lang::Cxx),
            ("examples/e.cc", Lang::Cxx),
            ("examples/e.hh", Lang::Cxx),
            ("src/a.h", Lang::C),
            ("src/main.c", Lang::C),
            ("tests/t.cpp", Lang::Cxx),
            ("tests/t.hpp", Lang::Cxx),
            ("tools/tool.c", Lang::C),
            ("tools/tool.h", Lang::C),
        ]
        .map(|(p, l)| (p.to_owned(), l));
        assert_eq!(got, want);
    }

    /// The output directory, on Windows named in another case, and another
    /// package under `examples/` are not the package's code.
    ///
    /// Mutation: compare the output directory by spelling, or walk into a
    /// directory with its own `Cuno.toml`; this test fails.
    #[test]
    fn the_code_leaves_out_the_output_directory_and_other_packages() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/out/stale.cpp",
                "examples/other/Cuno.toml",
                "examples/other/src/main.cpp",
            ],
        );
        // Only Windows' file systems find `SRC/OUT` as `src/out`.
        let out = if cfg!(windows) { "SRC/OUT" } else { "src/out" };
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join(out)),
            HostOs::current(),
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["src/main.cpp"]);
    }

    /// A `[[bin]] path` outside the project is refused, as classification
    /// refuses it, rather than its directory walked: fmt would rewrite files
    /// that are not the package's.
    ///
    /// Mutation: walk the directory of an entry file outside the project;
    /// this test fails.
    #[test]
    fn the_code_refuses_an_entry_file_outside_the_project() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"x\"
path = \"../elsewhere/x.cpp\"
",
            &["src/main.cpp"],
        );
        let err = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap_err();
        assert!(matches!(err, BuildError::OutsideProject { .. }), "{err:?}");
    }

    /// A `[[bin]] path` outside the code directories gives the files directly
    /// beside it and nothing below them: at the root, not `.git/` or
    /// `vendor/` (`project-layout.md`, "Where the package's code lives").
    ///
    /// Mutation: walk the directory of such an entry file recursively; this
    /// test fails.
    #[test]
    fn an_entry_outside_the_code_directories_brings_only_its_neighbours() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"app\"
path = \"main.cpp\"
",
            &[
                "main.cpp",
                "util.hpp",
                ".git/x.cpp",
                "vendor/v.c",
                "src/a.cpp",
            ],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["main.cpp", "src/a.cpp", "util.hpp"]);
    }

    /// A code directory other than `src/` and `tests/` that holds its own
    /// `Cuno.toml` is another package and is left out; the root's own
    /// `Cuno.toml` does not leave out the files beside it.
    ///
    /// Mutation: check `Cuno.toml` only below the directories walked, or
    /// leave out the root for its own; this test fails.
    #[test]
    fn a_place_holding_its_own_manifest_is_another_package() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"app\"
path = \"main.cpp\"
",
            &[
                "main.cpp",
                "src/a.cpp",
                "examples/Cuno.toml",
                "examples/e.cpp",
            ],
        );
        // The project's own manifest is on disk, as it is in a real project.
        std::fs::write(root.join("Cuno.toml"), "").unwrap();
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["main.cpp", "src/a.cpp"]);
    }

    /// Where names differ by case, a lowercase `cuno.toml` marks another
    /// package too, as finding the project treats it: its code is not
    /// gathered as this package's (`manifest.md`, "File layout").
    ///
    /// Mutation: look only for `Cuno.toml` at a package's boundary; this
    /// test fails.
    #[test]
    fn a_lowercase_manifest_marks_another_package_where_case_matters() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"app\"\npath = \"main.cpp\"\n",
            &["main.cpp", "examples/cuno.toml", "examples/e.cpp"],
        );
        std::fs::write(root.join("Cuno.toml"), "").unwrap();
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Linux,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["main.cpp"]);
    }

    /// Two `[[bin]] path`s in one directory list its files once.
    ///
    /// Mutation: list a file twice when it is reached twice; this test fails.
    #[test]
    fn the_code_lists_each_file_once() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"a\"
path = \"tools/a.cpp\"
             [[bin]]
name = \"b\"
path = \"tools/b.cpp\"
",
            &["tools/a.cpp", "tools/b.cpp"],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["tools/a.cpp", "tools/b.cpp"]);
    }

    /// Classification keeps sources and nothing else: a header in `src/` or
    /// under `tests/` is not a source, though the package's code lists it.
    ///
    /// Mutation: let classification keep what the code list keeps; this
    /// test fails.
    #[test]
    fn classification_keeps_no_header() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/a.h",
                "src/b.hpp",
                "tests/t.cpp",
                "tests/common/h.hpp",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
        assert!(s.test_helpers.is_empty(), "{:?}", s.test_helpers);
        assert_eq!(s.integration_tests.len(), 1);
    }

    /// A target directory under `src/` is not read as sources.
    ///
    /// Mutation: walk into the target directory; this test fails.
    #[test]
    fn the_target_directory_is_not_a_source() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/out/stale.cpp"]);
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("src/out")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
    }

    /// A C++20 module interface under `src/` or `tests/`, by any of its four
    /// extensions in any case, stops classification with an error that
    /// names the first in path order and exits 3; a package without one, or
    /// a `.cpp` beside a module that is not there, classifies as before
    /// (`docs/en/specs/project-layout.md`, "Target files"; #1124).
    ///
    /// Mutations, each failing this test:
    /// - drop an extension from `module_interface`, or compare its case
    /// - keep dropping module interfaces in the walk
    /// - look in `src/` alone
    /// - give the error another exit class
    #[test]
    fn a_module_interface_is_refused_by_name() {
        let refused = |files: &[&str]| {
            let (_d, root, m) = project("c++", "", files);
            classify(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                HostOs::Windows,
            )
            .map(|s| s.body.len())
            .map_err(|e| (e.to_string(), cuno_core::CunoError::exit_class(&e)))
        };
        for name in [
            "greet.cppm",
            "greet.ixx",
            "greet.mpp",
            "greet.c++m",
            "Greet.IXX",
        ] {
            assert_eq!(
                refused(&["src/main.cpp", &format!("src/{name}")]),
                Err((
                    format!(
                        "`src/{name}` in `app` is a C++20 module interface, which cuno does not build yet"
                    ),
                    cuno_core::ExitClass::Setup
                )),
                "{name}"
            );
        }
        assert_eq!(
            refused(&["src/main.cpp", "src/b.ixx", "src/a.cppm"]).map_err(|e| e.0),
            Err(
                "`src/a.cppm` in `app` is a C++20 module interface, which cuno does not build yet"
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&["src/main.cpp", "tests/t.ixx"]).map_err(|e| e.0),
            Err(
                "`tests/t.ixx` in `app` is a C++20 module interface, which cuno does not build yet"
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&["src/main.cpp", "src/greet.cpp", "src/greet.h"]),
            Ok(1)
        );
    }

    /// A `[lib]` with no executable builds; a static one with no source in
    /// its body is refused; a header-only one with a source in its body is
    /// refused, naming the first by path, while its entry files and tests
    /// are not the body.
    ///
    /// Mutations:
    /// - refuse `[lib]` with no executable
    /// - accept an empty static or shared body
    /// - accept a header-only body
    /// - name the last source
    ///
    /// Each makes this test fail.
    #[test]
    fn a_library_needs_no_executable_and_header_only_has_no_body() {
        let classified = |extra: &str, files: &[&str]| {
            let (_d, root, m) = project("c++", extra, files);
            classify(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                HostOs::Windows,
            )
            .and_then(|s| check_body(&root, &m, &s.body).map(|()| s.body.len()))
            .map_err(|e| (e.to_string(), cuno_core::CunoError::help(&e)))
        };
        assert_eq!(classified("[lib]\n", &["src/util.cpp"]), Ok(1));
        assert_eq!(
            classified("[lib]\nkind = \"shared\"\n", &["src/main.cpp"]).map_err(|e| e.0),
            Err("[lib] kind is \"shared\", but the package body has no source".to_owned())
        );
        assert_eq!(
            classified("[lib]\n", &["src/main.cpp", "tests/t.cpp", "src/x.h"]),
            Err((
                "[lib] kind is \"static\", but the package body has no source".to_owned(),
                Some("add a source to src/, or make the library \"header-only\"".to_owned())
            ))
        );
        assert_eq!(
            classified(
                "[lib]\nkind = \"header-only\"\n",
                &["src/main.cpp", "tests/t.cpp", "src/x.h"]
            ),
            Ok(0)
        );
        assert_eq!(
            classified(
                "[lib]\nkind = \"header-only\"\n",
                &["src/b.cpp", "src/a/z.c", "src/main.cpp"]
            ),
            Err((
                "[lib] kind is \"header-only\", but src/a/z.c is a source of the package body"
                    .to_owned(),
                Some("make the library \"static\", or move the file out of src/".to_owned())
            ))
        );
    }

    /// A library's public headers are code.
    ///
    /// Mutation: leave the public headers out; this test fails.
    #[test]
    fn public_headers_are_code() {
        let (_d, root, m) = project(
            "c++",
            "[lib]\npublic-headers = [\"api\"]\n",
            &["api/app/app.h", "src/main.cpp"],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let shown: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(shown, ["api/app/app.h", "src/main.cpp"]);
    }

    /// An executable named as a directory the build makes beside the
    /// executables is refused with its entry file, whether named by
    /// `[[bin]]` or by `src/bin/`, in any case: on every system, so that a
    /// project does not build on one and fail on another (#152;
    /// `project-layout.md`, "Entry files and package body").
    ///
    /// Mutation: allow the reserved names (return `Ok(())` from
    /// `check_executable_names`), or compare with case; this test fails.
    #[test]
    fn an_executable_named_as_a_profile_directory_is_refused() {
        let checked = |extra: &str, files: &[&str]| {
            let (_d, root, m) = project("c++", extra, files);
            let s = classify(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                HostOs::current(),
            )
            .unwrap();
            check_executable_names(&root, &s.bins)
                .map_err(|e| (e.to_string(), cuno_core::CunoError::help(&e).unwrap()))
        };
        let help = "name the executable otherwise with [[bin]] name; bench, coverage, gen, lib, obj and test are cuno's";
        assert_eq!(
            checked("", &["src/main.cpp", "src/bin/test.cpp"]),
            Err((
                "an executable cannot be named `test`, as cuno keeps its `test` directory beside the executables (src/bin/test.cpp)".to_owned(),
                help.to_owned()
            ))
        );
        for (name, dir) in [
            ("obj", "obj"),
            ("Lib", "lib"),
            ("GEN", "gen"),
            ("Test", "test"),
            ("bench", "bench"),
            ("Coverage", "coverage"),
        ] {
            let bin = format!("[[bin]]\nname = \"{name}\"\npath = \"src/main.cpp\"\n");
            let (message, _) = checked(&bin, &["src/main.cpp"]).unwrap_err();
            assert!(
                message.starts_with(&format!(
                    "an executable cannot be named `{name}`, as cuno keeps its `{dir}` directory"
                )),
                "{message}"
            );
        }
        assert!(checked("", &["src/main.cpp", "src/bin/tests.cpp"]).is_ok());
    }

    /// Mutation: accept any of these layouts, or report them as another
    /// error; this test fails.
    #[test]
    fn layouts_that_cannot_be_built_are_errors() {
        let message = |lang: &str, extra: &str, files: &[&str]| {
            let (_d, root, m) = project(lang, extra, files);
            let error = classify(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                HostOs::Windows,
            )
            .unwrap_err();
            (error.to_string(), cuno_core::CunoError::help(&error))
        };
        assert_eq!(
            message("c++", "", &["src/util.cpp"]),
            (
                "no executable to build".to_owned(),
                Some("add src/main.cpp, or list one in [[bin]]".to_owned())
            )
        );
        assert_eq!(
            message("c", "", &["src/util.c"]).1,
            Some("add src/main.c, or list one in [[bin]]".to_owned())
        );
        assert_eq!(
            message("c++", "[[bin]]\nname = \"x\"\npath = \"src/x.cpp\"\n", &[]).0,
            "[[bin]] `x` is src/x.cpp, but there is no file there"
        );
        assert!(
            message("c++", "[[bin]]\nname = \"x\"\npath = \"../x.cpp\"\n", &[])
                .0
                .starts_with("the entry file of `x` is outside the project: ")
        );
        assert_eq!(
            message("c++", "", &["src/main.cpp", "src/bin/app.cpp"]).0,
            "two executables are named `app`: src/main.cpp and src/bin/app.cpp"
        );
    }

    /// Mutation: change the language any extension gives, or accept a
    /// non-source extension; this test fails.
    #[test]
    fn the_extension_gives_the_language() {
        for (file, lang) in [
            ("a.c", Some(Lang::C)),
            ("a.cpp", Some(Lang::Cxx)),
            ("a.cc", Some(Lang::Cxx)),
            ("a.cxx", Some(Lang::Cxx)),
            ("a.CPP", Some(Lang::Cxx)),
            ("a.h", None),
            ("a.hpp", None),
            ("a", None),
        ] {
            assert_eq!(language(Path::new(file)), lang, "{file}");
        }
    }

    /// On Windows one file is one source whatever its spelling: `src/Main.cpp`
    /// is the default entry and leaves the body, a `[[bin]] path` written in
    /// another case is the file found and leaves the body, and a target
    /// directory spelled in another case is still skipped.
    ///
    /// Mutation: compare any of these paths with case; this test fails.
    // Windows only: it needs a case-insensitive file system, as Windows'
    // are and Linux's are not.
    #[cfg(windows)]
    #[test]
    fn one_file_is_one_source_in_any_case() {
        let (_d, root, m) = project("c++", "", &["src/Main.cpp", "src/util.cpp"]);
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(s.bins[0].entry.path, root.join("src/Main.cpp"));
        assert_eq!(body(&root, &s), [("src/util.cpp".to_owned(), Lang::Cxx)]);

        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"tool\"\npath = \"SRC/Tool.cpp\"\n[[bin]]\nname = \"app\"\npath = \"SRC/MAIN.cpp\"\n",
            &["src/tool.cpp", "src/main.cpp", "src/util.cpp"],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(s.bins[0].entry.path, root.join("src/tool.cpp"));
        assert_eq!(body(&root, &s), [("src/util.cpp".to_owned(), Lang::Cxx)]);
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);

        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/out/stale.cpp"]);
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("SRC/OUT")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
    }

    /// Executable names that differ only in case are the same file on Windows,
    /// and a duplicate among `[[bin]]` entries is one too.
    ///
    /// Mutation: compare names with case, or without case on every host, or
    /// check only auto-detected names; this test fails.
    #[test]
    fn names_that_are_one_file_are_duplicates() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/bin/APP.cpp"]);
        let error = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "two executables are named `APP`: src/main.cpp and src/bin/APP.cpp"
        );
        // Elsewhere, `app` and `APP` are two executables.
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Linux,
        )
        .unwrap();
        assert_eq!(names(&s), ["app", "APP"]);
        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"x\"\npath = \"src/a.cpp\"\n[[bin]]\nname = \"x\"\npath = \"src/b.cpp\"\n",
            &["src/a.cpp", "src/b.cpp"],
        );
        let error = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "two executables are named `x`: src/a.cpp and src/b.cpp"
        );
    }

    /// Every executable cuno detects starts as a console program, and so does
    /// a `[[bin]]` that names no subsystem; a listed `src/main.*` / `src/bin/`
    /// entry is not warned about.
    ///
    /// Mutation: default any executable to the windows subsystem, or warn about
    /// a listed entry; this test fails.
    #[test]
    fn detected_and_unspecified_executables_are_console_programs() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/bin/tool.cpp"]);
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(
            s.bins.iter().all(|b| b.subsystem == Subsystem::Console),
            "{:?}",
            s.bins
        );

        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"app\"\npath = \"src/main.cpp\"\n[[bin]]\nname = \"tool\"\npath = \"src/bin/tool.cpp\"\n",
            &["src/main.cpp", "src/bin/tool.cpp"],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(
            s.bins.iter().all(|b| b.subsystem == Subsystem::Console),
            "{:?}",
            s.bins
        );
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    }

    /// The body is in path order whatever order the files were made in.
    ///
    /// Mutation: keep the order the directory listing gives; this test fails
    /// where the listing is not sorted.
    #[test]
    fn the_body_is_in_path_order() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/z.cpp",
                "src/b/y.cpp",
                "src/a.cpp",
                "src/M.cpp",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let order: Vec<String> = body(&root, &s).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            order,
            ["src/a.cpp", "src/b/y.cpp", "src/M.cpp", "src/z.cpp"]
        );
    }

    /// A `[[bin]] path` that is not a C or C++ source is an error.
    ///
    /// Mutation: give it the package's language instead; this test fails.
    #[test]
    fn a_bin_path_must_be_a_source() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]\nname = \"x\"\npath = \"README.md\"\n",
            &["README.md"],
        );
        let error = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "[[bin]] `x` is README.md, which is not a C or C++ source"
        );
    }

    /// A link to a directory under `src/` is warned about and not read.
    ///
    /// Mutation: follow it, or skip it without a warning; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_directory_link_is_warned_about_and_not_read() {
        let (dir, root, m) = project("c++", "", &["src/main.cpp", "ext/lib.cpp"]);
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("src").join("lib"))
            .arg(root.join("ext"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
        let warned: Vec<String> = s.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(warned, ["src/lib is not read: it is a link to a directory"]);
        drop(dir);
    }

    /// Every layout error is a setup problem with help on how to fix it, except
    /// a directory that cannot be read, whose reason is the help.
    ///
    /// Mutation: change any error's exit class, or drop any help; this test
    /// fails.
    #[test]
    fn layout_errors_exit_3_with_help() {
        use cuno_core::{CunoError, ExitClass};
        let errors = [
            BuildError::NoExecutable {
                default: "src/main.cpp".into(),
            },
            BuildError::BinPathMissing {
                name: "x".into(),
                path: "src/x.cpp".into(),
            },
            BuildError::NotASource {
                name: "x".into(),
                path: "x.txt".into(),
            },
            BuildError::OutsideProject {
                name: "x".into(),
                path: "D:/x.cpp".into(),
            },
            BuildError::DuplicateName {
                name: "x".into(),
                entries: ["a".into(), "b".into()],
            },
            BuildError::Unreadable {
                dir: "src".into(),
                reason: "denied".into(),
            },
        ];
        let helps: Vec<Option<String>> = errors.iter().map(|e| e.help()).collect();
        assert_eq!(
            helps,
            [
                Some("add src/main.cpp, or list one in [[bin]]".to_owned()),
                Some("correct the path of [[bin]] `x`".to_owned()),
                Some("correct the path of [[bin]] `x`".to_owned()),
                Some(
                    "move it into the project, or point [[bin]] path at a file inside it"
                        .to_owned()
                ),
                Some("give one of them another name with [[bin]] name".to_owned()),
                None,
            ]
        );
        for error in &errors {
            assert_eq!(error.exit_class(), ExitClass::Setup, "{error}");
        }
        // A library's layout errors; their help texts are tested where they
        // are refused.
        for error in [
            BuildError::HeaderOnlyBody {
                source: "src/a.cpp".into(),
            },
            BuildError::EmptyBody { kind: "shared" },
        ] {
            assert_eq!(error.exit_class(), ExitClass::Setup, "{error}");
        }
        assert_eq!(errors[5].to_string(), "cannot read src: denied");
    }

    /// Makes `link` a junction to `target`, which needs no privilege on
    /// Windows.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    /// `examples/` that is itself a junction is followed, as `src/` is, and
    /// a junction inside it is warned about and not read
    /// (`project-layout.md`, "Where the package's code lives").
    ///
    /// Mutation: skip a code directory that is a link, or read a link inside
    /// one; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_code_directory_that_is_a_link_is_followed() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp"]);
        let shared = tempfile::tempdir().unwrap();
        std::fs::write(shared.path().join("e.cpp"), "").unwrap();
        std::fs::create_dir(shared.path().join("inner")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("o.cpp"), "").unwrap();
        junction(&shared.path().join("inner").join("deep"), outside.path());
        junction(&root.join("examples"), shared.path());
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["examples/e.cpp", "src/main.cpp"]);
        assert_eq!(code.warnings.len(), 1, "{:?}", code.warnings);
        std::fs::remove_dir(root.join("examples")).unwrap();
        std::fs::remove_dir(shared.path().join("inner").join("deep")).unwrap();
    }

    /// Every file a walk finds carries the place its path leads to: a plain
    /// file, one in a subdirectory, one under a code directory that is a
    /// link, and on Unix a link to a file, which leads elsewhere.
    ///
    /// Mutations:
    /// - give a plain file its directory's place, without its name
    /// - give a link to a file the place of where it is listed
    ///
    /// Each makes this test fail (the second on Unix only).
    #[test]
    fn the_walk_gives_each_file_the_place_its_path_leads_to() {
        let (_d, root, _m) = project("c++", "", &["src/main.cpp", "src/sub/a.cpp", "src/Upper.H"]);
        let shared = tempfile::tempdir().unwrap();
        std::fs::write(shared.path().join("e.cpp"), "").unwrap();
        #[cfg(windows)]
        junction(&root.join("examples"), shared.path());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(shared.path(), root.join("examples")).unwrap();
            std::os::unix::fs::symlink(
                shared.path().join("e.cpp"),
                root.join("src").join("linked.cpp"),
            )
            .unwrap();
        }
        let case = if cfg!(windows) {
            NameCase::Insensitive
        } else {
            NameCase::Sensitive
        };
        let (mut found, mut warnings) = (Vec::new(), Vec::new());
        for dir in ["src", "examples"] {
            let dir = root.join(dir);
            Walk {
                root: &root,
                target_dir: Place::of(&root.join("target"), case),
                dependencies: &[],
                case,
                found: &mut found,
                warnings: &mut warnings,
                keep: Keep::Code,
            }
            .dir(&dir, Place::of(&dir, case))
            .unwrap();
        }
        // main.cpp, sub/a.cpp, Upper.H and examples/e.cpp, and on Unix
        // src/linked.cpp too.
        assert_eq!(found.len(), if cfg!(windows) { 4 } else { 5 }, "{found:?}");
        for (path, place) in &found {
            assert_eq!(place, &Place::of(path, case), "{path:?}");
        }
        #[cfg(windows)]
        std::fs::remove_dir(root.join("examples")).unwrap();
    }

    /// A code directory that is a junction to another lists each file the
    /// two share once, under the spelling first in path order (`examples/`
    /// sorts before `src/`).
    ///
    /// Mutation: drop a file only when its path as written was seen, not
    /// its place; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_directory_reached_twice_lists_its_files_once() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/util.cpp"]);
        junction(&root.join("examples"), &root.join("src"));
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["examples/main.cpp", "examples/util.cpp"]);
        std::fs::remove_dir(root.join("examples")).unwrap();
    }

    /// The directory of a `[[bin]] path` outside the code directories gives
    /// its own files, each under its own place, and nothing that is not a
    /// file: two entry files of one name in two such directories are both
    /// listed, and a directory, or a link to one, named like a source is
    /// not.
    ///
    /// Mutations:
    /// - hand the files of such a directory the root's place
    /// - keep any entry that is not a link, directories included
    /// - keep a link without asking whether it leads to a file
    ///
    /// Each makes this test fail.
    #[test]
    fn the_files_beside_an_outside_entry_are_files_in_their_own_place() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"a\"
path = \"tools/a/main.cpp\"
             [[bin]]
name = \"b\"
path = \"tools/b/main.cpp\"
",
            &[
                "tools/a/main.cpp",
                "tools/b/main.cpp",
                "tools/a/dir.cpp/x.cpp",
            ],
        );
        #[cfg(windows)]
        junction(
            &root.join("tools").join("a").join("link.cpp"),
            &root.join("tools").join("b"),
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("tools/b"), root.join("tools/a/link.cpp")).unwrap();
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["tools/a/main.cpp", "tools/b/main.cpp"]);
        #[cfg(windows)]
        std::fs::remove_dir(root.join("tools").join("a").join("link.cpp")).unwrap();
    }

    /// The directory of a `[[bin]] path` that is the target directory gives
    /// no files: what the build writes there is not the package's code.
    ///
    /// Mutation: skip the target directory only when it is walked below;
    /// this test fails.
    #[test]
    fn an_outside_entry_in_the_target_directory_brings_no_neighbours() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"tool\"
path = \"out/tool.cpp\"
",
            &["out/tool.cpp", "out/stale.cpp", "src/a.cpp"],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("out")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["src/a.cpp"]);
    }

    /// A directory that cannot be listed is an error naming it as messages
    /// show paths, relative to the root.
    ///
    /// Mutation: name the directory by its full path; this test fails.
    #[test]
    fn a_directory_that_cannot_be_listed_is_named_from_the_root() {
        let (_d, root, _m) = project("c++", "", &["src/main.cpp"]);
        let err = listing(&root, &root.join("src").join("main.cpp")).unwrap_err();
        assert!(
            matches!(&err, BuildError::Unreadable { dir, .. } if dir == "src/main.cpp"),
            "{err:?}"
        );
    }

    /// The target directory named through a junction to it is still not read
    /// as sources.
    ///
    /// Mutation: compare the directories walked with the target directory as
    /// written, without following links; this test fails.
    #[cfg(windows)]
    #[test]
    fn the_target_directory_through_a_junction_is_not_a_source() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/out/stale.cpp"]);
        junction(&root.join("alias"), &root.join("src").join("out"));
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("alias")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
    }

    /// On Windows, `src/Main.cpp` is a `main` entry file too: with `[[bin]]`
    /// written and not listing it, it is warned about rather than put in the
    /// body (`project-layout.md`, "Source collection and linking").
    ///
    /// Mutation: compare the entry file's name with case; this test fails.
    // Windows only: it needs a case-insensitive file system, as Windows'
    // are and Linux's are not.
    #[cfg(windows)]
    #[test]
    fn an_unlisted_main_in_another_case_is_warned_about() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"game\"
path = \"src/game.cpp\"
",
            &["src/Main.cpp", "src/game.cpp"],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.body.is_empty(), "{:?}", s.body);
        assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
    }

    /// A `src/` that is a junction leading out of the project is still the
    /// project's: its sources are found, a `[[bin]] path` into it is inside
    /// (`project-layout.md`, "Source collection and linking").
    ///
    /// Mutation: judge `src/` by where it leads like any other directory; this
    /// test fails.
    #[cfg(windows)]
    #[test]
    fn a_src_linked_from_outside_is_the_projects() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("main.cpp"), "").unwrap();
        std::fs::write(outside.path().join("util.cpp"), "").unwrap();
        let (_d, root, m) = project("c++", "", &[]);
        junction(&root.join("src"), outside.path());
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(names(&s), ["app"]);
        assert_eq!(body(&root, &s), [("src/util.cpp".to_owned(), Lang::Cxx)]);
        let (_e, root, m) = project(
            "c++",
            "[[bin]]
name = \"x\"
path = \"src/main.cpp\"
",
            &[],
        );
        junction(&root.join("src"), outside.path());
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(names(&s), ["x"]);
    }

    /// Sources directly under `tests/` are tests, each its own executable;
    /// those in its subdirectories are helpers; anything else there is not
    /// a source (`testing.md`, "Execution").
    ///
    /// Mutation: take `tests/` recursively as tests, drop the helpers, or
    /// read files that are not sources; this test fails.
    #[test]
    fn tests_and_their_helpers_are_told_apart() {
        let (_dir, root, manifest) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "tests/b.c",
                "tests/a.cpp",
                "tests/README.md",
                "tests/common/util.cpp",
                "tests/common/deep/x.c",
            ],
        );
        let sources = classify(
            &root,
            &manifest,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let shown_all = |list: &[Source]| -> Vec<(String, Lang)> {
            list.iter()
                .map(|s| (shown(&root, &s.path), s.lang))
                .collect()
        };
        assert_eq!(
            shown_all(&sources.integration_tests),
            [
                ("tests/a.cpp".to_owned(), Lang::Cxx),
                ("tests/b.c".to_owned(), Lang::C)
            ]
        );
        assert_eq!(
            shown_all(&sources.test_helpers),
            [
                ("tests/common/deep/x.c".to_owned(), Lang::C),
                ("tests/common/util.cpp".to_owned(), Lang::Cxx)
            ]
        );
        assert!(sources.body.is_empty());
    }

    fn with_tests(files: &[&str]) -> Sources {
        Sources {
            bins: Vec::new(),
            body: Vec::new(),
            integration_tests: files
                .iter()
                .map(|f| Source {
                    path: Path::new("C:/p").join(f),
                    lang: language(Path::new(f)).unwrap(),
                })
                .collect(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn names_of(exes: &[TestExecutable]) -> Vec<&str> {
        exes.iter().map(|e| e.name.as_str()).collect()
    }

    /// Under another framework, each file under `tests/` makes cuno's own
    /// executable too, `tests-<stem>-cuno`, and a file whose own name is
    /// that clashes with it (`docs/en/specs/testing.md`, "Requirements for
    /// B").
    ///
    /// Mutation: make no cuno executable, or leave its name out of the
    /// clash check; this test fails.
    #[test]
    fn another_framework_s_tests_have_cuno_s_executable_beside() {
        let root = Path::new("C:/p");
        let exes = test_executables(
            root,
            "app",
            &with_tests(&["tests/a.cpp"]),
            true,
            HostOs::Windows,
        )
        .unwrap();
        let named: Vec<(&str, bool)> = exes
            .iter()
            .map(|e| (e.name.as_str(), e.cuno_beside))
            .collect();
        assert_eq!(
            named,
            [("app", false), ("tests-a", false), ("tests-a-cuno", true)]
        );
        assert!(matches!(
            test_executables(
                root,
                "app",
                &with_tests(&["tests/a.cpp", "tests/a-cuno.cpp"]),
                true,
                HostOs::Windows,
            ),
            Err(BuildError::DuplicateTestName { .. })
        ));
    }

    /// The in-source tests are named after the package and each source
    /// under `tests/` after its stem behind `tests-`; two with the same
    /// name are an error naming both, without regard to case on Windows
    /// (`build.md`, "Output directory").
    ///
    /// Mutations:
    /// - drop the `tests-` prefix
    /// - skip the duplicate check
    /// - compare names with case on Windows or without it elsewhere
    /// - show the in-source tests as anything but `src/`
    ///
    /// Each makes this test fail.
    #[test]
    fn test_executables_are_named_and_never_share_a_name() {
        let root = Path::new("C:/p");
        let exes = test_executables(
            root,
            "app",
            &with_tests(&["tests/a.cpp"]),
            false,
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(names_of(&exes), ["app", "tests-a"]);
        assert_eq!(exes[0].file, None);
        assert_eq!(
            exes[1].file.as_ref().map(|f| f.path.clone()),
            Some(PathBuf::from("C:/p/tests/a.cpp"))
        );

        let refused = |package: &str, files: &[&str], host| match test_executables(
            root,
            package,
            &with_tests(files),
            false,
            host,
        ) {
            Err(BuildError::DuplicateTestName { name, sources }) => Some((name, sources)),
            Err(other) => panic!("{other}"),
            Ok(_) => None,
        };
        assert_eq!(
            refused("app", &["tests/foo.c", "tests/foo.cpp"], HostOs::Windows),
            Some((
                "tests-foo".to_owned(),
                ["tests/foo.c".to_owned(), "tests/foo.cpp".to_owned()]
            ))
        );
        assert_eq!(
            refused("tests-foo", &["tests/foo.cpp"], HostOs::Windows),
            Some((
                "tests-foo".to_owned(),
                ["src/".to_owned(), "tests/foo.cpp".to_owned()]
            ))
        );
        assert!(refused("app", &["tests/Foo.c", "tests/foo.cpp"], HostOs::Windows).is_some());
        assert_eq!(
            refused("app", &["tests/Foo.c", "tests/foo.cpp"], HostOs::Linux),
            None
        );
    }

    /// The integration tests are in path order without regard to case, as
    /// the body is, whatever order the file system lists them in.
    ///
    /// Mutation: sort `tests/` with case, or not at all; this test fails.
    #[test]
    fn integration_tests_are_in_path_order_without_case() {
        let (_dir, root, manifest) = project(
            "c++",
            "",
            &["src/main.cpp", "tests/B.c", "tests/a.cpp", "tests/c.cpp"],
        );
        let sources = classify(
            &root,
            &manifest,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let order: Vec<String> = sources
            .integration_tests
            .iter()
            .map(|s| shown(&root, &s.path))
            .collect();
        assert_eq!(order, ["tests/a.cpp", "tests/B.c", "tests/c.cpp"]);
    }

    /// A link to a directory inside `tests/` is warned about and not read,
    /// as one in `src/` is (`project-layout.md`, "Source collection and
    /// linking").
    ///
    /// Mutation: drop the warnings of the `tests/` walk; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_directory_link_in_tests_is_warned_about() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("shared.cpp"), "").unwrap();
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "tests/t.cpp"]);
        junction(&root.join("tests").join("shared"), outside.path());
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(s.test_helpers.is_empty(), "{:?}", s.test_helpers);
        assert_eq!(
            s.warnings,
            [SourceWarning {
                path: "tests/shared".to_owned(),
                why: NotBuilt::DirectoryLink,
            }]
        );
    }

    /// A package under `src/` or `tests/` that the package names as a
    /// `path` dependency, written through `..` (and on Windows in another
    /// case), is not warned about and not compiled as the package's own
    /// code; a package that only holds a dependency is warned about as
    /// before.
    ///
    /// Mutations:
    /// - walk into a dependency when classifying
    /// - compare its path as written
    /// - recognise it under `src/` only
    /// - let a package that holds a dependency go unwarned
    ///
    /// Each makes this test fail.
    #[test]
    fn a_nested_dependency_is_left_out_without_a_warning() {
        // Only Windows' file systems find `Vend` as `vend`.
        let vend = if cfg!(windows) { "Vend" } else { "vend" };
        let (_d, root, m) = project(
            "c++",
            &format!(
                "[dependencies]\nvend = {{ path = \"./src/../src/{vend}\" }}\n\
                 tv = {{ path = \"tests/tv\" }}\ndeep = {{ path = \"src/a/b\" }}\n"
            ),
            &[
                "src/main.cpp",
                "src/vend/Cuno.toml",
                "src/vend/v.cpp",
                "src/a/Cuno.toml",
                "src/a/b/Cuno.toml",
                "src/a/b/b.cpp",
                "tests/t.cpp",
                "tests/tv/Cuno.toml",
                "tests/tv/h.cpp",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::current(),
        )
        .unwrap();
        assert!(body(&root, &s).is_empty(), "{:?}", body(&root, &s));
        assert!(s.test_helpers.is_empty(), "{:?}", s.test_helpers);
        assert_eq!(
            s.warnings,
            [SourceWarning {
                path: "src/a".to_owned(),
                why: NotBuilt::AnotherPackage("Cuno.toml".to_owned()),
            }]
        );
    }

    /// A directory under `src/` or `tests/` with its own `Cuno.toml` is
    /// another package: the build does not compile it, and reports this
    /// once for each (`project-layout.md`, "Source collection and linking").
    ///
    /// Mutation: walk into such a directory when classifying, or drop the
    /// warning; this test fails.
    #[test]
    fn a_nested_package_is_not_built_and_is_warned_about() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/sub/Cuno.toml",
                "src/sub/x.cpp",
                "tests/t.cpp",
                "tests/pkg/Cuno.toml",
                "tests/pkg/h.cpp",
            ],
        );
        let s = classify(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        assert!(body(&root, &s).is_empty(), "{:?}", body(&root, &s));
        assert!(s.test_helpers.is_empty(), "{:?}", s.test_helpers);
        let warned = |path: &str| SourceWarning {
            path: path.to_owned(),
            why: NotBuilt::AnotherPackage("Cuno.toml".to_owned()),
        };
        assert_eq!(s.warnings, [warned("src/sub"), warned("tests/pkg")]);
        assert_eq!(
            s.warnings[0].to_string(),
            "src/sub is not built: it has its own Cuno.toml (another package)"
        );
    }

    /// fmt and lint leave out the same nested package the build does, with
    /// the same warning; one outside `src/` and `tests/` is left out quietly,
    /// as before.
    ///
    /// Mutation: warn only when classifying, or warn under `examples/` too;
    /// this test fails.
    #[test]
    fn the_code_leaves_out_a_nested_package_with_the_build_s_warning() {
        let (_d, root, m) = project(
            "c++",
            "",
            &[
                "src/main.cpp",
                "src/sub/Cuno.toml",
                "src/sub/x.cpp",
                "examples/other/Cuno.toml",
                "examples/other/src/main.cpp",
            ],
        );
        let code = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Windows,
        )
        .unwrap();
        let got: Vec<String> = code.files.iter().map(|f| shown(&root, &f.path)).collect();
        assert_eq!(got, ["src/main.cpp"]);
        assert_eq!(
            code.warnings,
            [SourceWarning {
                path: "src/sub".to_owned(),
                why: NotBuilt::AnotherPackage("Cuno.toml".to_owned()),
            }]
        );
    }

    /// A `[[bin]] path` inside another package is refused, by the build and
    /// by fmt and lint alike, rather than built by one and skipped by the
    /// others (`project-layout.md`, "Entry files and package body").
    ///
    /// Mutation: drop the check from `checked_bin_path`, which both call, or
    /// look only at the entry file's own directory; this test fails.
    #[test]
    fn an_entry_file_in_another_package_is_an_error() {
        let (_d, root, m) = project(
            "c++",
            "[[bin]]
name = \"t\"
path = \"src/sub/deep/main.cpp\"
",
            &["src/sub/Cuno.toml", "src/sub/deep/main.cpp"],
        );
        let target = root.join("target");
        let errors = [
            classify(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(&target),
                HostOs::Windows,
            )
            .unwrap_err(),
            code_files(
                &root,
                &m,
                &cuno_manifest::OutputDir::for_tests(&target),
                HostOs::Windows,
            )
            .unwrap_err(),
        ];
        for err in errors {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: src/sub/deep/main.cpp (src/sub has its own Cuno.toml)"
            );
            assert_eq!(
                cuno_core::CunoError::exit_class(&err),
                cuno_core::ExitClass::Setup
            );
        }
    }

    /// A `[[bin]] path` that spells the project root in another case and
    /// lies in a nested package is refused as the plain spelling is, with
    /// the same paths, where the file system ignores case: the walk up
    /// compares directories as the check that accepted the path did
    /// (`manifest.md`, "File layout"; #1227). Skipped where the other
    /// spelling does not open.
    ///
    /// Mutation: give `another_package` the root as a `Path` again and walk
    /// up while `*dir != root && dir.starts_with(root)`, comparing as
    /// spelled; this test fails.
    #[test]
    fn an_entry_file_spelled_in_another_case_in_another_package_is_an_error() {
        let (_d, root, _) = project("c++", "", &["src/sub/Cuno.toml", "src/sub/deep/main.cpp"]);
        let other = PathBuf::from(root.to_string_lossy().to_uppercase());
        if other == root || !other.join("src/sub/deep/main.cpp").is_file() {
            return;
        }
        let entry = other.join("src/sub/deep/main.cpp");
        let text = format!(
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = {:?}\n",
            entry.to_string_lossy().replace('\\', "/")
        );
        let m = cuno_manifest::parse_manifest(&text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        let errors = [
            classify(&root, &m, &target, HostOs::Windows).unwrap_err(),
            code_files(&root, &m, &target, HostOs::Windows).unwrap_err(),
        ];
        for err in errors {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: src/sub/deep/main.cpp (src/sub has its own Cuno.toml)"
            );
        }
    }

    /// An entry file in a nested package under a `src/` that is a junction
    /// out of the project is refused, with the path as written: the walk
    /// goes through `src/` wherever it leads, and a link in the path is not
    /// shown as its target (`project-layout.md`, "Entry files and package
    /// body"; the review of #1227).
    ///
    /// Mutation: walk only while inside the root, leaving out `src/`; this
    /// test fails.
    #[cfg(windows)]
    #[test]
    fn an_entry_file_in_a_package_under_a_linked_src_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let code = dir.path().join("code");
        std::fs::create_dir_all(code.join("sub")).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(code.join("sub").join("Cuno.toml"), "").unwrap();
        std::fs::write(code.join("sub").join("main.cpp"), "").unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("src"))
            .arg(&code)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"src/sub/main.cpp\"\n";
        let m = cuno_manifest::parse_manifest(text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        let errors = [
            classify(&root, &m, &target, HostOs::Windows).unwrap_err(),
            code_files(&root, &m, &target, HostOs::Windows).unwrap_err(),
        ];
        for err in errors {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: src/sub/main.cpp (src/sub has its own Cuno.toml)"
            );
        }
    }

    /// An entry file written through a junction into a nested package's
    /// directory is refused, as the path it leads to is: a path is the place
    /// it leads to (`project-layout.md`, "Entry files and package body";
    /// #1230). The error shows the path as written.
    ///
    /// Mutation: walk the ancestors of the path as written instead of where
    /// it leads; this test fails.
    #[cfg(windows)]
    #[test]
    fn an_entry_file_through_a_link_into_another_package_is_an_error() {
        let (_d, root, _) = project("c++", "", &["nested/Cuno.toml", "nested/deep/main.cpp"]);
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("alias"))
            .arg(root.join("nested").join("deep"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"alias/main.cpp\"\n";
        let m = cuno_manifest::parse_manifest(text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        let errors = [
            classify(&root, &m, &target, HostOs::Windows).unwrap_err(),
            code_files(&root, &m, &target, HostOs::Windows).unwrap_err(),
        ];
        for err in errors {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: alias/main.cpp (nested has its own Cuno.toml)"
            );
            assert_eq!(
                cuno_core::CunoError::exit_class(&err),
                cuno_core::ExitClass::Setup
            );
        }
    }

    /// An entry file written through a junction inside a nested package that
    /// leads back to this package's `src/` leads to this package's own file,
    /// and is accepted (`project-layout.md`, "Entry files and package
    /// body"; #1230).
    ///
    /// Mutation: walk the ancestors of the path as written as well as where
    /// it leads; this test fails.
    #[cfg(windows)]
    #[test]
    fn an_entry_file_leading_to_this_package_s_own_file_is_accepted() {
        let (_d, root, _) = project("c++", "", &["nested/Cuno.toml", "src/ok.cpp"]);
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("nested").join("back"))
            .arg(root.join("src"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"nested/back/ok.cpp\"\n";
        let m = cuno_manifest::parse_manifest(text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        let sources = classify(&root, &m, &target, HostOs::Windows).unwrap();
        assert_eq!(sources.bins.len(), 1);
        assert!(sources.body.is_empty(), "{:?}", sources.body);
        code_files(&root, &m, &target, HostOs::Windows).unwrap();
    }

    /// A `src/` that is a junction into a directory of a nested package is
    /// the project's own: an entry file written under it is accepted, as
    /// the entry files found there are (`project-layout.md`, "Entry files
    /// and package body"; the review of #1230).
    ///
    /// Mutation: walk on past `src/` where it leads; this test fails.
    #[cfg(windows)]
    #[test]
    fn an_entry_file_under_a_src_linked_into_another_package_is_accepted() {
        let (_d, root, _) = project(
            "c++",
            "",
            &["vendor/lib/Cuno.toml", "vendor/lib/src/main.cpp"],
        );
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("src"))
            .arg(root.join("vendor").join("lib").join("src"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"src/main.cpp\"\n";
        let m = cuno_manifest::parse_manifest(text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        classify(&root, &m, &target, HostOs::Windows).unwrap();
        code_files(&root, &m, &target, HostOs::Windows).unwrap();
    }

    /// An entry file that does not exist yet in a nested package is in that
    /// package, for the build and for fmt and lint alike (#1230). Runs on
    /// every host.
    ///
    /// Mutation: have `another_package` answer `None` for an entry file that
    /// does not exist; this test fails.
    #[test]
    fn a_missing_entry_file_in_another_package_is_an_error() {
        let (_d, root, _) = project("c++", "", &["nested/Cuno.toml"]);
        let text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"nested/missing.cpp\"\n";
        let m = cuno_manifest::parse_manifest(text, &root.join("Cuno.toml"), &root)
            .unwrap()
            .value;
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        for err in [
            classify(&root, &m, &target, HostOs::Linux).unwrap_err(),
            code_files(&root, &m, &target, HostOs::Linux).unwrap_err(),
        ] {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: nested/missing.cpp (nested has its own Cuno.toml)"
            );
        }
    }

    /// On Linux and macOS, a symbolic link into a nested package's directory
    /// is walked where it leads; an entry file that is itself a link, in a
    /// nested package, is judged by the directory it sits in, by the build
    /// and by fmt and lint alike (#1230).
    ///
    /// Mutations:
    /// - walk the path as written
    /// - follow the entry file's own link too
    ///
    /// Each makes this test fail on Linux.
    #[cfg(unix)]
    #[test]
    fn links_are_walked_where_they_lead_on_unix() {
        use std::os::unix::fs::symlink;
        let (_d, root, _) = project(
            "c++",
            "",
            &["nested/Cuno.toml", "nested/deep/main.cpp", "tools/x.cpp"],
        );
        symlink(root.join("nested/deep"), root.join("alias")).unwrap();
        symlink(root.join("tools/x.cpp"), root.join("nested/linked.cpp")).unwrap();
        let target = cuno_manifest::OutputDir::for_tests(root.join("target"));
        let manifest = |entry: &str| {
            let text = format!(
                "[package]\nname = \"t\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[[bin]]\nname = \"t\"\npath = \"{entry}\"\n"
            );
            cuno_manifest::parse_manifest(&text, &root.join("Cuno.toml"), &root)
                .unwrap()
                .value
        };
        let into = manifest("alias/main.cpp");
        assert_eq!(
            classify(&root, &into, &target, HostOs::Linux)
                .unwrap_err()
                .to_string(),
            "the entry file of `t` is in another package: alias/main.cpp (nested has its own Cuno.toml)"
        );
        let out = manifest("nested/linked.cpp");
        for err in [
            classify(&root, &out, &target, HostOs::Linux).unwrap_err(),
            code_files(&root, &out, &target, HostOs::Linux).unwrap_err(),
        ] {
            assert_eq!(
                err.to_string(),
                "the entry file of `t` is in another package: nested/linked.cpp (nested has its own Cuno.toml)"
            );
        }
    }

    /// A path not under the root as spelled is shown as written, its prefix
    /// and root kept, never joined with `/` as names (#1231).
    ///
    /// Mutation: join every component with `/` again; this test fails.
    #[test]
    fn a_path_outside_the_root_is_shown_as_written() {
        let (root, path, expected) = if cfg!(windows) {
            (r"D:\p", r"C:\elsewhere\x.c", "C:/elsewhere/x.c")
        } else {
            ("/p", "/elsewhere/x.c", "/elsewhere/x.c")
        };
        assert_eq!(shown(Path::new(root), Path::new(path)), expected);
    }

    /// `src/` or `tests/` holding its own `Cuno.toml` is refused by the build
    /// and by fmt and lint alike; before, the build compiled it and fmt and
    /// lint left it out (`project-layout.md`, "Entry files and package body").
    ///
    /// Mutation: drop the check from `classify` or from `code_files`, or check
    /// `src/` only; this test fails.
    #[test]
    fn src_or_tests_holding_a_manifest_is_an_error() {
        for dir in ["src", "tests"] {
            let manifest = format!("{dir}/Cuno.toml");
            let (_d, root, m) = project("c++", "", &["src/main.cpp", "tests/t.cpp", &manifest]);
            let target = root.join("target");
            let errors = [
                classify(
                    &root,
                    &m,
                    &cuno_manifest::OutputDir::for_tests(&target),
                    HostOs::Windows,
                )
                .unwrap_err(),
                code_files(
                    &root,
                    &m,
                    &cuno_manifest::OutputDir::for_tests(&target),
                    HostOs::Windows,
                )
                .unwrap_err(),
            ];
            for err in errors {
                assert_eq!(
                    err.to_string(),
                    format!("{dir}/ has its own Cuno.toml, which would make it another package")
                );
                assert_eq!(
                    cuno_core::CunoError::exit_class(&err),
                    cuno_core::ExitClass::Setup
                );
            }
        }
    }

    /// Where names differ by case, `src/` holding a manifest in another
    /// case is refused as another package, and the message and its help
    /// name the file as it is.
    ///
    /// Mutation: name it `Cuno.toml` whatever is on disk; this test fails.
    #[test]
    fn a_code_dir_package_is_named_by_its_file_as_it_is() {
        let (_d, root, m) = project("c++", "", &["src/main.cpp", "src/cuno.toml"]);
        let err = code_files(
            &root,
            &m,
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            HostOs::Linux,
        )
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "src/ has its own cuno.toml, which would make it another package"
        );
        assert_eq!(
            cuno_core::CunoError::help(&err).as_deref(),
            Some("remove src/cuno.toml, or move that package out of src/")
        );
    }
}
