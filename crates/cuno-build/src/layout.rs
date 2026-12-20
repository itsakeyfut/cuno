//! Where cuno puts what it builds, inside the target directory
//! (`docs/en/specs/build.md`, "Output directory").

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use cuno_core::paths;
use cuno_manifest::Profile;
use cuno_toolchain::{HostOs, Target};

use crate::sources::SOURCE_DIRS;

/// `name` with each character that is not ASCII written as `%` and two
/// upper-case hex digits per UTF-8 byte, and `%` itself as `%25`, so that
/// MinGW's assembler and linker, which open paths in the ANSI code page,
/// can open it, and no two names become one (`docs/en/specs/build.md`,
/// "Output directory"). An ASCII name without `%` is returned as it is.
fn ascii_name(name: &std::ffi::OsStr) -> OsString {
    let Some(text) = name.to_str() else {
        return unpaired_name(name);
    };
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() && c != '%' {
            out.push(c);
        } else {
            let mut bytes = [0; 4];
            for b in c.encode_utf8(&mut bytes).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out.into()
}

/// [`ascii_name`] for a name that is not Unicode (on Windows, one holding
/// an unpaired surrogate): each UTF-16 unit that is not ASCII, and `%`, is
/// written as `%u` and four hex digits, which no Unicode name's encoding
/// contains. Two such names never map to one, and none maps to a Unicode
/// name's encoding.
#[cfg(windows)]
fn unpaired_name(name: &std::ffi::OsStr) -> OsString {
    use std::os::windows::ffi::OsStrExt;
    let mut out = String::new();
    for unit in name.encode_wide() {
        match u8::try_from(unit) {
            Ok(b) if b.is_ascii() && b != b'%' => out.push(char::from(b)),
            _ => out.push_str(&format!("%u{unit:04X}")),
        }
    }
    out.into()
}

/// [`ascii_name`] for a name that is not UTF-8: each byte that is not
/// ASCII, and `%`, is written as `%u00` and two hex digits.
#[cfg(not(windows))]
fn unpaired_name(name: &std::ffi::OsStr) -> OsString {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in name.as_bytes() {
        if b.is_ascii() && b != b'%' {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%u00{b:02X}"));
        }
    }
    out.into()
}

/// `path` with [`ascii_name`] applied to each of its names.
fn ascii_path(path: &Path) -> PathBuf {
    path.components()
        .map(|part| match part {
            std::path::Component::Normal(name) => ascii_name(name),
            other => other.as_os_str().to_owned(),
        })
        .collect()
}

/// The file a build leaves in an output directory it made, and without
/// which `cuno clean` removes nothing (`docs/en/specs/build.md`, "Output
/// directory").
pub const MARKER: &str = ".cuno-target";

/// The file in the output directory where a build on Windows remembers
/// vswhere's and cl.exe's output (`docs/en/specs/toolchain.md`, "Visual
/// Studio / Build Tools").
pub const MSVC_MEMORY: &str = ".cuno-msvc";

/// The output directory, claimed: marked as cuno's when it could be
/// (`docs/en/specs/build.md`, "Output directory"). Only [`claim`] makes
/// one, so a function that takes a `Claimed` cannot be called before the
/// directory was claimed: the compiler enforces the order. Most writers keep
/// it only as that proof and write at paths their layout gives them;
/// [`Claimed::dir`] is for one that has no other way to the directory.
#[derive(Debug)]
pub struct Claimed(cuno_manifest::OutputDir);

impl Claimed {
    /// The output directory.
    pub fn dir(&self) -> &cuno_manifest::OutputDir {
        &self.0
    }
}

/// Marks `target_dir` as cuno's when it does not exist yet or is empty
/// (creating it and writing [`MARKER`] in it), and returns it claimed. A
/// directory that already holds something unmarked is left as it is, since
/// cuno cannot tell whether it made it.
///
/// A mark that cannot be written is not an error: a directory that cannot
/// take it cannot take what is written next either, and that write reports
/// its own error. A directory left unmarked only makes `cuno clean` refuse it
/// (`docs/en/specs/build.md`, "Output directory").
pub fn claim(target_dir: &cuno_manifest::OutputDir) -> Claimed {
    let _ = mark(target_dir);
    Claimed(target_dir.clone())
}

/// The marking that [`claim`] does, returning the error that [`claim`]
/// ignores.
fn mark(target_dir: &cuno_manifest::OutputDir) -> io::Result<()> {
    let target_dir = target_dir.as_path();
    if target_dir.join(MARKER).is_file() {
        return Ok(());
    }
    match std::fs::read_dir(target_dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Ok(());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::create_dir_all(target_dir)?,
        Err(e) => return Err(e),
    }
    std::fs::write(target_dir.join(MARKER), b"")
}

/// Whether `target_dir` carries [`MARKER`].
pub fn is_claimed(target_dir: &cuno_manifest::OutputDir) -> bool {
    target_dir.as_path().join(MARKER).is_file()
}

/// A directory a build makes in a profile's directory, beside the
/// executables. An executable or a package may not take one of these names,
/// in any case and on any target ([`profile_subdir_named`]), and a rule may
/// not copy into one (`docs/en/specs/build.md`, "Output directory"). Every
/// directory [`Layout`] makes in the profile's directory is one of them, so a
/// new directory is a new variant and the refusals follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileSubdir {
    /// The benchmark executables and each `cuno bench` run's results.
    Bench,
    /// A coverage run's counts and report (`docs/en/specs/testing.md`,
    /// "Coverage").
    Coverage,
    /// Where the custom rules write.
    Gen,
    /// The libraries, apart from the executables.
    Lib,
    /// The program's objects.
    Obj,
    /// Everything of the test build.
    Test,
}

impl ProfileSubdir {
    /// Every variant, in the order the refusals' help lists them.
    pub const ALL: [ProfileSubdir; 6] = [
        ProfileSubdir::Bench,
        ProfileSubdir::Coverage,
        ProfileSubdir::Gen,
        ProfileSubdir::Lib,
        ProfileSubdir::Obj,
        ProfileSubdir::Test,
    ];

    /// The directory's name.
    pub fn name(self) -> &'static str {
        match self {
            ProfileSubdir::Bench => "bench",
            ProfileSubdir::Coverage => "coverage",
            ProfileSubdir::Gen => "gen",
            ProfileSubdir::Lib => "lib",
            ProfileSubdir::Obj => "obj",
            ProfileSubdir::Test => "test",
        }
    }
}

/// [`ProfileSubdir::ALL`] as a refusal's help lists them: `bench, coverage,
/// gen, lib, obj and test`.
pub fn profile_subdirs_listed() -> String {
    let names: Vec<&str> = ProfileSubdir::ALL.iter().map(|d| d.name()).collect();
    let (last, rest) = names.split_last().expect("ProfileSubdir::ALL is not empty");
    format!("{} and {last}", rest.join(", "))
}

/// The name of the [`ProfileSubdir`] an executable named `name` would collide
/// with, compared without case: refused on every target, so that a project
/// that builds on one system builds on the others, where executables have
/// no suffix or the file system does not distinguish case
/// (`docs/en/specs/project-layout.md`, "Entry files and package body").
pub fn profile_subdir_named(name: &str) -> Option<&'static str> {
    ProfileSubdir::ALL
        .into_iter()
        .map(ProfileSubdir::name)
        .find(|dir| dir.eq_ignore_ascii_case(name))
}

/// Where a unity build's batches go, in a package's objects.
const UNITY_DIR: &str = "unity";

/// The paths of one profile's build under a target directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The package whose sources this lays out, which names their objects.
    root: PathBuf,
    /// Where every step of the build runs: the root package's directory,
    /// which a dependency's layout keeps ([`Layout::for_dependency`]).
    runs_in: PathBuf,
    profile_dir: PathBuf,
    /// How the host compares names, deciding whether a path is inside
    /// another.
    host: HostOs,
    /// The target the build makes programs for, which decides its file
    /// names.
    target: Target,
    variant: Variant,
}

/// Which build of a profile a layout lays out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// The program, its objects under `obj/<package>/`.
    Normal,
    /// The test build, compiled with `CUNO_TEST`, its objects under
    /// `test/<package>/` so they never mix with the program's
    /// (`docs/en/specs/build.md`, "Output directory").
    Test,
}

/// The directory a profile's output goes in: `debug` for `dev`, as cuno's
/// users of Cargo expect, and the profile's own name otherwise.
/// A custom profile cannot take a name cuno writes here
/// ([`cuno_manifest::RESERVED_PROFILE_NAMES`]).
fn profile_dir_name(profile: Profile) -> &'static str {
    if profile == Profile::DEV {
        "debug"
    } else {
        profile.as_str()
    }
}

/// The directory in `target_dir` the recipes a project uses are copied
/// into: built once for every profile, so beside the profiles' directories
/// (`docs/en/specs/dependencies.md`, "Building"). Its name is one no
/// profile may take (`cuno_manifest::RESERVED_PROFILE_NAMES`).
pub fn recipes_dir(target_dir: &cuno_manifest::OutputDir) -> PathBuf {
    target_dir.as_path().join("recipes")
}

impl Layout {
    /// The layout of `profile`'s build of the project at `root` in
    /// `target_dir` on `host`, its files named for `target`.
    pub fn new(
        target_dir: &cuno_manifest::OutputDir,
        profile: Profile,
        root: &Path,
        host: HostOs,
        target: Target,
    ) -> Layout {
        Layout {
            root: paths::lexical(root),
            runs_in: paths::lexical(root),
            // Normalized, so a `--target-dir` written with `..` gives the
            // executable a path `cuno run` can show (commands.md, "`cuno run`").
            profile_dir: paths::lexical(target_dir.as_path()).join(profile_dir_name(profile)),
            host,
            target,
            variant: Variant::Normal,
        }
    }

    /// The same layout with its steps run in `dir`, a workspace's root, and
    /// its paths written relative to `dir` (`docs/en/specs/manifest.md`, "What is
    /// shared").
    pub fn running_in(mut self, dir: &Path) -> Layout {
        self.runs_in = paths::lexical(dir);
        self
    }

    /// The same build's layout of the dependency at `root`: its objects
    /// are named from its own directory, into the same output directory,
    /// and its paths are still written from where the steps run, the root
    /// package's (`docs/en/specs/dependencies.md`, "Building together with
    /// dependencies").
    pub fn for_dependency(&self, root: &Path) -> Layout {
        Layout {
            root: paths::lexical(root),
            ..self.clone()
        }
    }

    /// The same profile's program build.
    pub fn for_programs(&self) -> Layout {
        Layout {
            variant: Variant::Normal,
            ..self.clone()
        }
    }

    /// The same profile's test build.
    pub fn for_tests(&self) -> Layout {
        Layout {
            variant: Variant::Test,
            ..self.clone()
        }
    }

    /// What the build makes programs for, which names its files.
    pub fn target(&self) -> Target {
        self.target
    }

    /// The package's root, whose sources the layout names objects for.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether names on the machine building differ by case.
    pub fn name_case(&self) -> cuno_core::NameCase {
        self.host.name_case()
    }

    /// Whether this lays out a test build, whose sources must be compiled
    /// with `CUNO_TEST` defined.
    pub fn is_test(&self) -> bool {
        match self.variant {
            Variant::Normal => false,
            Variant::Test => true,
        }
    }

    /// `<target>/<profile dir>`, which holds this profile's executables and
    /// everything else of its build.
    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    /// `<profile dir>/test`, which holds everything of the test build (its
    /// objects, executables and runtime) and each `cuno test` run's scratch
    /// directory, so `cuno clean` removes what an interrupted run leaves
    /// (`docs/en/specs/build.md`, "Output directory"). Only a test layout
    /// has one.
    pub fn test_dir(&self) -> PathBuf {
        assert!(self.is_test(), "the test directory from a program's layout");
        self.profile_dir.join(ProfileSubdir::Test.name())
    }

    /// `<objects dir>/<package>/pch`, where `package`'s precompiled header
    /// is made: separate for the program and the test build, whose headers
    /// are compiled with `CUNO_TEST` and so differ (`docs/en/specs/build.md`,
    /// "Build settings").
    pub fn pch_dir(&self, package: &str) -> PathBuf {
        self.objects_dir().join(package).join("pch")
    }

    /// `<profile dir>/obj/<package>/unity`, where `package`'s unity build
    /// writes its batches (`docs/en/specs/build.md`, "Build settings"). Not
    /// in `gen/`, which cuno empties of every file no rule made
    /// (`build.md`, "Custom rules"), so a batch would be written anew on
    /// every build.
    pub fn unity_dir(&self, package: &str) -> PathBuf {
        self.profile_dir
            .join(ProfileSubdir::Obj.name())
            .join(package)
            .join(UNITY_DIR)
    }

    /// `<profile dir>/gen/<package>`, where `package`'s custom rules write,
    /// in the program and the test build alike (`docs/en/specs/build.md`,
    /// "Custom rules").
    pub fn gen_dir(&self, package: &str) -> PathBuf {
        self.profile_dir
            .join(ProfileSubdir::Gen.name())
            .join(package)
    }

    /// The object file for `source` of `package`:
    /// `obj/<package>/<source's path in the project>.obj` (`.o` on Linux,
    /// `docs/en/specs/build.md`, "Output"), so two sources of the same name
    /// in different directories, or `util.c` beside `util.cpp`, do not
    /// collide.
    ///
    /// `source` is one [`crate::sources::classify`] gave for the same root,
    /// so it lies in the project; one that does not is a bug in cuno, and
    /// panics rather than put an object outside the target directory.
    pub fn object(&self, package: &str, source: &Path) -> PathBuf {
        self.beside_object(package, source, self.target.object_suffix())
    }

    /// Where a macOS link of `output` for `package` keeps its LTO object,
    /// which the debug information points at: `<package>/<output's file
    /// name>.lto.o` in the objects' directory (`obj/`, or a test build's
    /// `test/`), beside the package's objects (`docs/en/specs/build.md`,
    /// "Linking"). The name is made ASCII as the objects' are; every output
    /// cuno links has a file name.
    pub fn lto_object(&self, package: &str, output: &Path) -> PathBuf {
        let mut name = output.file_name().map(ascii_name).unwrap_or_default();
        name.push(".lto.o");
        self.objects_dir().join(package).join(name)
    }

    /// The stamp `cuno check` leaves for `source` of `package` once it is
    /// checked: where [`Layout::object`] would be, ending `.check` instead.
    /// It has the same precondition, and panics the same way, as
    /// [`Layout::object`].
    pub fn check_stamp(&self, package: &str, source: &Path) -> PathBuf {
        self.beside_object(package, source, ".check")
    }

    /// `source`'s path under `obj/<package>`, with `suffix` added to its
    /// name. Panics on a `source` outside the project, as
    /// [`Layout::object`] does.
    ///
    /// Its directory is compared by where it leads (links followed), and
    /// the file by the directory its name is in, so a source that is itself
    /// a link to a file outside the project still gets an object here, as does one in a `src/` that
    /// is a link leading out of the project (`docs/en/specs/project-layout.md`,
    /// "Source collection and linking").
    fn beside_object(&self, package: &str, source: &Path, suffix: &str) -> PathBuf {
        let source = paths::lexical(source);
        let under = source.parent().and_then(|dir| self.under(package, dir));
        self.named(package, &source, under.as_deref(), suffix)
    }

    /// Where the directory `dir` of `package`'s sources is named from under
    /// `obj/<package>`, as [`Layout::beside_object`] describes; `None`
    /// when it is outside the project. It resolves `dir` and the places it
    /// is compared with, which reads the file system.
    fn under(&self, package: &str, dir: &Path) -> Option<PathBuf> {
        let case = self.host.name_case();
        // The source directories are the project's even when they are links
        // leading out of it (`SOURCE_DIRS`).
        let within = |dir: &Path, name: &str| {
            paths::relative(dir, &self.root.join(name), case).map(|r| Path::new(name).join(r))
        };
        // A source a custom rule made sits in the package's generated-files
        // directory, which may be outside the project; its object is named
        // from there, under `gen` (`build.md`, "Custom rules"). Checked
        // before the project root, which holds the default output directory:
        // checked after, the object would be named `target/<profile>/gen/...`.
        // No source of the package's own is named `gen/...`, since its
        // places are `src/` and `tests/`.
        let generated = |dir: &Path| {
            paths::relative(dir, &self.gen_dir(package), case).map(|r| Path::new("gen").join(r))
        };
        // A unity build's batch is named from its directory, under `unity`,
        // where no source of the package's own can be (they are in `src/`
        // and `tests/`). Checked first: the batches are inside the default
        // output directory, which is inside the root, and named from the
        // root they would be `target/<profile>/obj/...` within `obj/`.
        let unity = |dir: &Path| {
            paths::relative(dir, &self.unity_dir(package), case)
                .map(|r| Path::new(UNITY_DIR).join(r))
        };
        unity(dir)
            .or_else(|| generated(dir))
            .or_else(|| paths::relative(dir, &self.root, case))
            .or_else(|| SOURCE_DIRS.iter().find_map(|name| within(dir, name)))
    }

    /// `source`'s object, or another file beside it ending `suffix`, from
    /// where its directory is named, `under`; panics when that is `None`,
    /// as [`Layout::object`] does.
    fn named(&self, package: &str, source: &Path, under: Option<&Path>, suffix: &str) -> PathBuf {
        let (Some(under), Some(file)) = (under, source.file_name()) else {
            panic!(
                "an object was asked for {}, outside the project {}",
                source.display(),
                self.root.display()
            );
        };
        let mut name = ascii_name(file);
        name.push(suffix);
        self.objects_dir()
            .join(package)
            .join(ascii_path(under))
            .join(name)
    }

    /// Names the objects of `package`'s sources as [`Layout::object`] and
    /// [`Layout::check_stamp`] do, working out where each directory lies
    /// once. That reads the file system, and a plan names many sources from
    /// a few directories: per source, it was most of the time a build spent
    /// planning (#870).
    pub fn object_names<'a>(&'a self, package: &'a str) -> ObjectNames<'a> {
        ObjectNames {
            layout: self,
            package,
            under: std::collections::HashMap::new(),
        }
    }

    /// The directory each package's objects are under: `obj/` of the
    /// profile, or the test directory.
    fn objects_dir(&self) -> PathBuf {
        match self.variant {
            Variant::Normal => self.profile_dir.join(ProfileSubdir::Obj.name()),
            Variant::Test => self.test_dir(),
        }
    }

    /// `path` relative to the root package's directory, where every step
    /// runs (a dependency's included), when it is inside it, or unchanged
    /// otherwise. This is for a compiler whose tools cannot open a path that
    /// is not ASCII, which the root's own path may be
    /// (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
    pub fn from_root(&self, path: &Path) -> PathBuf {
        match paths::relative(&paths::lexical(path), &self.runs_in, self.host.name_case()) {
            Some(relative) if !relative.as_os_str().is_empty() => relative,
            _ => path.to_owned(),
        }
    }

    /// [`Layout::from_root`] for many paths, each directory resolved once
    /// (see [`FromRoot`]).
    pub fn from_root_names(&self) -> FromRoot<'_> {
        FromRoot {
            layout: self,
            dirs: std::cell::RefCell::new(std::collections::HashMap::new()),
        }
    }

    /// The program's executable `bin`. A test build makes none: its
    /// executables are [`Layout::test_exe`]'s, and asking a test layout for
    /// this is a bug in cuno.
    pub fn exe(&self, bin: &str) -> PathBuf {
        assert!(!self.is_test(), "a program's executable from a test layout");
        self.profile_dir.join(self.executable(bin))
    }

    /// `file` beside the program's executables, in the profile's directory:
    /// where a DLL goes, so Windows finds it when they start
    /// (`docs/en/specs/project-layout.md`, "Libraries"). Only a program's
    /// layout has one; asking a test layout panics, as a bug in cuno.
    pub fn beside_executables(&self, file: &str) -> PathBuf {
        assert!(!self.is_test(), "a program's file from a test layout");
        self.profile_dir.join(file)
    }

    /// Where [`Layout::beside_executables`] is from the directory of this
    /// layout's executables, as a relative path with `/`: `""` for the
    /// program's, which sit there, and `"../../.."` for the tests', which
    /// sit in `test/<package>/bin/`. A Linux link records it so that an
    /// executable finds the shared libraries placed there, wherever it is
    /// started from (`docs/en/specs/build.md`, "Linking").
    pub fn shared_libraries_from_executables(&self) -> &'static str {
        match self.variant {
            Variant::Normal => "",
            Variant::Test => "../../..",
        }
    }

    /// The file `file` of a library (`<name>.lib`, `lib<name>.a`, an import
    /// library, a PDB): `lib/<file>` in the profile's directory, separate from
    /// the executables, whose links write a PDB of their own name
    /// (`docs/en/specs/project-layout.md`, "Libraries"). Only a program's
    /// layout has one; asking a test layout is a bug in cuno.
    pub fn library(&self, file: &str) -> PathBuf {
        assert!(!self.is_test(), "a library from a test layout");
        self.profile_dir.join(ProfileSubdir::Lib.name()).join(file)
    }

    /// The test executable `name` of `package`:
    /// `test/<package>/bin/<name>`, separate from both the objects and the
    /// program (`docs/en/specs/build.md`, "Output directory"). Only a test
    /// layout has one; asking another is a bug in cuno.
    pub fn test_exe(&self, package: &str, name: &str) -> PathBuf {
        assert!(self.is_test(), "a test executable from a program's layout");
        let name = ascii_name(std::ffi::OsStr::new(name));
        self.test_dir()
            .join(package)
            .join("bin")
            .join(self.executable(&name.to_string_lossy()))
    }

    /// The object of `file`, a source of cuno's bundled test runtime, for
    /// `package`: `test/<package>/cuno/<file>.obj` (`.o` on Linux). The
    /// runtime lies outside the project, so it has a directory of its own
    /// rather than a place beside the project's sources. Only a test layout
    /// has one.
    pub fn runtime_object(&self, package: &str, file: &str) -> PathBuf {
        assert!(self.is_test(), "a runtime object from a program's layout");
        self.test_dir()
            .join(package)
            .join("cuno")
            .join(format!("{file}{}", self.target.object_suffix()))
    }

    /// `<profile dir>/bench`, which holds the benchmark executables and each
    /// `cuno bench` run's results (`docs/en/specs/build.md`, "Output
    /// directory"). Benchmarks link the program build's objects, so a
    /// program's layout has one.
    pub fn bench_dir(&self) -> PathBuf {
        assert!(
            !self.is_test(),
            "the benchmarks' directory from a test layout"
        );
        self.profile_dir.join(ProfileSubdir::Bench.name())
    }

    /// `<profile dir>/coverage`, where a coverage run keeps its counts and
    /// writes its report (`docs/en/specs/testing.md`, "Coverage").
    pub fn coverage_dir(&self) -> PathBuf {
        self.profile_dir.join(ProfileSubdir::Coverage.name())
    }

    /// `bench/<package>/bin/<name>`, the benchmark executable `name` of
    /// `package`.
    pub fn bench_exe(&self, package: &str, name: &str) -> PathBuf {
        let name = ascii_name(std::ffi::OsStr::new(name));
        self.bench_dir()
            .join(package)
            .join("bin")
            .join(self.executable(&name.to_string_lossy()))
    }

    /// The object of the benchmark runtime's `file` for `package`:
    /// `bench/<package>/cuno/<file>.obj` (`.o` on Linux), separate from the
    /// project's objects, as the runtime lies outside the project.
    pub fn bench_runtime_object(&self, package: &str, file: &str) -> PathBuf {
        self.bench_dir()
            .join(package)
            .join("cuno")
            .join(format!("{file}{}", self.target.object_suffix()))
    }

    /// `name` as the target names an executable.
    fn executable(&self, name: &str) -> String {
        self.target.executable(name)
    }
}

/// [`Layout::from_root_names`]: [`Layout::from_root`] for the objects of
/// a plan, resolving each one's directory once rather than the whole path
/// per object, which reads the file system: a link names a thousand
/// objects from a few directories (#870). The file is named in its
/// directory as cuno names it, where `from_root` takes the name the file
/// system gives an existing file: the two differ only for an object that
/// is a link, or that exists under another case after its source was
/// renamed, and both lead to the same file. A path the user gives, which
/// may itself be a link, goes through `from_root`.
pub struct FromRoot<'a> {
    layout: &'a Layout,
    /// Where each directory seen lies under the root, by its path as
    /// written.
    dirs: std::cell::RefCell<std::collections::HashMap<PathBuf, Option<PathBuf>>>,
}

impl FromRoot<'_> {
    /// `path` as [`Layout::from_root`] names it.
    pub fn of(&self, path: &Path) -> PathBuf {
        let lexical = paths::lexical(path);
        let (Some(dir), Some(name)) = (lexical.parent(), lexical.file_name()) else {
            return self.layout.from_root(path);
        };
        let case = self.layout.host.name_case();
        let under = (self.dirs.borrow_mut().entry(dir.to_owned()))
            .or_insert_with(|| paths::relative(dir, &self.layout.runs_in, case))
            .clone();
        match under {
            Some(under) => under.join(name),
            None => path.to_owned(),
        }
    }
}

/// [`Layout::object_names`]: the objects of one package's sources, each
/// directory resolved once. What it gives is what [`Layout::object`] and
/// [`Layout::check_stamp`] give, as long as no directory it has seen moves
/// meanwhile, which planning does not do.
pub struct ObjectNames<'a> {
    layout: &'a Layout,
    package: &'a str,
    /// Where each directory seen is named from, by its path as written.
    under: std::collections::HashMap<PathBuf, Option<PathBuf>>,
}

impl ObjectNames<'_> {
    /// [`Layout::object`] for `source`.
    pub fn object(&mut self, source: &Path) -> PathBuf {
        let suffix = self.layout.target.object_suffix();
        self.beside(source, suffix)
    }

    /// [`Layout::check_stamp`] for `source`.
    pub fn check_stamp(&mut self, source: &Path) -> PathBuf {
        self.beside(source, ".check")
    }

    fn beside(&mut self, source: &Path, suffix: &str) -> PathBuf {
        let source = paths::lexical(source);
        let under = source.parent().and_then(|dir| {
            let (layout, package) = (self.layout, self.package);
            (self.under.entry(dir.to_owned()))
                .or_insert_with(|| layout.under(package, dir))
                .clone()
        });
        self.layout
            .named(self.package, &source, under.as_deref(), suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A custom profile cannot take a name the output directory already
    /// holds: each directory cuno writes there is one of the reserved
    /// names, and a custom profile builds under its own name.
    ///
    /// Mutation: write the recipes or a built-in profile elsewhere without
    /// reserving its name, or put a custom profile in its parent's
    /// directory; this test fails.
    #[test]
    fn a_profile_s_directory_is_its_own() {
        let reserved = |name: &str| cuno_manifest::RESERVED_PROFILE_NAMES.contains(&name);
        let target = cuno_manifest::OutputDir::default_in(Path::new("p"));
        let recipes = recipes_dir(&target);
        assert!(reserved(recipes.file_name().unwrap().to_str().unwrap()));
        for profile in Profile::BUILT_IN {
            assert!(reserved(profile_dir_name(profile)), "{profile:?}");
        }
        assert_eq!(profile_dir_name(Profile::named("profiling")), "profiling");
    }

    /// A dependency's objects are named from its own directory, into the
    /// root's output directory, and every path is written from where the
    /// steps run, the root package's. This is for GCC, whose tools are
    /// given paths relative to there.
    ///
    /// Mutation: name a dependency's objects from the root, or write its
    /// paths from its own directory; this test fails.
    #[test]
    fn a_dependency_is_laid_out_from_where_the_steps_run() {
        let target = cuno_manifest::OutputDir::for_tests(Path::new("C:/w/geo/examples/app/target"));
        let root = Layout::new(
            &target,
            Profile::DEV,
            Path::new("C:/w/geo/examples/app"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        let geo = root.for_dependency(Path::new("C:/w/geo"));
        let object = geo.object("geo", Path::new("C:/w/geo/src/geo.c"));
        assert_eq!(
            object,
            Path::new("C:/w/geo/examples/app/target/debug/obj/geo/src/geo.c.obj")
        );
        assert_eq!(
            geo.from_root(&object),
            Path::new("target/debug/obj/geo/src/geo.c.obj")
        );
        assert_eq!(
            geo.from_root(Path::new("C:/w/geo/vendor/lib")),
            Path::new("C:/w/geo/vendor/lib")
        );
    }

    fn layout(profile: Profile) -> Layout {
        Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            profile,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        )
    }

    /// Mutations:
    /// - name `dev`'s directory `dev`
    /// - put objects beside the executables
    /// - flatten an object's path
    /// - drop the source's own extension from its object's name
    ///
    /// Each makes this test fail.
    #[test]
    fn every_output_has_its_own_place_in_the_profile_dir() {
        let dev = layout(Profile::DEV);
        assert_eq!(dev.profile_dir(), Path::new("C:/p/target/debug"));
        assert_eq!(
            layout(Profile::RELEASE).profile_dir(),
            Path::new("C:/p/target/release")
        );
        let objects = [
            dev.object("app", Path::new("C:/p/src/a/util.cpp")),
            dev.object("app", Path::new("C:/p/src/b/util.cpp")),
            dev.object("app", Path::new("C:/p/src/a/util.c")),
        ];
        assert_eq!(
            objects[0],
            Path::new("C:/p/target/debug/obj/app/src/a/util.cpp.obj")
        );
        assert_ne!(objects[0], objects[1]);
        assert_ne!(objects[0], objects[2]);
        assert_eq!(dev.exe("app"), Path::new("C:/p/target/debug/app.exe"));
        for path in objects.iter().chain([&dev.exe("app")]) {
            assert!(path.starts_with("C:/p/target"), "{}", path.display());
        }
    }

    /// The names cuno makes from sources and tests are ASCII: a character
    /// that is not becomes `%` and hex per UTF-8 byte, `%` becomes `%25`,
    /// and ASCII is left as it is, in directories and file names alike, for
    /// objects, check stamps and test executables; the project's own path
    /// is not changed.
    ///
    /// Mutation: leave a name, a directory or `%` unencoded, encode in
    /// lower case, or encode the target directory itself; this test fails.
    #[test]
    fn names_made_from_sources_are_ascii() {
        let root = Path::new("C:/日本/p");
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            Profile::DEV,
            root,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        assert_eq!(
            dev.object("app", &root.join("src/日本語/a%b.c")),
            root.join("target/debug/obj/app/src/%E6%97%A5%E6%9C%AC%E8%AA%9E/a%25b.c.obj")
        );
        assert_eq!(
            dev.check_stamp("app", &root.join("src/é.c")),
            root.join("target/debug/obj/app/src/%C3%A9.c.check")
        );
        assert_eq!(
            dev.object("app", &root.join("src/plain-name_1.cpp")),
            root.join("target/debug/obj/app/src/plain-name_1.cpp.obj")
        );
        let test = dev.for_tests();
        assert_eq!(
            test.test_exe("app", "日本"),
            test.test_dir().join("app/bin/%E6%97%A5%E6%9C%AC.exe")
        );
    }

    /// Names that are not Unicode stay distinct: each unpaired surrogate is
    /// written as itself, never as one replacement character.
    ///
    /// Mutation: read such a name lossily; this test fails.
    #[cfg(windows)]
    #[test]
    fn names_that_are_not_unicode_stay_apart() {
        use std::os::windows::ffi::OsStringExt;
        let name = |unit| OsString::from_wide(&[unit, u16::from(b'.'), u16::from(b'c')]);
        let (a, b) = (name(0xD800), name(0xD801));
        assert_eq!(ascii_name(&a), "%uD800.c");
        assert_ne!(ascii_name(&a), ascii_name(&b));
    }

    /// A source spelled with another case than the root, or with `..`, gets
    /// its object inside the target directory; one outside the project is
    /// refused rather than placed beside itself.
    ///
    /// Mutation: keep the root as given, compare it with case on Windows,
    /// or fall back to the source's own path; this test fails.
    #[test]
    fn objects_stay_in_the_target_directory() {
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p/x/.."),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        assert_eq!(
            dev.object("app", Path::new("c:/P/src/a.cpp")),
            Path::new("C:/p/target/debug/obj/app/src/a.cpp.obj")
        );
        assert_eq!(
            dev.object("app", Path::new("C:/p/src/sub/../a.cpp")),
            Path::new("C:/p/target/debug/obj/app/src/a.cpp.obj")
        );
        let outside = std::panic::catch_unwind(|| dev.object("app", Path::new("D:/q/a.cpp")));
        assert!(outside.is_err());
    }

    /// Naming many outputs with each directory resolved once gives what
    /// naming each alone gives: sources of one name in different
    /// directories, a generated source and a unity batch keep their own
    /// objects, `.` and `..` are resolved, a name keeps its case, and a path
    /// outside the root is left as written.
    ///
    /// Mutations:
    /// - key what is remembered by the file's name instead of its directory
    /// - name every source from the first directory seen
    /// - leave a path outside the root resolved instead of as written
    /// - fold the case of the file's name in `FromRoot`
    ///
    /// Each makes this test fail.
    #[test]
    fn outputs_named_together_are_named_as_each_alone() {
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        let sources = [
            PathBuf::from("C:/p/src/a.cpp"),
            PathBuf::from("C:/p/src/u/a.cpp"),
            PathBuf::from("C:/p/src/u/b.cpp"),
            PathBuf::from("C:/p/src/U/../Main.cpp"),
            PathBuf::from("C:/p/src/./c.cpp"),
            PathBuf::from("C:/p/tests/a.cpp"),
            dev.gen_dir("app").join("a.cpp"),
            dev.unity_dir("app").join("unity_0.cpp"),
        ];
        let mut names = dev.object_names("app");
        for source in &sources {
            assert_eq!(names.object(source), dev.object("app", source));
            assert_eq!(names.check_stamp(source), dev.check_stamp("app", source));
        }
        let from_root = dev.from_root_names();
        let outputs = sources.iter().map(|s| dev.object("app", s)).chain([
            PathBuf::from("C:/p/target/../target/debug/Main.o"),
            PathBuf::from("D:/q/x/../lib.lib"),
        ]);
        for output in outputs {
            assert_eq!(from_root.of(&output), dev.from_root(&output), "{output:?}");
        }
    }

    /// A source a rule made is named from the generated-files directory,
    /// under `gen`, whether the output directory is in the project or not.
    ///
    /// Mutation: check the project root first, or name it from the root
    /// alone; this test fails.
    #[test]
    fn a_generated_source_is_named_from_the_generated_files_directory() {
        for target in ["C:/p/target", "D:/elsewhere"] {
            let dev = Layout::new(
                &cuno_manifest::OutputDir::for_tests(Path::new(target)),
                Profile::DEV,
                Path::new("C:/p"),
                HostOs::Windows,
                Target::native(HostOs::Windows).unwrap(),
            );
            let source = dev.gen_dir("app").join("sub/a.cpp");
            assert_eq!(
                dev.object("app", &source),
                Path::new(target).join("debug/obj/app/gen/sub/a.cpp.obj"),
                "{target}"
            );
        }
    }

    /// A target directory written with `..` is resolved, so the executable
    /// `cuno run` names has no `..` in its path.
    ///
    /// Mutation: keep the target directory as given; this test fails.
    #[test]
    fn a_target_directory_with_dot_dot_is_resolved() {
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/src/../out")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        assert_eq!(dev.exe("app"), Path::new("C:/p/out/debug/app.exe"));
    }

    /// A missing or empty output directory is marked; one that already
    /// holds something unmarked is not, and one marked stays marked.
    ///
    /// Mutation: mark a directory that holds something, or mark nothing
    /// that did not exist; this test fails.
    #[test]
    fn only_a_new_or_empty_output_directory_is_claimed() {
        let root = tempfile::tempdir().unwrap();
        let new = root.path().join("new/target");
        mark(&cuno_manifest::OutputDir::for_tests(&new)).unwrap();
        assert!(is_claimed(&cuno_manifest::OutputDir::for_tests(&new)));
        mark(&cuno_manifest::OutputDir::for_tests(&new)).unwrap();
        assert!(is_claimed(&cuno_manifest::OutputDir::for_tests(&new)));

        let empty = root.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        mark(&cuno_manifest::OutputDir::for_tests(&empty)).unwrap();
        assert!(is_claimed(&cuno_manifest::OutputDir::for_tests(&empty)));

        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("main.cpp"), "").unwrap();
        mark(&cuno_manifest::OutputDir::for_tests(&src)).unwrap();
        assert!(!is_claimed(&cuno_manifest::OutputDir::for_tests(&src)));
    }

    /// Each [`ProfileSubdir`] is in [`ProfileSubdir::ALL`], at the place this
    /// `match` gives it: a new variant does not compile until it is placed
    /// here, and one left out of `ALL` fails.
    ///
    /// Mutation: drop `ProfileSubdir::Coverage` from `ALL` (and shorten the
    /// array); this test fails.
    #[test]
    fn every_profile_subdir_is_listed() {
        let place = |d: ProfileSubdir| match d {
            ProfileSubdir::Bench => 0,
            ProfileSubdir::Coverage => 1,
            ProfileSubdir::Gen => 2,
            ProfileSubdir::Lib => 3,
            ProfileSubdir::Obj => 4,
            ProfileSubdir::Test => 5,
        };
        for d in [
            ProfileSubdir::Bench,
            ProfileSubdir::Coverage,
            ProfileSubdir::Gen,
            ProfileSubdir::Lib,
            ProfileSubdir::Obj,
            ProfileSubdir::Test,
        ] {
            assert_eq!(ProfileSubdir::ALL.get(place(d)), Some(&d), "{d:?}");
        }
        assert_eq!(
            profile_subdirs_listed(),
            "bench, coverage, gen, lib, obj and test"
        );
    }

    /// Every directory a build makes in the profile's directory is one
    /// [`ProfileSubdir`] names, so an executable with that name is refused; and
    /// the program's and the tests' executables both reach the profile's
    /// directory, where the shared libraries are, by
    /// [`Layout::shared_libraries_from_executables`].
    ///
    /// Mutation: have `coverage_dir` join `"cov"`, put the test executables
    /// one directory deeper or shallower, or give the tests `""`; this test
    /// fails.
    #[test]
    fn the_profile_s_own_directories_and_its_libraries_are_known() {
        let dev = layout(Profile::DEV);
        let test = dev.for_tests();
        let profile = dev.profile_dir().to_owned();
        let made = [
            dev.gen_dir("app").parent().unwrap().to_owned(),
            dev.library("x.lib").parent().unwrap().to_owned(),
            dev.object("app", Path::new("C:/p/src/a.cpp"))
                .ancestors()
                .nth(3)
                .unwrap()
                .to_owned(),
            test.test_dir(),
            dev.bench_dir(),
            dev.coverage_dir(),
        ];
        for dir in made {
            assert_eq!(dir.parent(), Some(profile.as_path()), "{dir:?}");
            let name = dir.file_name().unwrap().to_str().unwrap();
            assert_eq!(
                profile_subdir_named(name),
                Some(name),
                "{name} is not reserved"
            );
        }
        for (exe, layout) in [
            (dev.exe("app"), &dev),
            (test.test_exe("app", "tests-a"), &test),
        ] {
            let at = exe
                .parent()
                .unwrap()
                .join(layout.shared_libraries_from_executables());
            assert_eq!(paths::lexical(&at), profile, "{exe:?}");
        }
    }

    /// A Linux target's executables, test executables and objects are
    /// named as build.md, "Output", specifies: no suffix, and `.o`; a Windows
    /// target's end in `.exe` and `.obj` (the tests above). The target names
    /// them, not the host: a Windows host laying out a Linux build names
    /// them the same.
    ///
    /// Mutation: give Linux executables `.exe` or objects `.obj`, or name
    /// files by the host; this test fails.
    #[test]
    fn a_linux_target_names_its_files_for_linux() {
        let linux = Target::native(HostOs::Linux).unwrap();
        for (host, root) in [(HostOs::Linux, "/p"), (HostOs::Windows, "C:/p")] {
            let root = Path::new(root);
            let dev = Layout::new(
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                Profile::DEV,
                root,
                host,
                linux,
            );
            let test = dev.for_tests();
            assert_eq!(dev.exe("app"), root.join("target/debug/app"));
            assert_eq!(
                dev.object("app", &root.join("src/a.cpp")),
                root.join("target/debug/obj/app/src/a.cpp.o")
            );
            assert_eq!(
                test.test_exe("app", "tests-foo"),
                root.join("target/debug/test/app/bin/tests-foo")
            );
            assert_eq!(
                test.object("app", &root.join("tests/foo.cpp")),
                root.join("target/debug/test/app/tests/foo.cpp.o")
            );
            assert_eq!(
                test.runtime_object("app", "test_main.c"),
                root.join("target/debug/test/app/cuno/test_main.c.o")
            );
        }
    }

    /// A source spelled through a junction to the project's `src/` gets its
    /// object where the same source spelled under the root does.
    ///
    /// Mutation: compare the source's directory with the root as written,
    /// without following links; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_source_through_a_junction_has_its_object_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.cpp"), "").unwrap();
        let alias = dir.path().join("alias");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&alias)
            .arg(root.join("src"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            Profile::DEV,
            &root,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        assert_eq!(
            dev.object("app", &alias.join("a.cpp")),
            root.join("target/debug/obj/app/src/a.cpp.obj")
        );
    }

    /// A source in a `src/` that is a junction leading out of the project
    /// gets its object under `obj/<package>/src`, as before the comparison
    /// followed links.
    ///
    /// Mutation: place by where the directory leads only, without taking
    /// `src/` as the project's; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_src_linked_from_outside_has_its_objects_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let (root, shared) = (dir.path().join("p"), dir.path().join("shared"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("src"))
            .arg(&shared)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let dev = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            Profile::DEV,
            &root,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        assert_eq!(
            dev.object("app", &root.join("src").join("a.cpp")),
            root.join("target/debug/obj/app/src/a.cpp.obj")
        );
    }

    /// A test build's objects go under `test/<package>/`, by the source's
    /// place in the project as the program's go under `obj/<package>/`
    /// (`docs/en/specs/build.md`, "Output directory").
    ///
    /// Mutation: put test objects under `obj/`, drop the package, or move
    /// the program's objects too; this test fails.
    #[test]
    fn a_test_build_has_its_own_objects() {
        let dev = layout(Profile::DEV);
        assert_eq!(
            dev.for_tests().object("app", Path::new("C:/p/src/a.cpp")),
            Path::new("C:/p/target/debug/test/app/src/a.cpp.obj")
        );
        assert_eq!(
            dev.object("app", Path::new("C:/p/src/a.cpp")),
            Path::new("C:/p/target/debug/obj/app/src/a.cpp.obj")
        );
    }

    /// A link's LTO object sits beside its package's objects, named after
    /// what it links, so an executable and a library, or two executables,
    /// keep their own (`build.md`, "Linking").
    ///
    /// Mutation: put it beside the executable, in a shared directory, or
    /// name it after the package alone; this test fails.
    #[test]
    fn a_link_keeps_its_lto_object_beside_the_package_s_objects() {
        let dev = layout(Profile::DEV);
        assert_eq!(
            dev.lto_object("app", &dev.exe("hello")),
            Path::new("C:/p/target/debug/obj/app/hello.exe.lto.o")
        );
        assert_eq!(
            dev.lto_object("app", &dev.beside_executables("app.dll")),
            Path::new("C:/p/target/debug/obj/app/app.dll.lto.o")
        );
        assert_eq!(
            dev.for_tests()
                .lto_object("app", Path::new("C:/p/target/debug/test/app/bin/t.exe")),
            Path::new("C:/p/target/debug/test/app/t.exe.lto.o")
        );
    }

    /// A test build's executables go in `test/<package>/bin/`, and the
    /// runtime's objects in `test/<package>/cuno/`: apart from the
    /// program, from each other and from the objects of `src/` and
    /// `tests/` (`build.md`, "Output directory").
    ///
    /// Mutation: put test executables beside the program or the objects,
    /// drop the package from either path, or the executable's suffix, or
    /// move the test directory; this test fails.
    #[test]
    fn a_test_build_has_its_own_executables_and_runtime_objects() {
        let test = layout(Profile::DEV).for_tests();
        assert_eq!(test.test_dir(), Path::new("C:/p/target/debug/test"));
        assert_eq!(
            test.test_exe("app", "tests-foo"),
            Path::new("C:/p/target/debug/test/app/bin/tests-foo.exe")
        );
        assert_eq!(
            test.runtime_object("app", "test_main.c"),
            Path::new("C:/p/target/debug/test/app/cuno/test_main.c.obj")
        );
        assert_eq!(
            test.object("app", Path::new("C:/p/tests/foo.cpp")),
            Path::new("C:/p/target/debug/test/app/tests/foo.cpp.obj")
        );
        let other = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("/p/target")),
            Profile::DEV,
            Path::new("/p"),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
        )
        .for_tests();
        assert_eq!(
            other.test_exe("app", "app"),
            Path::new("/p/target/debug/test/app/bin/app")
        );
    }

    /// Mutation: let a program's layout give the test directory; this test
    /// fails.
    #[test]
    #[should_panic(expected = "the test directory from a program's layout")]
    fn a_program_layout_has_no_test_directory() {
        layout(Profile::DEV).test_dir();
    }

    /// Mutation: let a test layout give a program's executable; this test
    /// fails.
    #[test]
    #[should_panic(expected = "a program's executable from a test layout")]
    fn a_test_layout_has_no_program() {
        layout(Profile::DEV).for_tests().exe("app");
    }

    /// Mutation: let a program's layout give a test executable; this test
    /// fails.
    #[test]
    #[should_panic(expected = "a test executable from a program's layout")]
    fn a_program_layout_has_no_test_executable() {
        layout(Profile::DEV).test_exe("app", "app");
    }

    /// A source in a `tests/` that is a junction leading out of the project
    /// gets its object under `test/<package>/tests`, as one in such a
    /// `src/` does (`project-layout.md`, "Source collection and linking").
    ///
    /// Mutation: take only `src/` as the project's when it leads out; this
    /// test fails (the object is refused as outside the project).
    #[cfg(windows)]
    #[test]
    fn a_tests_linked_from_outside_has_its_objects_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let (root, shared) = (dir.path().join("p"), dir.path().join("shared"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("tests"))
            .arg(&shared)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let test = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            Profile::DEV,
            &root,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        )
        .for_tests();
        assert_eq!(
            test.object("app", &root.join("tests").join("t.cpp")),
            root.join("target/debug/test/app/tests/t.cpp.obj")
        );
    }

    /// Mutation: let a program's layout give a runtime object; this test
    /// fails.
    #[test]
    #[should_panic(expected = "a runtime object from a program's layout")]
    fn a_program_layout_has_no_runtime_object() {
        layout(Profile::DEV).runtime_object("app", "test_main.c");
    }

    /// Mutation: name the directory differently, or put it in a profile's;
    /// this test fails.
    #[test]
    fn recipes_are_copied_beside_the_profiles() {
        let target = cuno_manifest::OutputDir::for_tests(Path::new("p").join("target"));
        assert_eq!(
            recipes_dir(&target),
            Path::new("p").join("target").join("recipes")
        );
    }
}
