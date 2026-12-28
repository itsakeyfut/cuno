//! The build graph: every compile and link a build runs, with its command line
//! and what it must wait for, built without running anything
//! (`docs/en/specs/architecture.md`, "Crate layout"), so
//! `compile_commands.json` and a later backend can be made from it too.

use std::path::{Path, PathBuf};

use cuno_toolchain::compiler::{CompilerKind, Dependencies, PchScheme};
use cuno_toolchain::flags::{
    BuildSettings, Lang, LinkInput, Linked, Mode, Pch, ProfileSettings, Subsystem, archive_args,
    archiver, color_args, compile_args, dependency_args, header_language, library_files, link_args,
    links_incrementally, pch_args, shared_library_files, static_library_file,
};
use cuno_toolchain::{Target, Version};

use cuno_engine::deps::Headers;
use cuno_engine::graph::Incremental;

use crate::input::CompileSettings;
use crate::layout::Layout;
use crate::sources::{Source, Sources, TestExecutable};

pub use cuno_engine::graph::{Graph, RecipeProgress, RecipeStage, Step, StepKind};

/// The library a package makes besides its programs (`project-layout.md`,
/// "Libraries"), by its name, which is the package's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library<'a> {
    /// A static library, archived from the body.
    Static(&'a str),
    /// A DLL and its import library, linked from the body.
    Shared(&'a str),
}

/// What a plan compiles for, which [`plan`] decides from its [`Products`]
/// and hands to the settings: whether it is the test build, compiled with
/// `CUNO_TEST`, and whether it compiles or checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Purpose {
    /// The test build.
    pub test: bool,
    /// Compile, or check without objects.
    pub mode: Mode,
}

/// The settings a source of each language compiles with, for the purpose
/// [`plan`] gives.
pub type SettingsFor<'a> = &'a dyn Fn(Lang, Purpose) -> CompileSettings;

/// What a plan makes.
#[derive(Clone, Copy)]
pub enum Products<'a> {
    /// The package's executables: each entry file and the body, one link
    /// per executable (`project-layout.md`, "Linking rules"), and its
    /// static library when it has one (`project-layout.md`, "Libraries");
    /// in [`Mode::Check`], checked and neither linked nor archived.
    Programs {
        /// Compile, or check.
        mode: Mode,
        /// The library to make from the body, if any.
        library: Option<Library<'a>>,
    },
    /// The test executables (`testing.md`, "Execution"): the body, the
    /// sources under `tests/` and cuno's bundled runtime, all compiled with
    /// `CUNO_TEST` and once each, entry files left out, one link per
    /// executable (`project-layout.md`, "Linking rules"), into the test
    /// layout; in [`Mode::Check`], checked and not linked (`cuno check
    /// --tests`).
    Tests {
        /// Compile, or check.
        mode: Mode,
        /// The executables, as [`crate::sources::test_executables`] gives.
        executables: &'a [TestExecutable],
        /// The runtime's source, `cuno/test_main.c` in the cuno home.
        runtime: &'a Path,
        /// The runtime of the executables of `tests/`: `runtime` under
        /// cuno's own framework, its registrations alone
        /// (`cuno/test_registry.c`) under another, whose `main` runs them.
        tests_runtime: &'a Path,
        /// The framework's own sources cuno compiles, for a header-only
        /// framework (doctest).
        framework_sources: Option<&'a FrameworkSources>,
    },
    /// The benchmark executables (`testing.md`, "Benchmarks"): each file of
    /// `benches/` with the body as the program build compiles it, linked
    /// with cuno's bench runtime, one link per executable, entry files left
    /// out; the body's objects are the program build's own.
    Benches {
        /// The executables, as [`crate::sources::bench_executables`] gives.
        executables: &'a [crate::sources::BenchExecutable],
        /// The runtime's source, `cuno/bench_main.c` in the cuno home.
        runtime: &'a Path,
    },
    /// What `compile_commands.json` describes: the test build's sources
    /// except the runtime, and the entry files, compiled and never linked
    /// (`build.md`, "Output"). Always compiled, into the test layout. The
    /// files of `benches/` are described too, as the test build's sources
    /// are (`build.md`, "Output").
    CompileCommands {
        /// The files directly in `benches/`.
        benches: &'a [Source],
    },
}

/// A framework's implementation and its `main`, compiled as C++ into the
/// test build: both linked into the executable of a `tests/` file that runs
/// the framework's tests, the implementation alone into the one that runs
/// its cuno tests beside them (`testing.md`, "Requirements for B").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameworkSources {
    /// The implementation, without `main`.
    pub implementation: PathBuf,
    /// The `main` that runs the framework's tests.
    pub main: PathBuf,
}

/// What a build is planned from.
pub struct Plan<'a> {
    /// The package's name, which names its object directory.
    pub package: &'a str,
    /// Its classified sources.
    pub sources: &'a Sources,
    /// What is made from them.
    pub products: Products<'a>,
    /// Where outputs go: the profile's layout, from which [`plan`] takes
    /// the program or the test variant, as the products require.
    pub layout: &'a Layout,
    /// The compiler.
    pub kind: CompilerKind,
    /// Its version, which some of its link flags depend on.
    pub version: Version,
    /// Its driver, which compiles and links.
    pub program: &'a Path,
    /// Linux clang's shared sanitizer runtimes that honour a program's own
    /// options, which the link uses when the one its set links is among them
    /// (`docs/en/specs/build.md`, "Sanitizers").
    pub sanitizer_runtime: Option<&'a cuno_toolchain::flags::SharedSanitizerRuntime>,
    /// The settings a source of each language compiles with.
    pub compile: SettingsFor<'a>,
    /// The settings every link uses.
    pub link: (&'a BuildSettings, &'a ProfileSettings),
    /// Whether cuno colors its output, and so passes Clang the flags that
    /// color its diagnostics.
    pub color: bool,
    /// The libraries of the packages this one depends on, in link order,
    /// which every link takes after its own objects
    /// (`docs/en/specs/dependencies.md`, "Building together with
    /// dependencies"). The steps that make them are another plan's; the
    /// caller makes the links wait for them.
    pub dependency_libraries: &'a [DependencyLibrary],
    /// Where the installed libraries it depends on are loaded from, which
    /// a macOS or Linux link records as rpaths (`docs/en/specs/dependencies.md`,
    /// "System libraries (Vulkan SDK, etc.)").
    pub run_dirs: &'a [PathBuf],
    /// With a unity build, the patterns of the sources left out of its
    /// batches; `None` without (`docs/en/specs/build.md`, "Build settings").
    pub unity: Option<&'a [cuno_manifest::UnityExclude]>,
    /// The precompiled header and the language it is made in, the
    /// package's; `None` without one.
    pub pch: Option<(&'a Path, Lang)>,
}

/// The files of a package's precompiled header in one plan
/// (`docs/en/specs/build.md`, "Build settings").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PchFiles {
    /// The header, force-included into every source of `lang`.
    pub header: PathBuf,
    /// The language it is made in.
    pub lang: Lang,
    /// Whether this plan makes and uses the PCH; a check that does not
    /// compile, and `compile_commands.json`, only force-include the header.
    pub made: bool,
    /// What the making step compiles: a file cuno writes (MSVC's and
    /// clang-cl's empty source, GCC's one including the header), or
    /// clang's header itself.
    pub source: PathBuf,
    /// The text of `source` when cuno writes it: fixed for its name, so it
    /// can be dated long ago.
    pub written: Option<String>,
    /// What the making step writes as its output: the empty source's
    /// object, which is linked, or the PCH.
    pub output: PathBuf,
    /// The PCH: cl's `<name>.cl.pch`, clang's `<name>.pch`, or GCC's
    /// `<name>.gch`.
    pub pch: PathBuf,
}

/// The precompiled-header files of `p` in `purpose`, if it has one and a
/// source of its language would take it: a header-only library makes none
/// (`docs/en/specs/build.md`, "Build settings").
pub fn pch_files(p: &Plan<'_>, purpose: Purpose) -> Option<PchFiles> {
    let (header, lang) = p.pch?;
    let tests = purpose.test.then_some(&p.sources.integration_tests);
    let used = (p.sources.body.iter())
        .chain(p.sources.bins.iter().map(|b| &b.entry))
        .chain(tests.into_iter().flatten())
        .chain(
            purpose
                .test
                .then_some(&p.sources.test_helpers)
                .into_iter()
                .flatten(),
        )
        .any(|s| s.lang == lang);
    if !used {
        return None;
    }
    // MSVC's test build of C gives each source its own `CUNO_TEST_UNIT`
    // (`cuno_toolchain::flags`). A PCH made with one value would cause a
    // warning (C4651) in every other source, so there the header is only
    // force-included.
    let per_source = cuno_toolchain::flags::test_unit_per_source(p.kind, lang, purpose.test);
    let made = purpose.mode == Mode::Compile
        && !per_source
        && !matches!(p.products, Products::CompileCommands { .. });
    let layout = if purpose.test {
        p.layout.for_tests()
    } else {
        p.layout.for_programs()
    };
    let dir = layout.pch_dir(p.package);
    let name = header
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut written = None;
    let (source, output, pch) = match p.kind.pch_scheme() {
        PchScheme::Cl => {
            let stub = dir.join(match lang {
                Lang::C => "pch.c",
                Lang::Cxx => "pch.cpp",
            });
            let mut object = stub.clone().into_os_string();
            object.push(layout.target().object_suffix());
            // One declaration: a C source with none is an empty translation
            // unit, which cl warns of (C4206) when the header only defines
            // macros.
            written = Some("typedef int cuno_precompiled_header_;\n".to_owned());
            // Not clang's `<name>.pch`: written by `/Fp`, it is not any
            // step's output, so clang's step, which uses that name, would
            // take it for its own after a build with cl.
            (
                stub,
                PathBuf::from(object),
                dir.join(format!("{name}.cl.pch")),
            )
        }
        // Made from a file of the header's name that includes it, so the
        // header is not GCC's main file, where its `#pragma once` is
        // warned about; and `-include` of that file reads its `.gch`, or,
        // if GCC cannot use it, the file, which still includes the header.
        // In a directory named after the header's path, so the file never
        // holds another text.
        PchScheme::Gch => {
            let hash = crate::state::fnv(header.as_os_str().as_encoded_bytes());
            let dir = dir.join(format!("{hash:016x}"));
            let stub = dir.join(&name);
            let gch = dir.join(format!("{name}.gch"));
            written = Some(format!("#include \"{}\"\n", header.display()));
            (stub, gch.clone(), gch)
        }
        PchScheme::ClangPch => {
            let pch = dir.join(format!("{name}.pch"));
            (header.to_owned(), pch.clone(), pch)
        }
    };
    Some(PchFiles {
        header: header.to_owned(),
        lang,
        made,
        source,
        written,
        output,
        pch,
    })
}

/// How many sources one unity file holds (`docs/en/specs/build.md`,
/// "Build settings").
pub const UNITY_BATCH: usize = 8;

/// A file of a unity build: where it is written, its language, the body
/// sources it holds in order, and its text, which includes each. It is
/// named after a hash of its text, so a batch holding other sources is
/// another file and another step: its object is never one built from a
/// different list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnityFile {
    /// Where it is written, in the package's generated-files directory.
    pub path: PathBuf,
    /// The language of its sources.
    pub lang: Lang,
    /// The sources it includes, in path order.
    pub sources: Vec<PathBuf>,
}

impl UnityFile {
    /// Its text: one `#include` of each source, by its absolute path as
    /// spelled, so `__FILE__` and the diagnostics name it as a build
    /// without the batch would. A quoted include is searched beside the
    /// source first, so its own includes are found as before.
    pub fn text(&self) -> String {
        self.sources
            .iter()
            .map(|s| format!("#include \"{}\"\n", s.to_string_lossy()))
            .collect()
    }
}

/// The unity files `p` compiles its body as: only for a program build
/// with a unity build on, as a test build, a check and
/// `compile_commands.json` describe each source as written
/// (`docs/en/specs/build.md`, "Build settings"). The body sources under
/// `src/` not excluded, already in path order, are taken by language in
/// batches of [`UNITY_BATCH`]; a rule's generated sources, entries and
/// integration tests are not batched.
pub fn unity_files(p: &Plan<'_>) -> Vec<UnityFile> {
    let Some(exclude) = p.unity else {
        return Vec::new();
    };
    // A match, so adding a kind of products requires deciding whether it is
    // batched.
    let mode = match p.products {
        Products::Programs { mode, .. } => mode,
        // The body the benchmarks link is the program build's, batched
        // alike, so the two share its objects.
        Products::Benches { .. } => Mode::Compile,
        // Tests check the code as written, and helpers each source keeps
        // to itself (`static` functions of one name) would clash in a
        // batch (`docs/en/specs/build.md`, "Build settings").
        Products::Tests { .. } | Products::CompileCommands { .. } => return Vec::new(),
    };
    match mode {
        Mode::Compile => {}
        Mode::Check => return Vec::new(),
    }
    let batched =
        |source: &Path| candidate(p, source) && !exclude.iter().any(|e| excludes(p, e, source));
    let dir = p.layout.unity_dir(p.package);
    let mut files = Vec::new();
    for (lang, name, extension) in [(Lang::C, "c", "c"), (Lang::Cxx, "cxx", "cpp")] {
        let batched: Vec<PathBuf> = (p.sources.body.iter())
            .filter(|s| s.lang == lang && batched(&s.path))
            .map(|s| s.path.clone())
            .collect();
        for chunk in batched.chunks(UNITY_BATCH) {
            let mut file = UnityFile {
                path: PathBuf::new(),
                lang,
                sources: chunk.to_vec(),
            };
            let hash = crate::state::fnv(file.text().as_bytes());
            file.path = dir.join(format!("{name}-{hash:016x}.{extension}"));
            files.push(file);
        }
    }
    files
}

/// Whether `source` is one `p`'s unity build would batch but for its
/// `unity-exclude`: a body source under `src/`.
fn candidate(p: &Plan<'_>, source: &Path) -> bool {
    let src = p.layout.root().join(crate::sources::SRC_DIR);
    cuno_core::paths::relative(source, &src, p.layout.name_case()).is_some()
}

/// Whether `exclude` leaves `source` out of `p`'s batches: its pattern
/// matched against the path from the root it is read from, the package's
/// or the workspace's, `/`-separated as patterns are.
fn excludes(p: &Plan<'_>, exclude: &cuno_manifest::UnityExclude, source: &Path) -> bool {
    let case = p.layout.name_case();
    let root = exclude.workspace_root.as_deref().unwrap_or(p.layout.root());
    cuno_core::paths::relative(source, root, case).is_some_and(|r| {
        let r = r.to_string_lossy().replace('\\', "/");
        exclude.pattern.matches(&r, case)
    })
}

/// Whether `p` compiles its body in unity batches, so that its
/// `unity-exclude` patterns apply: a program build with a unity build
/// on.
pub fn batches(p: &Plan<'_>) -> bool {
    p.unity.is_some()
        && matches!(
            p.products,
            Products::Programs {
                mode: Mode::Compile,
                ..
            } | Products::Benches { .. }
        )
}

/// The `unity-exclude` patterns of `p`'s unity build that match no
/// source it would batch (`docs/en/specs/build.md`, "Build settings");
/// none without a unity build, or for products it never batches.
pub fn unmatched_unity_excludes<'a>(p: &Plan<'a>) -> Vec<&'a cuno_manifest::UnityExclude> {
    let Some(exclude) = p.unity.filter(|_| batches(p)) else {
        return Vec::new();
    };
    (exclude.iter())
        .filter(|e| {
            !(p.sources.body.iter()).any(|s| {
                matches!(s.lang, Lang::C | Lang::Cxx)
                    && candidate(p, &s.path)
                    && excludes(p, e, &s.path)
            })
        })
        .collect()
}

/// A library of a package this one depends on, as a link takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyLibrary {
    /// The file: a static library, a DLL's import library, or a shared
    /// library itself on a target without import libraries.
    pub file: PathBuf,
    /// Whether it holds C++ objects, which a link must then take with the
    /// C++ runtime, as GCC's `g++` does, even from a package of C alone
    /// (`docs/en/specs/build.md`, "Linking"). A DLL was linked with its own.
    pub cxx: bool,
}

/// What `p` compiles for, which its products decide: whether it is the
/// test build, and whether it compiles or checks. A compiler that checks
/// by compiling runs the build's own compile steps, so a later build finds
/// them done; the products' `Check` still ends the plan before any link.
pub fn purpose(p: &Plan<'_>) -> Purpose {
    match p.products {
        Products::Programs {
            mode: Mode::Check, ..
        } if p.kind.checks_by_compiling() => Purpose {
            test: false,
            mode: Mode::Compile,
        },
        Products::Programs { mode, .. } => Purpose { test: false, mode },
        Products::Benches { .. } => Purpose {
            test: false,
            mode: Mode::Compile,
        },
        Products::Tests {
            mode: Mode::Check, ..
        } if p.kind.checks_by_compiling() => Purpose {
            test: true,
            mode: Mode::Compile,
        },
        Products::Tests { mode, .. } => Purpose { test: true, mode },
        Products::CompileCommands { .. } => Purpose {
            test: true,
            mode: Mode::Compile,
        },
    }
}

/// Plans a build of `p.products`. For the programs: one compile per source
/// of the package body and per entry file, each once, and one link per
/// executable of its entry file's object and every body object
/// (`project-layout.md`, "Linking rules"); in [`Mode::Check`], one check per
/// source instead, each with its stamp where the object would be, and no
/// links (`commands.md`, "`cuno build` / `cuno check`"). For the tests and
/// compile_commands.json, as [`Products`] describes.
pub fn plan(p: &Plan<'_>) -> Graph {
    // Decided here, once, from the products, so the layout and the
    // settings cannot be for another build than the one planned.
    let purpose = purpose(p);
    let layout = if purpose.test {
        p.layout.for_tests()
    } else {
        p.layout.for_programs()
    };
    let layout = &layout;
    let mut steps = Vec::new();
    // Whether each step compiles C++, by step: a link of any C++ object
    // needs the C++ runtime.
    let mut cxx: Vec<bool> = Vec::new();
    let unity = unity_files(p);
    let pch = pch_files(p, purpose);
    // The step making the PCH, which every source of its language waits
    // for, once it is planned; and whether the step now planned is that
    // one. Cells, because `compile` reads them and also plans the PCH's
    // step.
    let pch_step: std::cell::Cell<Option<usize>> = std::cell::Cell::new(None);
    let making_pch = std::cell::Cell::new(false);
    let mut objects = layout.object_names(p.package);
    let named_from_root = layout.from_root_names();
    let mut compile = |source: &Source, object: Option<PathBuf>| -> usize {
        let settings = (p.compile)(source.lang, purpose);
        let (kind, output) = match purpose.mode {
            Mode::Compile => (
                StepKind::Compile {
                    source: source.path.clone(),
                },
                object.unwrap_or_else(|| objects.object(&source.path)),
            ),
            Mode::Check => (
                StepKind::Check {
                    source: source.path.clone(),
                },
                objects.check_stamp(&source.path),
            ),
        };
        let echo = p
            .kind
            .echoes_source_name()
            .then(|| source.path.file_name())
            .flatten()
            .map(|name| name.to_string_lossy().into_owned());
        let headers = match p.kind.dependencies() {
            Dependencies::SourceDependencies => Headers::Json(output.with_extension("json")),
            Dependencies::DepFile => Headers::DepFile(output.with_extension("d")),
        };
        // MinGW's assembler cannot open a path that is not ASCII, nor LLVM's
        // tools write one holding `%`, and the project's own may be either:
        // the object is named from the root, where the step runs
        // (toolchain.md, "MinGW (GCC)", "Linker").
        let named = if p.kind.names_outputs_from_root(layout.target()) {
            named_from_root.of(&output)
        } else {
            output.clone()
        };
        let args = compile_args(&settings.input(), &source.path, Some(&named));
        // Every source of the PCH's language force-includes its header,
        // and uses the PCH where the plan makes one; the step making it
        // takes the header's language. The PCH comes through `after`, a
        // product of this build, so its users are recorded at once and
        // compiled again whenever it is, though their own dependency files
        // may not show a change inside it (`docs/en/specs/build.md`, "Build
        // settings").
        let mut after = Vec::new();
        // cuno's own sources in the test build (its runtime, and a
        // framework's it compiles) are not the package's, so the user's
        // header is not put into them.
        let cunos = match p.products {
            Products::Tests {
                runtime,
                tests_runtime,
                framework_sources,
                ..
            } => {
                source.path == runtime
                    || source.path == tests_runtime
                    || framework_sources
                        .is_some_and(|f| source.path == f.implementation || source.path == f.main)
            }
            Products::Benches { runtime, .. } => source.path == runtime,
            _ => false,
        };
        let args = match &pch {
            Some(files) if files.lang == source.lang && !cunos => {
                let role = if making_pch.get() {
                    Pch::Create {
                        header: &files.header,
                        pch: &files.pch,
                    }
                } else if files.made {
                    after.extend(pch_step.get());
                    Pch::Use {
                        header: &files.header,
                        pch: &files.pch,
                    }
                } else {
                    Pch::Include {
                        header: &files.header,
                    }
                };
                let args = if making_pch.get() {
                    header_language(args)
                } else {
                    args
                };
                let mut all = pch_args(p.kind, role);
                all.extend(args);
                all
            }
            _ => args,
        };
        let dependency = dependency_args(p.kind, headers.file());
        steps.push(Step {
            package: p.package.to_owned(),
            kind,
            program: p.program.to_owned(),
            args,
            output,
            after,
            echo,
            headers: Some(headers),
            // A unity file reads the sources it includes too.
            reads: std::iter::once(source.path.clone())
                .chain(
                    (unity.iter())
                        .filter(|f| f.path == source.path)
                        .flat_map(|f| f.sources.iter().cloned()),
                )
                .collect(),
            searched: settings
                .include_dirs
                .iter()
                .chain(&settings.build.include_dirs)
                .chain(&settings.system_include_dirs)
                .cloned()
                .collect(),
            looked_for: Vec::new(),
            color: color_args(p.kind, p.color),
            takes_color: !color_args(p.kind, true).is_empty(),
            dependency,
            response: None,
            whole_machine: None,
            incremental: None,
        });
        cxx.push(source.lang == Lang::Cxx);
        steps.len() - 1
    };
    let mut body: Vec<usize> = Vec::new();
    // The PCH first; MSVC's and clang-cl's object of it is linked as the
    // body's are.
    if let Some(files) = pch.as_ref().filter(|f| f.made) {
        making_pch.set(true);
        let made = compile(
            &Source {
                path: files.source.clone(),
                lang: files.lang,
            },
            Some(files.output.clone()),
        );
        making_pch.set(false);
        pch_step.set(Some(made));
        if p.kind.pch_scheme() == PchScheme::Cl {
            body.push(made);
        }
    }
    // A unity build compiles its batches, then what they leave out alone.
    let in_unity = |s: &Source| unity.iter().any(|f| f.sources.contains(&s.path));
    for file in &unity {
        body.push(compile(
            &Source {
                path: file.path.clone(),
                lang: file.lang,
            },
            None,
        ));
    }
    body.extend(
        (p.sources.body.iter())
            .filter(|s| !in_unity(s))
            .map(|s| compile(s, None)),
    );
    // What is linked: the executable's name, its subsystem, its path and
    // the steps whose objects it takes, in link order.
    let mut links: Vec<(String, Subsystem, PathBuf, Vec<usize>)> = Vec::new();
    // The static library to make, if any, and where.
    let mut library = None;
    match p.products {
        Products::Programs { mode, library: lib } => {
            let entries: Vec<usize> = p
                .sources
                .bins
                .iter()
                .map(|b| compile(&b.entry, None))
                .collect();
            // A match rather than an `if`, so adding a mode requires
            // deciding whether it links.
            match mode {
                Mode::Compile => {}
                Mode::Check => return Graph { steps },
            }
            library = lib;
            for (bin, entry) in p.sources.bins.iter().zip(entries) {
                let after = std::iter::once(entry).chain(body.iter().copied()).collect();
                links.push((
                    bin.name.clone(),
                    bin.subsystem,
                    layout.exe(&bin.name),
                    after,
                ));
            }
        }
        Products::Benches {
            executables,
            runtime,
        } => {
            let name = runtime
                .file_name()
                .expect("the runtime's source is a file")
                .to_string_lossy()
                .into_owned();
            let runtime = compile(
                &Source {
                    path: runtime.to_owned(),
                    lang: Lang::C,
                },
                Some(layout.bench_runtime_object(p.package, &name)),
            );
            for exe in executables {
                // The file, the body and the runtime (`testing.md`,
                // "Benchmarks").
                let own = compile(&exe.file, None);
                let after = std::iter::once(own)
                    .chain(body.iter().copied())
                    .chain([runtime])
                    .collect();
                links.push((
                    exe.name.clone(),
                    Subsystem::Console,
                    layout.bench_exe(p.package, &exe.name),
                    after,
                ));
            }
        }
        Products::CompileCommands { benches } => {
            for bin in &p.sources.bins {
                compile(&bin.entry, None);
            }
            for source in benches {
                compile(source, None);
            }
            for source in p
                .sources
                .integration_tests
                .iter()
                .chain(&p.sources.test_helpers)
            {
                compile(source, None);
            }
            return Graph { steps };
        }
        Products::Tests {
            executables,
            runtime,
            tests_runtime,
            framework_sources,
            mode,
        } => {
            let files: Vec<usize> = p
                .sources
                .integration_tests
                .iter()
                .map(|s| compile(s, None))
                .collect();
            let helpers: Vec<usize> = p
                .sources
                .test_helpers
                .iter()
                .map(|s| compile(s, None))
                .collect();
            // A check of the user's code leaves cuno's own runtime out, and
            // links nothing; checking by compiling compiles it as `cuno test`
            // would, so those objects are the test run's.
            if purpose.mode == Mode::Check {
                return Graph { steps };
            }
            let mut compile_runtime = |source: &Path, lang: Lang| {
                let name = source
                    .file_name()
                    .expect("the runtime's source is a file")
                    .to_string_lossy()
                    .into_owned();
                compile(
                    &Source {
                        path: source.to_owned(),
                        lang,
                    },
                    Some(layout.runtime_object(p.package, &name)),
                )
            };
            let in_source_runtime = compile_runtime(runtime, Lang::C);
            let tests_runtime = if tests_runtime == runtime {
                in_source_runtime
            } else {
                compile_runtime(tests_runtime, Lang::C)
            };
            let framework = framework_sources.map(|f| {
                (
                    compile_runtime(&f.implementation, Lang::Cxx),
                    compile_runtime(&f.main, Lang::Cxx),
                )
            });
            match mode {
                Mode::Compile => {}
                Mode::Check => return Graph { steps },
            }
            for exe in executables {
                // In-source tests: the body and the runtime. A file under
                // `tests/`: that file, the helpers, the body and the runtime
                // (`project-layout.md`, "Linking rules").
                let own: Vec<usize> = match &exe.file {
                    None => Vec::new(),
                    Some(file) => {
                        let at = p
                            .sources
                            .integration_tests
                            .iter()
                            .position(|t| t == file)
                            .expect("a test executable's file is one of the integration tests");
                        std::iter::once(files[at])
                            .chain(helpers.iter().copied())
                            .collect()
                    }
                };
                // The runtime, and the framework's own objects: its
                // implementation wherever its tests are compiled in, its
                // `main` where it runs them.
                let (runtime, framework): (usize, Vec<usize>) = match (&exe.file, framework) {
                    (None, _) => (in_source_runtime, Vec::new()),
                    (Some(_), None) if exe.cuno_beside => (in_source_runtime, Vec::new()),
                    (Some(_), None) => (tests_runtime, Vec::new()),
                    (Some(_), Some((implementation, _))) if exe.cuno_beside => {
                        (in_source_runtime, vec![implementation])
                    }
                    (Some(_), Some((implementation, main))) => {
                        (tests_runtime, vec![implementation, main])
                    }
                };
                let after = own
                    .into_iter()
                    .chain(body.iter().copied())
                    .chain([runtime])
                    .chain(framework)
                    .collect();
                links.push((
                    exe.name.clone(),
                    Subsystem::Console,
                    layout.test_exe(p.package, &exe.name),
                    after,
                ));
            }
        }
    }

    // MinGW's linker cannot open a path that is not ASCII, nor LLVM's write
    // one holding `%`: what they open or write inside the project is named
    // from the root, where the step runs.
    let relative = p.kind.names_outputs_from_root(layout.target());
    let from_root = |path: &Path| {
        if relative {
            layout.from_root(path)
        } else {
            path.to_owned()
        }
    };
    // The objects, of which there can be thousands, are named with their
    // directories resolved once. They are cuno's own outputs; what the user
    // names (`lib-dirs`) and the few other outputs are resolved whole, as a
    // directory given through a link is named where it leads.
    let object_from_root = |path: &Path| {
        if relative {
            named_from_root.of(path)
        } else {
            path.to_owned()
        }
    };
    let link_build = BuildSettings {
        lib_dirs: p.link.0.lib_dirs.iter().map(|d| from_root(d)).collect(),
        ..p.link.0.clone()
    };
    let objects: Vec<PathBuf> = (body.iter())
        .map(|&i| object_from_root(&steps[i].output))
        .collect();
    let with_dependencies = |objects: &[PathBuf]| -> Vec<PathBuf> {
        objects
            .iter()
            .cloned()
            .chain(p.dependency_libraries.iter().map(|l| from_root(&l.file)))
            .collect()
    };
    let dependency_cxx = p.dependency_libraries.iter().any(|l| l.cxx);
    // Windows' clang links AddressSanitizer's libraries by name for the C
    // runtime's DLL, and Linux clang writes the shared runtime's directory
    // into RUNPATH (`build.md`, "Sanitizers"): found once, when asked for.
    let sanitizer_dir = cuno_toolchain::flags::SanitizerSetup::new(
        p.kind,
        layout.target(),
        p.link.1.sanitize,
        p.link.0.runtime,
        p.program,
        p.sanitizer_runtime,
    )
    .driver_link_dir;
    match library {
        None => {}
        Some(Library::Static(name)) => {
            let file = layout.library(&static_library_file(layout.target(), p.kind, name));
            steps.push(Step {
                package: p.package.to_owned(),
                kind: StepKind::Archive {
                    lib: name.to_owned(),
                },
                // Which tools sit beside the driver is checked on disk:
                // a Linux Clang's own `llvm-ar`, where there is one.
                program: archiver(layout.target(), p.kind, p.program, &|path| path.is_file()),
                args: archive_args(layout.target(), p.kind, &objects, &from_root(&file)),
                output: file,
                after: body.clone(),
                echo: None,
                headers: None,
                reads: Vec::new(),
                searched: Vec::new(),
                looked_for: Vec::new(),
                color: Vec::new(),
                takes_color: false,
                dependency: Vec::new(),
                response: cuno_toolchain::flags::response::archive_quoting(layout.target(), p.kind),
                whole_machine: None,
                incremental: None,
            });
        }
        // The DLL beside the executables, where Windows looks for it; the
        // import library and the PDB, where the target has them, in `lib/`,
        // separate from the PDB an executable of the same name writes
        // (`project-layout.md`, "Libraries").
        Some(Library::Shared(name)) => {
            let files = shared_library_files(layout.target(), p.kind, name);
            let (dll, import, pdb) = (
                layout.beside_executables(&files.shared),
                files.import.map(|f| layout.library(&f)),
                files.pdb.map(|f| layout.library(&f)),
            );
            let cxx = dependency_cxx || body.iter().any(|&i| cxx[i]);
            let named_import = import.as_deref().map(from_root);
            let named_pdb = pdb.as_deref().map(from_root);
            let input = LinkInput {
                kind: p.kind,
                target: layout.target(),
                version: p.version,
                build: &link_build,
                profile: p.link.1,
                output: Linked::Shared {
                    import: named_import.as_deref(),
                    pdb: named_pdb.as_deref(),
                },
                cxx,
                lto_object: &from_root(&layout.lto_object(p.package, &dll)),
                run_dirs: p.run_dirs,
                sanitizer_dir: sanitizer_dir.as_deref(),
                coverage: false,
            };
            steps.push(Step {
                package: p.package.to_owned(),
                kind: StepKind::LinkShared {
                    lib: name.to_owned(),
                    import,
                    api_macro: cuno_manifest::api_macro(name),
                },
                program: p.kind.link_driver(layout.target(), p.program, cxx),
                args: link_args(&input, &with_dependencies(&objects), &from_root(&dll)),
                output: dll,
                after: body.clone(),
                echo: None,
                headers: None,
                reads: libraries(layout.target(), p.kind, p.link.0),
                searched: p.link.0.lib_dirs.clone(),
                looked_for: p
                    .link
                    .0
                    .links
                    .iter()
                    .flat_map(|lib| library_files(layout.target(), p.kind, lib))
                    .map(PathBuf::from)
                    .collect(),
                color: Vec::new(),
                takes_color: false,
                dependency: Vec::new(),
                response: cuno_toolchain::flags::response::link_quoting(layout.target(), p.kind),
                whole_machine: None,
                incremental: None,
            });
        }
    }
    for (name, subsystem, exe, after) in links {
        let objects: Vec<PathBuf> = (after.iter())
            .map(|&i| object_from_root(&steps[i].output))
            .collect();
        let cxx = dependency_cxx || after.iter().any(|&i| cxx[i]);
        let input = LinkInput {
            kind: p.kind,
            target: layout.target(),
            version: p.version,
            build: &link_build,
            profile: p.link.1,
            output: Linked::Executable {
                subsystem,
                of_shared: matches!(library, Some(Library::Shared(_))),
                libraries_at: layout.shared_libraries_from_executables(),
            },
            cxx,
            lto_object: &from_root(&layout.lto_object(p.package, &exe)),
            run_dirs: p.run_dirs,
            sanitizer_dir: sanitizer_dir.as_deref(),
            // A test executable counts its lines when the profile enables it
            // (testing.md, "Coverage").
            coverage: purpose.test && p.link.1.coverage,
        };
        let reads = libraries(layout.target(), p.kind, p.link.0);
        // An incremental link is reset when a library it reads changed
        // (`docs/en/specs/build.md`, "Incremental linking"). link.exe names
        // its `.ilk` after the output, beside it.
        let incremental = links_incrementally(&input).then(|| Incremental {
            ilk: exe.with_extension("ilk"),
            libraries: (with_dependencies(&objects).into_iter())
                .chain(reads.iter().cloned())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("lib"))
                })
                .collect(),
        });
        steps.push(Step {
            package: p.package.to_owned(),
            kind: StepKind::Link { bin: name },
            program: p.kind.link_driver(layout.target(), p.program, cxx),
            args: link_args(&input, &with_dependencies(&objects), &from_root(&exe)),
            output: exe,
            after,
            echo: None,
            headers: None,
            reads,
            searched: p.link.0.lib_dirs.clone(),
            looked_for: p
                .link
                .0
                .links
                .iter()
                .flat_map(|lib| library_files(layout.target(), p.kind, lib))
                .map(PathBuf::from)
                .collect(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: cuno_toolchain::flags::response::link_quoting(layout.target(), p.kind),
            whole_machine: None,
            incremental,
        });
    }
    Graph { steps }
}

/// The libraries of `links` found in `lib-dirs` for `target`: for each,
/// the first of its [`library_files`] searching `lib-dirs` in order, and
/// each directory for every name in order, as the linker searches them. A
/// library found nowhere there is a system one: on Windows found through
/// `LIB` (or GCC's own directories, which its version identifies), both
/// in the command's identity; on Linux (`libm`, `libpthread`) not tracked
/// yet, so a system library that changes relinks nothing
/// (`docs/en/specs/build.md`, "Deciding what changed").
fn libraries(target: Target, kind: CompilerKind, build: &BuildSettings) -> Vec<PathBuf> {
    build
        .links
        .iter()
        .filter_map(|lib| {
            let names = library_files(target, kind, lib);
            build
                .lib_dirs
                .iter()
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .find(|path| path.is_file())
        })
        .collect()
}

/// A library a dependency planned so far makes, and the step that makes
/// it. A header-only dependency has none.
pub(crate) struct BuiltLibrary {
    /// The dependency's name.
    pub(crate) package: String,
    /// The library as a dependent's link takes it.
    pub(crate) library: DependencyLibrary,
    /// The step that makes its file.
    pub(crate) step: usize,
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use cuno_engine::graph::Quoting;

    use super::*;

    /// A graph appended to another keeps each step waiting for the same
    /// steps: every `after` of the appended part names, by its new index,
    /// the step it named before.
    ///
    /// Mutation: append without shifting the indices; this test fails.
    #[test]
    fn an_appended_graph_waits_for_the_same_steps() {
        let first = planned(CompilerKind::Msvc, Mode::Compile);
        let second = planned(CompilerKind::Clang, Mode::Compile);
        // Named by their arguments, which differ between the two compilers
        // where the outputs may not.
        let waits: Vec<Vec<Vec<OsString>>> = second
            .steps
            .iter()
            .map(|step| {
                step.after
                    .iter()
                    .map(|&i| second.steps[i].args.clone())
                    .collect()
            })
            .collect();
        assert!(
            waits.iter().any(|w| !w.is_empty()),
            "a link waits for compiles"
        );
        let offset = first.steps.len();
        let mut joined = first;
        joined.append(second);
        for (i, want) in waits.iter().enumerate() {
            let got: Vec<Vec<OsString>> = joined.steps[offset + i]
                .after
                .iter()
                .map(|&j| joined.steps[j].args.clone())
                .collect();
            assert_eq!(&got, want, "step {i}");
        }
    }

    /// What a program's link is compiled for.
    const PROGRAM: Purpose = Purpose {
        test: false,
        mode: Mode::Compile,
    };
    use crate::input::compile_settings;
    use crate::input::tests::BUNDLED;
    use crate::sources::Bin;
    use cuno_manifest::Profile;
    use cuno_toolchain::compiler::Dependencies;
    use cuno_toolchain::flags::{Mode, Subsystem};
    use cuno_toolchain::{HostOs, Target};

    fn source(path: &str, lang: Lang) -> Source {
        Source {
            path: PathBuf::from(path),
            lang,
        }
    }

    fn sources() -> Sources {
        Sources {
            bins: vec![
                Bin {
                    name: "app".into(),
                    entry: source("C:/p/src/main.cpp", Lang::Cxx),
                    subsystem: Subsystem::Console,
                },
                Bin {
                    name: "tool".into(),
                    entry: source("C:/p/src/bin/tool.c", Lang::C),
                    subsystem: Subsystem::Windows,
                },
            ],
            body: vec![
                source("C:/p/src/a.cpp", Lang::Cxx),
                source("C:/p/src/b.c", Lang::C),
            ],
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// A program of C sources only.
    fn c_sources() -> Sources {
        Sources {
            bins: vec![Bin {
                name: "tool".into(),
                entry: source("C:/p/src/main.c", Lang::C),
                subsystem: Subsystem::Console,
            }],
            body: vec![source("C:/p/src/b.c", Lang::C)],
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn graph(kind: CompilerKind) -> Graph {
        planned(kind, Mode::Compile)
    }

    fn planned(kind: CompilerKind, mode: Mode) -> Graph {
        planned_with(kind, mode, None)
    }

    /// [`planned`], making the library `library` too.
    fn planned_with(kind: CompilerKind, mode: Mode, library: Option<Library<'_>>) -> Graph {
        planned_for(
            Target::native(HostOs::Windows).unwrap(),
            kind,
            mode,
            library,
        )
    }

    /// [`planned_with`] for `target`, on a Windows host.
    fn planned_for(
        target: Target,
        kind: CompilerKind,
        mode: Mode,
        library: Option<Library<'_>>,
    ) -> Graph {
        planned_lto(target, kind, mode, library, false)
    }

    /// [`planned_for`], linked with LTO when `lto`.
    fn planned_lto(
        target: Target,
        kind: CompilerKind,
        mode: Mode,
        library: Option<Library<'_>>,
        lto: bool,
    ) -> Graph {
        let sources = sources();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            target,
        );
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                kind,
                Profile::DEV,
                lang,
                target,
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let mut link = compile(Lang::Cxx, PROGRAM);
        link.profile.lto = lto;
        // A library and what its link reads: the library tests look for it.
        if library.is_some() {
            link.build.links = vec!["user32".into()];
            link.build.lib_dirs = vec!["C:/p/libs".into()];
        }
        plan(&Plan {
            package: "app",
            sources: &sources,
            products: Products::Programs { mode, library },
            layout: &layout,
            kind,
            version: Version {
                major: 16,
                minor: 2,
                patch: 0,
            },
            program: Path::new("C:/cl.exe"),
            sanitizer_runtime: None,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: false,
            dependency_libraries: &[],
            run_dirs: &[],
            unity: None,
            pch: None,
        })
    }

    /// On Windows a link, a DLL's link and an archive pass their arguments
    /// in a response file quoted as their tool reads one, and a compile
    /// never; elsewhere none does (`docs/en/specs/build.md`, "Response
    /// files").
    ///
    /// Mutation: give a compile a response file, quote one compiler's as
    /// another's, or use one on Linux; this test fails.
    #[test]
    fn links_and_archives_on_windows_go_through_a_response_file() {
        let windows = Target::native(HostOs::Windows).unwrap();
        let of = |graph: &Graph, linking: fn(&StepKind) -> bool| -> Vec<Option<Quoting>> {
            graph
                .steps
                .iter()
                .filter(|s| linking(&s.kind))
                .map(|s| s.response)
                .collect()
        };
        let link = |k: &StepKind| matches!(k, StepKind::Link { .. } | StepKind::LinkShared { .. });
        let archive = |k: &StepKind| matches!(k, StepKind::Archive { .. });
        let compile = |k: &StepKind| matches!(k, StepKind::Compile { .. });
        for (kind, links, archives) in [
            (CompilerKind::Msvc, Quoting::Windows, Quoting::Windows),
            (CompilerKind::ClangCl, Quoting::Windows, Quoting::Windows),
            (CompilerKind::Clang, Quoting::Gnu, Quoting::Windows),
            (CompilerKind::Gcc, Quoting::Gnu, Quoting::Gnu),
        ] {
            let shared = planned_for(windows, kind, Mode::Compile, Some(Library::Shared("app")));
            let staticly = planned_for(windows, kind, Mode::Compile, Some(Library::Static("app")));
            assert!(
                of(&shared, link).iter().all(|q| *q == Some(links)),
                "{kind:?}"
            );
            assert!(!of(&shared, link).is_empty());
            assert_eq!(of(&staticly, archive), [Some(archives)], "{kind:?}");
            assert!(of(&shared, compile).iter().all(Option::is_none), "{kind:?}");
        }
        let linux = Target::native(HostOs::Linux).unwrap();
        let graph = planned_for(
            linux,
            CompilerKind::Gcc,
            Mode::Compile,
            Some(Library::Static("app")),
        );
        assert!(graph.steps.iter().all(|s| s.response.is_none()));
    }

    /// A static library is one archive step after the body's compiles, of
    /// their objects in the body's order and nothing else, run with the
    /// archiver beside the driver into `lib/`; a check archives nothing.
    ///
    /// Mutations:
    /// - wait for no compile
    /// - take the entry files' objects
    /// - reverse the objects
    /// - run the driver
    /// - put the library beside the executables
    /// - archive in a check
    ///
    /// Each makes this test fail.
    #[test]
    fn a_static_library_archives_the_body_after_it_compiles() {
        let graph = planned_with(
            CompilerKind::Gcc,
            Mode::Compile,
            Some(Library::Static("app")),
        );
        let archives: Vec<&Step> = graph
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::Archive { .. }))
            .collect();
        let [archive] = archives[..] else {
            panic!("{archives:?}")
        };
        assert_eq!(archive.kind, StepKind::Archive { lib: "app".into() });
        assert_eq!(archive.program, Path::new("C:/ar.exe"));
        assert_eq!(archive.output, Path::new("C:/p/target/debug/lib/libapp.a"));
        let body: Vec<usize> = graph
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                matches!(&s.kind, StepKind::Compile { source }
                    if source.ends_with("a.cpp") || source.ends_with("b.c"))
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(archive.after, body);
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        // GCC names what it opens from the root.
        let objects: Vec<PathBuf> = body
            .iter()
            .map(|&i| layout.from_root(&graph.steps[i].output))
            .collect();
        assert_eq!(
            archive.args,
            archive_args(
                layout.target(),
                CompilerKind::Gcc,
                &objects,
                &layout.from_root(&archive.output)
            )
        );

        let check = planned_with(
            CompilerKind::Clang,
            Mode::Check,
            Some(Library::Static("app")),
        );
        assert!(
            !check
                .steps
                .iter()
                .any(|s| matches!(s.kind, StepKind::Archive { .. })),
            "a check archives"
        );
    }

    /// A shared library is one link after the body's compiles, of their
    /// objects alone, with the link driver (GCC's `g++` for a C++ body):
    /// the DLL beside the executables, its import library and PDB in
    /// `lib/`, relinked when a library of `links` changes, as an
    /// executable is; the package's executables write no import library.
    ///
    /// Mutations:
    /// - wait for no compile
    /// - put the DLL in `lib/`, or the import library or PDB beside the
    ///   executables
    /// - archive instead
    /// - link with `gcc`
    /// - leave `links` out of what it reads and searches
    /// - leave the executables writing an import library
    ///
    /// Each makes this test fail.
    #[test]
    fn a_shared_library_links_the_body_into_a_dll() {
        let graph = planned_with(
            CompilerKind::Msvc,
            Mode::Compile,
            Some(Library::Shared("app")),
        );
        let shared: Vec<&Step> = graph
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::LinkShared { .. }))
            .collect();
        let [dll] = shared[..] else {
            panic!("{shared:?}")
        };
        assert!(
            !graph
                .steps
                .iter()
                .any(|s| matches!(s.kind, StepKind::Archive { .. })),
            "a shared library archived"
        );
        assert_eq!(
            dll.kind,
            StepKind::LinkShared {
                lib: "app".into(),
                import: Some(PathBuf::from("C:/p/target/debug/lib/app.lib")),
                api_macro: "APP_API".into(),
            }
        );
        assert_eq!(dll.output, Path::new("C:/p/target/debug/app.dll"));
        assert_eq!(dll.program, Path::new("C:/cl.exe"));
        let body: Vec<usize> = graph
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                matches!(&s.kind, StepKind::Compile { source }
                    if source.ends_with("a.cpp") || source.ends_with("b.c"))
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(dll.after, body);
        let args = args(dll);
        assert!(args.contains(&"/LD".to_owned()), "{args:?}");
        assert!(
            args.iter().any(|a| a
                .strip_prefix("/PDB:")
                .is_some_and(|p| Path::new(p) == Path::new("C:/p/target/debug/lib/app.pdb"))),
            "{args:?}"
        );
        assert_eq!(dll.searched, [PathBuf::from("C:/p/libs")]);
        assert_eq!(dll.looked_for, [PathBuf::from("user32.lib")]);
        for link in graph
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::Link { .. }))
        {
            assert!(
                link.args.iter().any(|a| a == "/NOIMPLIB"),
                "{:?}",
                link.args
            );
        }

        let gcc = planned_with(
            CompilerKind::Gcc,
            Mode::Compile,
            Some(Library::Shared("app")),
        );
        let dll = gcc
            .steps
            .iter()
            .find(|s| matches!(s.kind, StepKind::LinkShared { .. }))
            .unwrap();
        assert_eq!(dll.program, Path::new("C:/g++.exe"));
        assert!(
            args.iter().any(|a| a
                .strip_prefix("/IMPLIB:")
                .is_some_and(|p| Path::new(p) == Path::new("C:/p/target/debug/lib/app.lib"))),
            "{args:?}"
        );
    }

    /// A macOS link with LTO and debug information keeps its LTO object
    /// beside the package's objects, named after what it links, so each
    /// executable and the shared library has its own (`docs/en/specs/build.md`,
    /// "Linking").
    ///
    /// Mutation: in `plan`, give either link another package's or another
    /// output's LTO object; this test fails.
    #[test]
    fn a_macos_lto_link_keeps_its_object_beside_the_package_s() {
        let macos = Target::native(HostOs::Macos).unwrap();
        let graph = planned_lto(
            macos,
            CompilerKind::AppleClang,
            Mode::Compile,
            Some(Library::Shared("app")),
            true,
        );
        let kept: Vec<(String, String)> = graph
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::Link { .. } | StepKind::LinkShared { .. }))
            .map(|s| {
                let args: Vec<String> = s
                    .args
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                let at = args
                    .iter()
                    .position(|a| a == "-object_path_lto")
                    .unwrap_or_else(|| panic!("{args:?}"));
                (
                    s.output.file_name().unwrap().to_string_lossy().into_owned(),
                    args[at + 2].clone(),
                )
            })
            .collect();
        // The library and at least one executable.
        assert!(kept.iter().any(|(o, _)| o.ends_with(".dylib")), "{kept:?}");
        assert!(kept.iter().any(|(o, _)| !o.ends_with(".dylib")), "{kept:?}");
        for (output, object) in kept {
            assert_eq!(
                Path::new(&object),
                Path::new("C:/p/target/debug/obj/app").join(format!("{output}.lto.o")),
                "{output}"
            );
        }
    }

    /// For a Linux target, on any host, a static library is
    /// `lib/lib<name>.a` and a shared one `lib<name>.so` beside the
    /// executables, linked with no import library (`docs/en/specs/build.md`,
    /// "Output"). The test uses Clang, whose Windows names differ from both.
    ///
    /// Mutation: in `plan`, pass a Windows target to `static_library_file`
    /// or `shared_library_files`; this test fails.
    #[test]
    fn a_linux_target_plans_lib_name_a_and_lib_name_so() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let only = |graph: &Graph, kind: fn(&StepKind) -> bool| {
            let found: Vec<Step> = graph
                .steps
                .iter()
                .filter(|s| kind(&s.kind))
                .cloned()
                .collect();
            let [step] = &found[..] else {
                panic!("{found:?}")
            };
            step.clone()
        };
        let archive = only(
            &planned_for(
                linux,
                CompilerKind::Clang,
                Mode::Compile,
                Some(Library::Static("app")),
            ),
            |k| matches!(k, StepKind::Archive { .. }),
        );
        assert_eq!(archive.output, Path::new("C:/p/target/debug/lib/libapp.a"));
        let shared = only(
            &planned_for(
                linux,
                CompilerKind::Clang,
                Mode::Compile,
                Some(Library::Shared("app")),
            ),
            |k| matches!(k, StepKind::LinkShared { .. }),
        );
        assert_eq!(
            shared.kind,
            StepKind::LinkShared {
                lib: "app".into(),
                import: None,
                api_macro: "APP_API".into(),
            }
        );
        assert_eq!(shared.output, Path::new("C:/p/target/debug/libapp.so"));
    }

    fn args(step: &Step) -> Vec<String> {
        step.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// Each source compiles once, in its own language, to its own object; each
    /// executable links its own entry's object and every body object, after
    /// those compiles, with its own subsystem.
    ///
    /// Mutations:
    /// - compile a body source per executable
    /// - link a bin without the body or with another bin's entry
    /// - compile in the package's language
    /// - order a link before its compiles
    ///
    /// Each makes this test fail.
    #[test]
    fn each_source_compiles_once_and_each_bin_links_its_own() {
        let g = graph(CompilerKind::Msvc);
        let kinds: Vec<&StepKind> = g.steps.iter().map(|s| &s.kind).collect();
        assert_eq!(
            kinds,
            [
                &StepKind::Compile {
                    source: "C:/p/src/a.cpp".into()
                },
                &StepKind::Compile {
                    source: "C:/p/src/b.c".into()
                },
                &StepKind::Compile {
                    source: "C:/p/src/main.cpp".into()
                },
                &StepKind::Compile {
                    source: "C:/p/src/bin/tool.c".into()
                },
                &StepKind::Link { bin: "app".into() },
                &StepKind::Link { bin: "tool".into() },
            ]
        );
        assert!(args(&g.steps[1]).contains(&"/TC".to_owned()));
        assert!(args(&g.steps[0]).contains(&"/TP".to_owned()));
        assert_eq!(
            g.steps[0].output,
            Path::new("C:/p/target/debug/obj/app/src/a.cpp.obj")
        );

        let (app, tool) = (&g.steps[4], &g.steps[5]);
        assert_eq!(app.after, [2, 0, 1]);
        assert_eq!(tool.after, [3, 0, 1]);
        for (link, own, other) in [(app, 2, 3), (tool, 3, 2)] {
            let a = args(link);
            for i in [own, 0, 1] {
                assert!(
                    a.contains(&g.steps[i].output.display().to_string()),
                    "{a:?}"
                );
            }
            assert!(
                !a.contains(&g.steps[other].output.display().to_string()),
                "{a:?}"
            );
        }
        assert_eq!(app.output, Path::new("C:/p/target/debug/app.exe"));
        assert!(args(app).contains(&"/SUBSYSTEM:CONSOLE".to_owned()));
        assert!(args(tool).contains(&"/SUBSYSTEM:WINDOWS".to_owned()));
        for (i, step) in g.steps.iter().enumerate() {
            assert!(step.after.iter().all(|&a| a < i), "{i}");
        }
    }

    /// Only cl.exe echoes the source's file name, so only its compiles
    /// specify a line to drop.
    ///
    /// Mutation: drop a line for clang or clang-cl, give links an echo, or
    /// name the path instead of the file; this test fails.
    #[test]
    fn only_cl_compiles_have_an_echo() {
        let msvc = graph(CompilerKind::Msvc);
        assert_eq!(msvc.steps[0].echo.as_deref(), Some("a.cpp"));
        assert_eq!(msvc.steps[4].echo, None);
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            assert!(
                graph(kind).steps.iter().all(|s| s.echo.is_none()),
                "{kind:?}"
            );
        }
    }

    /// Each compile writes its headers to its own file beside its object,
    /// named by the dependency arguments that come after everything else, and
    /// reads its source; a link has no header file.
    ///
    /// Mutations:
    /// - share one dependency file between compiles
    /// - put the dependency arguments before the user's flags
    /// - give a link a header file
    /// - leave the source out of what a compile reads
    ///
    /// Each makes this test fail.
    #[test]
    fn each_compile_names_its_own_header_file() {
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
        ] {
            let g = graph(kind);
            let mut files = Vec::new();
            for step in &g.steps[..4] {
                let headers = step.headers.as_ref().unwrap();
                assert_eq!(headers.file().parent(), step.output.parent(), "{kind:?}");
                assert_eq!(
                    step.dependency,
                    dependency_args(kind, headers.file()),
                    "{kind:?}"
                );
                let StepKind::Compile { source } = &step.kind else {
                    panic!("{kind:?}");
                };
                assert_eq!(step.reads, std::slice::from_ref(source));
                files.push(headers.file().to_owned());
            }
            files.sort();
            files.dedup();
            assert_eq!(files.len(), 4, "{kind:?}");
            let expected = match kind.dependencies() {
                Dependencies::SourceDependencies => "json",
                Dependencies::DepFile => "d",
            };
            assert_eq!(files[0].extension().unwrap(), expected, "{kind:?}");
            assert!(g.steps[4..].iter().all(|s| s.headers.is_none()), "{kind:?}");
        }
    }

    /// An MSVC dev build's executable links, test executables included,
    /// name their `.ilk` beside them and the `.lib` files they read (a
    /// dependency's library and a `lib-dirs` library), so a changed library
    /// can make them link in full; the DLL's link, a release build and
    /// clang-cl name none
    /// (`docs/en/specs/build.md`, "Incremental linking").
    ///
    /// Mutations run, each making this test fail:
    /// - never set it, set it on every link, or leave test executables out
    /// - leave out the dependency's archive or the `lib-dirs` library
    /// - name the `.ilk` after anything but the executable
    #[test]
    fn an_incremental_link_names_its_ilk_and_its_libraries() {
        let root = tempfile::tempdir().unwrap();
        let prebuilt = root.path().join("prebuilt");
        std::fs::create_dir_all(&prebuilt).unwrap();
        std::fs::write(prebuilt.join("pre.lib"), "").unwrap();
        let target = Target::native(HostOs::Windows).unwrap();
        let libraries = [DependencyLibrary {
            file: PathBuf::from("C:/p/target/debug/lib/geo.lib"),
            cxx: false,
        }];
        let runtime = Path::new("C:/home/cuno/test_main.c");
        let executables = [TestExecutable {
            name: "app".into(),
            file: None,
            cuno_beside: false,
        }];
        let planned_as = |kind: CompilerKind, profile: Profile, tests: bool| {
            let layout = Layout::new(
                &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
                profile,
                Path::new("C:/p"),
                HostOs::Windows,
                target,
            );
            let compile = |lang, purpose: Purpose| {
                compile_settings(
                    None,
                    kind,
                    profile,
                    lang,
                    target,
                    Path::new(BUNDLED),
                    purpose.test,
                    purpose.mode,
                )
            };
            let mut link = compile(Lang::C, PROGRAM);
            link.build.links = vec!["pre".into()];
            link.build.lib_dirs = vec![prebuilt.clone()];
            let sources = c_sources();
            let products = if tests {
                Products::Tests {
                    mode: Mode::Compile,
                    executables: &executables,
                    runtime,
                    tests_runtime: runtime,
                    framework_sources: None,
                }
            } else {
                Products::Programs {
                    mode: Mode::Compile,
                    library: Some(Library::Shared("app")),
                }
            };
            let g = plan(&Plan {
                package: "app",
                sources: &sources,
                products,
                layout: &layout,
                kind,
                version: Version {
                    major: 19,
                    minor: 52,
                    patch: 0,
                },
                program: Path::new("C:/vc/cl.exe"),
                sanitizer_runtime: None,
                compile: &compile,
                link: (&link.build, &link.profile),
                color: false,
                dependency_libraries: &libraries,
                run_dirs: &[],
                unity: None,
                pch: None,
            });
            g.steps
                .into_iter()
                .filter(|s| matches!(s.kind, StepKind::Link { .. } | StepKind::LinkShared { .. }))
                .map(|s| {
                    (
                        matches!(s.kind, StepKind::Link { .. }),
                        s.output,
                        s.incremental,
                    )
                })
                .collect::<Vec<_>>()
        };
        let planned = |kind, profile| planned_as(kind, profile, false);
        let test_links = planned_as(CompilerKind::Msvc, Profile::DEV, true);
        assert!(!test_links.is_empty());
        for (_, _, incremental) in test_links {
            let incremental = incremental.expect("a test executable's link");
            assert!(
                (incremental.libraries.iter()).any(|l| l.ends_with("geo.lib")),
                "{incremental:?}"
            );
        }
        let mut executables_seen = 0;
        for (exe, output, incremental) in planned(CompilerKind::Msvc, Profile::DEV) {
            if !exe {
                assert_eq!(incremental, None, "the DLL");
                continue;
            }
            executables_seen += 1;
            let incremental = incremental.expect("the executable's link");
            assert_eq!(incremental.ilk, output.with_extension("ilk"));
            let names: Vec<_> = (incremental.libraries.iter())
                .map(|l| l.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert!(names.contains(&"geo.lib".to_owned()), "{names:?}");
            assert!(names.contains(&"pre.lib".to_owned()), "{names:?}");
            assert!(names.iter().all(|n| n.ends_with(".lib")), "{names:?}");
        }
        assert!(executables_seen > 0);
        for (kind, profile) in [
            (CompilerKind::Msvc, Profile::RELEASE),
            (CompilerKind::ClangCl, Profile::DEV),
        ] {
            for (_, _, incremental) in planned(kind, profile) {
                assert_eq!(incremental, None, "{kind:?} {profile:?}");
            }
        }
    }

    /// A link reads the libraries of `links` found in `lib-dirs`, the first
    /// directory that has one winning; a library found in none is left to
    /// `LIB`.
    ///
    /// Mutation: read every directory's copy, the last one, or a library found
    /// nowhere; this test fails.
    #[test]
    fn a_link_reads_the_libraries_found_in_lib_dirs() {
        let root = tempfile::tempdir().unwrap();
        let (first, second) = (root.path().join("one"), root.path().join("two"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("foo.lib"), "").unwrap();
        }
        std::fs::write(second.join("bar.lib"), "").unwrap();
        let mut build = compile_settings(
            None,
            CompilerKind::Clang,
            Profile::DEV,
            Lang::Cxx,
            Target::native(HostOs::Windows).unwrap(),
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        )
        .build;
        build.links = vec!["foo".into(), "bar".into(), "kernel32".into()];
        build.lib_dirs = vec![first.clone(), second.clone()];
        assert_eq!(
            libraries(
                Target::native(HostOs::Windows).unwrap(),
                CompilerKind::Msvc,
                &build
            ),
            [first.join("foo.lib"), second.join("bar.lib")]
        );
    }

    /// GCC's `ld` tries every name of a library in one directory before the
    /// next directory, so a link reads the first directory's file whatever
    /// its name, and within a directory the name `ld` tries first.
    ///
    /// Mutation: search by name across every directory first, or try
    /// `<lib>.lib` before `lib<lib>.a`; this test fails. (The whole order is
    /// guarded by `a_library_is_the_files_its_linker_tries` in cuno-toolchain.)
    #[test]
    fn gcc_reads_a_library_as_its_ld_searches() {
        let root = tempfile::tempdir().unwrap();
        let (first, second) = (root.path().join("one"), root.path().join("two"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(first.join("libfoo.a"), "").unwrap();
        std::fs::write(second.join("libfoo.dll.a"), "").unwrap();
        std::fs::write(second.join("bar.lib"), "").unwrap();
        std::fs::write(second.join("libbar.a"), "").unwrap();
        let mut build = compile_settings(
            None,
            CompilerKind::Gcc,
            Profile::DEV,
            Lang::Cxx,
            Target::native(HostOs::Windows).unwrap(),
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        )
        .build;
        build.links = vec!["foo".into(), "bar".into()];
        build.lib_dirs = vec![first.clone(), second.clone()];
        assert_eq!(
            libraries(
                Target::native(HostOs::Windows).unwrap(),
                CompilerKind::Gcc,
                &build
            ),
            [first.join("libfoo.a"), second.join("libbar.a")]
        );
    }

    /// On Linux a link reads `lib<lib>.so` before `lib<lib>.a` in each
    /// directory, and the first directory holding either, so a change to a
    /// static library in `lib-dirs` relinks (`docs/en/specs/build.md`,
    /// "Deciding what changed").
    ///
    /// Mutation: give Linux the Windows names (`<lib>.lib`), or try `.a`
    /// before `.so`; this test fails.
    #[test]
    fn a_linux_link_reads_a_library_as_ld_searches() {
        let root = tempfile::tempdir().unwrap();
        let (first, second) = (root.path().join("one"), root.path().join("two"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(first.join("libfoo.a"), "").unwrap();
        std::fs::write(second.join("libfoo.so"), "").unwrap();
        std::fs::write(second.join("libbar.a"), "").unwrap();
        std::fs::write(second.join("libbar.so"), "").unwrap();
        std::fs::write(second.join("baz.lib"), "").unwrap();
        let linux = Target::native(HostOs::Linux).unwrap();
        let mut build = compile_settings(
            None,
            CompilerKind::Gcc,
            Profile::DEV,
            Lang::C,
            linux,
            Path::new(BUNDLED),
            false,
            Mode::Compile,
        )
        .build;
        build.links = vec!["foo".into(), "bar".into(), "baz".into()];
        build.lib_dirs = vec![first.clone(), second.clone()];
        assert_eq!(
            libraries(linux, CompilerKind::Gcc, &build),
            [first.join("libfoo.a"), second.join("libbar.so")]
        );
    }

    /// A `lib-dirs` entry given through a junction is named from the root
    /// where it leads, as before objects were named with their directories
    /// resolved once: what MinGW is given is the path the ASCII check read
    /// (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
    ///
    /// Mutation: name `lib-dirs` with `FromRoot` as the objects are; this
    /// test fails.
    #[cfg(windows)]
    #[test]
    fn a_library_directory_through_a_junction_is_named_where_it_leads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        std::fs::create_dir_all(root.join("vendor").join("lib")).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("libjunction"))
            .arg(root.join("vendor").join("lib"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let windows = Target::native(HostOs::Windows).unwrap();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.join("target")),
            Profile::DEV,
            &root,
            HostOs::Windows,
            windows,
        );
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                CompilerKind::Gcc,
                Profile::DEV,
                lang,
                windows,
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let mut link = compile(Lang::Cxx, PROGRAM);
        link.build.lib_dirs = vec![root.join("libjunction")];
        let in_root = |name: &str| source(&root.join(name).to_string_lossy(), Lang::C);
        let sources = Sources {
            bins: vec![Bin {
                name: "tool".into(),
                entry: in_root("src/main.c"),
                subsystem: Subsystem::Console,
            }],
            body: vec![in_root("src/b.c")],
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        };
        let g = plan(&Plan {
            package: "app",
            sources: &sources,
            products: Products::Programs {
                mode: Mode::Compile,
                library: None,
            },
            layout: &layout,
            kind: CompilerKind::Gcc,
            version: Version {
                major: 16,
                minor: 2,
                patch: 0,
            },
            program: Path::new("C:/m/bin/cc.exe"),
            sanitizer_runtime: None,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: false,
            dependency_libraries: &[],
            run_dirs: &[],
            unity: None,
            pch: None,
        });
        let args: Vec<String> = (g.steps.iter())
            .flat_map(|s| {
                s.args
                    .iter()
                    .map(|a| a.to_string_lossy().replace('\\', "/"))
            })
            .collect();
        assert!(args.iter().any(|a| a.ends_with("vendor/lib")), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("libjunction")), "{args:?}");
    }

    /// On Windows, GCC and the Clangs are given the objects, the executable
    /// and `lib-dirs` inside the project relative to its root, where the
    /// step runs: GCC's assembler and linker cannot open a path that is not
    /// ASCII, LLVM's linker cannot write one holding `%`, and the root's own
    /// path may be either. What is outside stays as it is, MSVC gets absolute
    /// paths, and the records keep absolute paths.
    ///
    /// Mutation: give GCC or a Clang an absolute object, executable or
    /// library directory, give MSVC or Apple Clang a relative one, or record
    /// a relative output; this test fails.
    #[test]
    fn gcc_s_and_the_clangs_paths_are_named_from_the_root() {
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        for kind in CompilerKind::ALL {
            let compile = |lang, purpose: Purpose| {
                compile_settings(
                    None,
                    kind,
                    Profile::DEV,
                    lang,
                    Target::native(HostOs::Windows).unwrap(),
                    Path::new(BUNDLED),
                    purpose.test,
                    purpose.mode,
                )
            };
            let mut link = compile(Lang::Cxx, PROGRAM);
            link.build.lib_dirs = vec!["C:/p/libs".into(), "D:/elsewhere".into()];
            let sources = c_sources();
            let g = plan(&Plan {
                package: "app",
                sources: &sources,
                products: Products::Programs {
                    mode: Mode::Compile,
                    library: None,
                },
                layout: &layout,
                kind,
                version: Version {
                    major: 16,
                    minor: 2,
                    patch: 0,
                },
                program: Path::new("C:/m/bin/cc.exe"),
                sanitizer_runtime: None,
                compile: &compile,
                link: (&link.build, &link.profile),
                color: false,
                dependency_libraries: &[],
                run_dirs: &[],
                unity: None,
                pch: None,
            });
            let args: Vec<String> = g
                .steps
                .iter()
                .flat_map(|s| {
                    s.args
                        .iter()
                        .map(|a| a.to_string_lossy().replace('\\', "/"))
                })
                .collect();
            let relative = matches!(
                kind,
                CompilerKind::Gcc | CompilerKind::Clang | CompilerKind::ClangCl
            );
            for (absolute, from_root) in [
                (
                    "C:/p/target/debug/obj/app/src/main.c.obj",
                    "target/debug/obj/app/src/main.c.obj",
                ),
                ("C:/p/target/debug/tool.exe", "target/debug/tool.exe"),
                ("C:/p/libs", "libs"),
            ] {
                let want = if relative { from_root } else { absolute };
                assert!(
                    args.iter()
                        .any(|a| a.ends_with(want) && (relative || a.contains(absolute))),
                    "{kind:?} {want} in {args:?}"
                );
                if relative {
                    assert!(
                        !args.iter().any(|a| a.contains(absolute)),
                        "{kind:?} {absolute} in {args:?}"
                    );
                }
            }
            // Each compile names its own object as the link does.
            for step in &g.steps {
                if let StepKind::Compile { .. } = step.kind {
                    let named: Vec<String> = step
                        .args
                        .iter()
                        .map(|a| a.to_string_lossy().replace('\\', "/"))
                        .collect();
                    let output = step.output.to_string_lossy().replace('\\', "/");
                    let absolute = named.iter().any(|a| a.ends_with(&output));
                    assert_eq!(absolute, !relative, "{kind:?} {named:?}");
                }
            }
            // Outside the root, a path stays as it is; the records keep the
            // full paths, under the layout's root `C:/p`, either way. Checked
            // as that prefix, not with `is_absolute`: a Linux host does not
            // read `C:/p` as absolute.
            assert!(args.iter().any(|a| a.contains("D:/elsewhere")), "{kind:?}");
            assert!(
                g.steps.iter().all(|s| s.output.starts_with("C:/p")),
                "{kind:?}"
            );
        }
    }

    /// GCC building for Linux is given every path as the records hold it,
    /// as every other compiler is: its tools open any path, so nothing is
    /// made relative to the root, neither a compile's object nor what a
    /// link or an archive opens.
    ///
    /// Mutation: in `plan`, call `needs_ascii_paths` with a Windows target
    /// for the compiles or for the links; this test fails.
    #[test]
    fn gcc_building_for_linux_is_given_paths_as_they_are() {
        let g = planned_for(
            Target::native(HostOs::Linux).unwrap(),
            CompilerKind::Gcc,
            Mode::Compile,
            Some(Library::Static("app")),
        );
        let mut steps = [false; 3];
        for step in &g.steps {
            let args = args(step);
            let i = match step.kind {
                StepKind::Compile { .. } => 0,
                StepKind::Link { .. } => 1,
                StepKind::Archive { .. } => 2,
                _ => continue,
            };
            steps[i] = true;
            assert!(
                args.iter().any(|a| Path::new(a) == step.output),
                "{:?} names its output as it is: {args:?}",
                step.kind
            );
            assert!(
                !args
                    .iter()
                    .any(|a| a.replace('\\', "/").starts_with("target/")),
                "{args:?}"
            );
        }
        assert_eq!(steps, [true; 3], "a compile, a link and an archive");
    }

    /// GCC links a program with C++ in it with `g++`, one of C only with
    /// `gcc`, and looks in `lib-dirs` for every name its `ld` tries. The
    /// plan's GCC version reaches the link, so GCC 16 links `libstdc++exp`
    /// for C++.
    ///
    /// Mutations:
    /// - link C++ with `gcc`
    /// - link C with `g++`
    /// - look for one name only
    /// - hand the link a fixed GCC 13 instead of the plan's version
    ///
    /// Each makes this test fail.
    #[test]
    fn gcc_links_cxx_with_g_plus_plus_and_looks_for_every_name() {
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        let kind = CompilerKind::Gcc;
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                kind,
                Profile::DEV,
                lang,
                Target::native(HostOs::Windows).unwrap(),
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let mut link = compile(Lang::Cxx, PROGRAM);
        link.build.links = vec!["z".into()];
        for (sources, driver) in [
            (sources(), "C:/m/bin/g++.exe"),
            (c_sources(), "C:/m/bin/gcc.exe"),
        ] {
            let g = plan(&Plan {
                package: "app",
                sources: &sources,
                products: Products::Programs {
                    mode: Mode::Compile,
                    library: None,
                },
                layout: &layout,
                kind,
                version: Version {
                    major: 16,
                    minor: 2,
                    patch: 0,
                },
                program: Path::new("C:/m/bin/gcc.exe"),
                sanitizer_runtime: None,
                compile: &compile,
                link: (&link.build, &link.profile),
                color: false,
                dependency_libraries: &[],
                run_dirs: &[],
                unity: None,
                pch: None,
            });
            let last = g.steps.last().unwrap();
            for step in &g.steps {
                let want = match step.kind {
                    StepKind::Link { .. } => driver,
                    _ => "C:/m/bin/gcc.exe",
                };
                assert_eq!(step.program, Path::new(want), "{:?}", step.kind);
                // The version reaches the link: GCC 16 links libstdc++exp
                // for C++ (`build.md`, "Settings and flags").
                if matches!(step.kind, StepKind::Link { .. }) {
                    let exp = step.args.iter().any(|a| a == "-lstdc++exp");
                    assert_eq!(exp, driver.ends_with("g++.exe"), "{:?}", step.kind);
                }
            }
            assert_eq!(
                last.looked_for,
                [
                    "libz.dll.a",
                    "z.dll.a",
                    "libz.a",
                    "z.lib",
                    "libz.lib",
                    "libz.dll",
                    "z.dll"
                ]
                .map(PathBuf::from)
            );
        }
    }

    /// A compile searches cuno's own include directories, then
    /// `include-dirs`; a link searches `lib-dirs` for every library of
    /// `links`, found there or not (`build.md`, "Deciding what changed").
    ///
    /// Mutation: leave cuno's own directories or `include-dirs` out of a
    /// compile's search, give a link no `lib-dirs`, or look only for the
    /// libraries found; this test fails.
    #[test]
    fn a_step_says_where_its_tool_searches() {
        let sources = sources();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        let kind = CompilerKind::Msvc;
        let compile = |lang, purpose: Purpose| {
            let mut settings = compile_settings(
                None,
                kind,
                Profile::DEV,
                lang,
                Target::native(HostOs::Windows).unwrap(),
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            );
            settings.include_dirs = vec!["C:/p/src".into()];
            settings.build.include_dirs = vec!["C:/p/hdr".into()];
            settings
        };
        let mut link = compile(Lang::Cxx, PROGRAM);
        link.build.lib_dirs = vec!["C:/p/lib".into()];
        link.build.links = vec!["kernel32".into()];
        let g = plan(&Plan {
            package: "app",
            sources: &sources,
            products: Products::Programs {
                mode: Mode::Compile,
                library: None,
            },
            layout: &layout,
            kind,
            version: Version {
                major: 16,
                minor: 2,
                patch: 0,
            },
            program: Path::new("C:/cl.exe"),
            sanitizer_runtime: None,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: false,
            dependency_libraries: &[],
            run_dirs: &[],
            unity: None,
            pch: None,
        });
        let (first, last) = (&g.steps[0], g.steps.last().unwrap());
        assert_eq!(
            first.searched,
            [PathBuf::from("C:/p/src"), PathBuf::from("C:/p/hdr")]
        );
        assert!(first.looked_for.is_empty());
        assert_eq!(last.searched, [PathBuf::from("C:/p/lib")]);
        assert_eq!(last.looked_for, [PathBuf::from("kernel32.lib")]);
    }

    /// With color, a compile by clang or clang-cl gets the color flags
    /// separately from its arguments, which stay as without color; MSVC and links get
    /// none (`commands.md`, "Format").
    ///
    /// Mutation: give MSVC or a link the flags, put them among the
    /// arguments, or give them without color; this test fails.
    #[test]
    fn only_clangs_compiles_are_asked_for_color() {
        let colored = |kind, color| {
            let sources = sources();
            let layout = Layout::new(
                &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
                Profile::DEV,
                Path::new("C:/p"),
                HostOs::Windows,
                Target::native(HostOs::Windows).unwrap(),
            );
            let compile = |lang, purpose: Purpose| {
                compile_settings(
                    None,
                    kind,
                    Profile::DEV,
                    lang,
                    Target::native(HostOs::Windows).unwrap(),
                    Path::new(BUNDLED),
                    purpose.test,
                    purpose.mode,
                )
            };
            let link = compile(Lang::Cxx, PROGRAM);
            plan(&Plan {
                package: "app",
                sources: &sources,
                products: Products::Programs {
                    mode: Mode::Compile,
                    library: None,
                },
                layout: &layout,
                kind,
                version: Version {
                    major: 16,
                    minor: 2,
                    patch: 0,
                },
                program: Path::new("C:/clang.exe"),
                sanitizer_runtime: None,
                compile: &compile,
                link: (&link.build, &link.profile),
                color,
                dependency_libraries: &[],
                run_dirs: &[],
                unity: None,
                pch: None,
            })
        };
        let flags = ["-fcolor-diagnostics", "-fansi-escape-codes"].map(OsString::from);
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            let (on, off) = (colored(kind, true), colored(kind, false));
            assert_eq!(on.steps[0].color, flags, "{kind:?}");
            assert_eq!(on.steps[0].args, off.steps[0].args, "{kind:?}");
            assert!(off.steps[0].color.is_empty(), "{kind:?}");
            assert!(on.steps.last().unwrap().color.is_empty(), "{kind:?}");
        }
        assert!(colored(CompilerKind::Msvc, true).steps[0].color.is_empty());
    }

    /// In check mode every source is checked, with the check switch and no
    /// object, each leaving its stamp beside where its object would be, and
    /// nothing is linked; on MSVC, which checks by compiling, the check is
    /// the build's own compile steps, and nothing is linked
    /// (`docs/en/specs/build.md`, "Always-on flags").
    ///
    /// Mutations:
    /// - keep the compile switch or the object
    /// - give the checks the objects' paths
    /// - keep the links
    /// - let MSVC check with `/Zs` or with steps other than the build's
    ///
    /// Each makes this test fail.
    #[test]
    fn a_check_checks_every_source_and_links_nothing() {
        let check = planned(CompilerKind::Msvc, Mode::Check);
        let build = planned(CompilerKind::Msvc, Mode::Compile);
        assert_eq!(check.steps.len(), 4, "msvc");
        assert_eq!(check.steps, build.steps[..4], "msvc");
        assert!(
            check
                .steps
                .iter()
                .all(|s| matches!(s.kind, StepKind::Compile { .. })),
            "msvc"
        );
        for (kind, switch, object) in [
            (CompilerKind::ClangCl, "/Zs", "/Fo"),
            (CompilerKind::Clang, "-fsyntax-only", "-o"),
        ] {
            let g = planned(kind, Mode::Check);
            assert_eq!(g.steps.len(), 4, "{kind:?}");
            for step in &g.steps {
                let StepKind::Check { source } = &step.kind else {
                    panic!("{kind:?}: {:?}", step.kind);
                };
                let a = args(step);
                assert_eq!(a[0], switch, "{kind:?}");
                assert!(!a.iter().any(|x| x.starts_with(object)), "{kind:?}: {a:?}");
                let name = source.file_name().unwrap().to_string_lossy();
                assert!(
                    step.output.ends_with(format!("{name}.check")),
                    "{}",
                    step.output.display()
                );
            }
            assert!(
                g.steps[0]
                    .output
                    .starts_with("C:/p/target/debug/obj/app/src"),
                "{}",
                g.steps[0].output.display()
            );
        }
    }

    /// The libraries of the packages a package depends on follow its own
    /// objects, in the order given, on every link, its DLL's included; on
    /// GCC a static library with C++ objects makes a package of C alone
    /// link with `g++` and the C++ runtime, and a DLL does not.
    ///
    /// Mutation: leave the libraries off a link, put them before the
    /// objects or in another order, or decide the driver from the
    /// package's own objects alone; this test fails.
    #[test]
    fn dependency_libraries_follow_the_objects_on_every_link() {
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        );
        let kind = CompilerKind::Gcc;
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                kind,
                Profile::DEV,
                lang,
                Target::native(HostOs::Windows).unwrap(),
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let link = compile(Lang::C, PROGRAM);
        let library = |file: &str, cxx| DependencyLibrary {
            file: PathBuf::from(file),
            cxx,
        };
        for (libraries, driver) in [
            (
                vec![
                    library("C:/p/target/debug/lib/libgeo.a", true),
                    library("C:/p/target/debug/lib/libbase.dll.a", false),
                ],
                "C:/m/bin/g++.exe",
            ),
            (
                vec![
                    library("C:/p/target/debug/lib/libgeo.a", false),
                    library("C:/p/target/debug/lib/libbase.dll.a", false),
                ],
                "C:/m/bin/gcc.exe",
            ),
        ] {
            let sources = c_sources();
            let g = plan(&Plan {
                package: "app",
                sources: &sources,
                products: Products::Programs {
                    mode: Mode::Compile,
                    library: Some(Library::Shared("app")),
                },
                layout: &layout,
                kind,
                version: Version {
                    major: 16,
                    minor: 2,
                    patch: 0,
                },
                program: Path::new("C:/m/bin/gcc.exe"),
                sanitizer_runtime: None,
                compile: &compile,
                link: (&link.build, &link.profile),
                color: false,
                dependency_libraries: &libraries,
                run_dirs: &[],
                unity: None,
                pch: None,
            });
            let links: Vec<&Step> = g
                .steps
                .iter()
                .filter(|s| matches!(s.kind, StepKind::Link { .. } | StepKind::LinkShared { .. }))
                .collect();
            assert_eq!(links.len(), 2);
            for step in links {
                assert_eq!(step.program, Path::new(driver), "{:?}", step.kind);
                let position = |name: &str| {
                    step.args
                        .iter()
                        .position(|a| Path::new(a) == Path::new(name))
                        .unwrap_or_else(|| panic!("{name} in {:?}", step.args))
                };
                let (object, geo, base) = (
                    step.args
                        .iter()
                        .position(|a| a.to_string_lossy().ends_with("b.c.obj"))
                        .unwrap(),
                    position("target/debug/lib/libgeo.a"),
                    position("target/debug/lib/libbase.dll.a"),
                );
                assert!(object < geo && geo < base, "{:?}", step.args);
            }
        }
    }

    /// A plan of `body` (and one entry, `src/main.cpp`) for `products`,
    /// with a unity build excluding `exclude` when given.
    fn unity_plan<'a>(
        body: &'a Sources,
        products: Products<'a>,
        layout: &'a Layout,
        exclude: Option<&'a [cuno_manifest::UnityExclude]>,
        compile: &'a dyn Fn(Lang, Purpose) -> CompileSettings,
        link: &'a CompileSettings,
    ) -> Plan<'a> {
        Plan {
            package: "app",
            sources: body,
            products,
            layout,
            kind: CompilerKind::Clang,
            version: Version {
                major: 20,
                minor: 0,
                patch: 0,
            },
            program: Path::new("C:/clang.exe"),
            sanitizer_runtime: None,
            compile,
            link: (&link.build, &link.profile),
            color: false,
            dependency_libraries: &[],
            run_dirs: &[],
            unity: exclude,
            pch: None,
        }
    }

    /// A program's unity build batches the body under `src/` by language,
    /// in path order, eight sources to a file under `obj/<package>/unity/`.
    /// Each file is named after a hash of its text, which includes each
    /// source as spelled. The entry, an excluded source (matched without
    /// regard to case on Windows) and a source outside `src/`, such as a
    /// rule's output, compile alone. Each batch's step reads the sources it
    /// holds. A test build, a check and `compile_commands.json` describe
    /// each source as written, and without a unity build nothing is batched
    /// (`docs/en/specs/build.md`, "Build settings").
    ///
    /// Mutations:
    /// - change the batch size
    /// - mix the languages
    /// - batch the entry, an excluded or a generated source
    /// - match the exclusion by case
    /// - name a batch by its place rather than its text
    /// - respell its includes
    /// - leave the batch's sources out of what it reads
    /// - batch for a test build, a check or `compile_commands.json`
    ///
    /// Each makes this test fail.
    #[test]
    fn unity_batches_are_eight_by_path_per_language() {
        // Spelled with the host's separator, which a batch keeps.
        let spelled = |name: &str| format!("C:/p/src{}{name}", std::path::MAIN_SEPARATOR);
        let mut body: Vec<Source> = (0..10)
            .map(|i| source(&spelled(&format!("a{i:02}.cpp")), Lang::Cxx))
            .collect();
        body.push(source("C:/p/src/c.c", Lang::C));
        body.push(source("C:/p/src/Legacy/old.cpp", Lang::Cxx));
        body.push(source("C:/p/target/debug/gen/app/made.cpp", Lang::Cxx));
        let sources = Sources {
            bins: vec![Bin {
                name: "app".into(),
                entry: source("C:/p/src/main.cpp", Lang::Cxx),
                subsystem: Subsystem::Console,
            }],
            body,
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        };
        let target = Target::native(HostOs::Windows).unwrap();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            target,
        );
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                CompilerKind::Clang,
                Profile::DEV,
                lang,
                target,
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let link = compile(Lang::Cxx, PROGRAM);
        let exclude = [cuno_manifest::UnityExclude {
            pattern: cuno_manifest::Glob::parse("src/legacy/*").unwrap(),
            workspace_root: None,
        }];
        let programs = || Products::Programs {
            mode: Mode::Compile,
            library: None,
        };
        let plan = unity_plan(
            &sources,
            programs(),
            &layout,
            Some(&exclude),
            &compile,
            &link,
        );
        let files = unity_files(&plan);
        let dir = Path::new("C:/p/target/debug/obj/app/unity");
        let sizes: Vec<(Lang, usize)> = files.iter().map(|f| (f.lang, f.sources.len())).collect();
        assert_eq!(sizes, [(Lang::C, 1), (Lang::Cxx, 8), (Lang::Cxx, 2)]);
        for file in &files {
            let hash = crate::state::fnv(file.text().as_bytes());
            let (name, extension) = match file.lang {
                Lang::C => ("c", "c"),
                Lang::Cxx => ("cxx", "cpp"),
            };
            assert_eq!(
                file.path,
                dir.join(format!("{name}-{hash:016x}.{extension}"))
            );
        }
        assert_eq!(files[1].sources[0], Path::new(&spelled("a00.cpp")));
        assert_eq!(
            files[2].sources,
            [
                Path::new(&spelled("a08.cpp")),
                Path::new(&spelled("a09.cpp"))
            ]
        );
        assert_eq!(
            files[2].text(),
            format!(
                "#include \"{}\"\n#include \"{}\"\n",
                spelled("a08.cpp"),
                spelled("a09.cpp")
            )
        );
        // Another list is another file.
        assert_ne!(files[1].path, files[2].path);

        let graph = super::plan(&plan);
        let compiled: Vec<&Path> = graph
            .steps
            .iter()
            .filter_map(|s| match &s.kind {
                StepKind::Compile { source } => Some(source.as_path()),
                _ => None,
            })
            .collect();
        assert_eq!(
            compiled,
            [
                files[0].path.as_path(),
                files[1].path.as_path(),
                files[2].path.as_path(),
                Path::new("C:/p/src/Legacy/old.cpp"),
                Path::new("C:/p/target/debug/gen/app/made.cpp"),
                Path::new("C:/p/src/main.cpp"),
            ]
        );
        let batch = graph
            .steps
            .iter()
            .find(|s| matches!(&s.kind, StepKind::Compile { source } if *source == files[2].path))
            .unwrap();
        assert_eq!(
            batch.reads,
            [
                files[2].path.clone(),
                PathBuf::from(spelled("a08.cpp")),
                PathBuf::from(spelled("a09.cpp")),
            ]
        );
        let mut object = files[2].path.clone().into_os_string();
        object.push(".obj");
        assert_eq!(batch.output, PathBuf::from(object));

        for products in [
            Products::Programs {
                mode: Mode::Check,
                library: None,
            },
            Products::Tests {
                mode: Mode::Compile,
                executables: &[],
                runtime: Path::new("C:/home/cuno/test_main.c"),
                tests_runtime: Path::new("C:/home/cuno/test_main.c"),
                framework_sources: None,
            },
            Products::CompileCommands { benches: &[] },
        ] {
            let plan = unity_plan(&sources, products, &layout, Some(&exclude), &compile, &link);
            assert!(unity_files(&plan).is_empty());
        }
        let off = unity_plan(&sources, programs(), &layout, None, &compile, &link);
        assert!(unity_files(&off).is_empty());
    }

    /// The steps compiling something, by what they compile.
    fn compiles(graph: &Graph) -> Vec<(&Path, &Step)> {
        graph
            .steps
            .iter()
            .filter_map(|s| match &s.kind {
                StepKind::Compile { source } | StepKind::Check { source } => {
                    Some((source.as_path(), s))
                }
                _ => None,
            })
            .collect()
    }

    /// A package's precompiled header is made first, in its language, by
    /// the step each source of that language waits for: cl from an empty
    /// source whose object every link takes, clang and GCC from the header,
    /// GCC through a file beside its `.gch`. A C source in a C++ package
    /// neither waits nor force-includes it; the test build makes its own;
    /// `compile_commands.json` and a check that does not compile only
    /// force-include it (`docs/en/specs/build.md`, "Build settings").
    ///
    /// Mutations:
    /// - plan no PCH step
    /// - let a source of its language not wait for it
    /// - give it to a C source
    /// - leave cl's object out of the links
    /// - share it with the test build
    /// - use it for `compile_commands.json` or a check
    ///
    /// Each makes this test fail.
    #[test]
    fn a_pch_is_made_first_and_used_by_its_language() {
        let mut sources = sources();
        sources.body.push(source("C:/p/src/c.c", Lang::C));
        let target = Target::native(HostOs::Windows).unwrap();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            target,
        );
        let header = Path::new("C:/p/src/pch.h");
        for kind in [CompilerKind::Msvc, CompilerKind::Clang, CompilerKind::Gcc] {
            let compile = |lang, purpose: Purpose| {
                compile_settings(
                    None,
                    kind,
                    Profile::DEV,
                    lang,
                    target,
                    Path::new(BUNDLED),
                    purpose.test,
                    purpose.mode,
                )
            };
            let link = compile(Lang::Cxx, PROGRAM);
            let programs = Products::Programs {
                mode: Mode::Compile,
                library: None,
            };
            let plan = Plan {
                kind,
                pch: Some((header, Lang::Cxx)),
                ..unity_plan(&sources, programs, &layout, None, &compile, &link)
            };
            let files = pch_files(&plan, purpose(&plan)).unwrap();
            let dir = Path::new("C:/p/target/debug/obj/app/pch");
            match kind {
                CompilerKind::Msvc => {
                    assert_eq!(files.source, dir.join("pch.cpp"), "{kind:?}");
                    assert_eq!(
                        files.written.as_deref(),
                        Some("typedef int cuno_precompiled_header_;\n")
                    );
                    assert_eq!(files.pch, dir.join("pch.h.cl.pch"));
                }
                CompilerKind::Clang => {
                    assert_eq!(files.source, header);
                    assert_eq!(files.written, None);
                    assert_eq!(files.pch, dir.join("pch.h.pch"));
                }
                _ => {
                    assert_eq!(files.source.file_name().unwrap(), "pch.h");
                    assert!(files.source.starts_with(dir), "{:?}", files.source);
                    assert_eq!(
                        files.written.as_deref(),
                        Some("#include \"C:/p/src/pch.h\"\n")
                    );
                    assert_eq!(files.pch, files.source.with_extension("h.gch"));
                }
            }
            let graph = super::plan(&plan);
            let compiled = compiles(&graph);
            let (made, maker) = compiled[0];
            assert_eq!(made, files.source.as_path(), "{kind:?}");
            assert_eq!(maker.output, files.output, "{kind:?}");
            let maker_index = graph.steps.iter().position(|s| s == maker).unwrap();
            for (source, step) in &compiled[1..] {
                let cxx = source.extension().is_some_and(|e| e == "cpp");
                assert_eq!(
                    step.after.contains(&maker_index),
                    cxx,
                    "{kind:?} {source:?}"
                );
                let forced = step.args.iter().any(|a| {
                    let a = a.to_string_lossy();
                    a.contains("pch.h")
                });
                assert_eq!(forced, cxx, "{kind:?} {source:?}");
            }
            let linked = graph
                .steps
                .iter()
                .any(|s| matches!(s.kind, StepKind::Link { .. }) && s.after.contains(&maker_index));
            assert_eq!(linked, kind == CompilerKind::Msvc, "{kind:?}");

            let tests = Plan {
                kind,
                pch: Some((header, Lang::Cxx)),
                ..unity_plan(
                    &sources,
                    Products::Tests {
                        mode: Mode::Compile,
                        executables: &[],
                        runtime: Path::new("C:/home/cuno/test_main.c"),
                        tests_runtime: Path::new("C:/home/cuno/test_main.c"),
                        framework_sources: None,
                    },
                    &layout,
                    None,
                    &compile,
                    &link,
                )
            };
            let test_files = pch_files(&tests, purpose(&tests)).unwrap();
            assert!(
                !test_files.pch.starts_with(dir),
                "{kind:?}: {:?}",
                test_files.pch
            );

            for products in [
                Products::CompileCommands { benches: &[] },
                Products::Programs {
                    mode: Mode::Check,
                    library: None,
                },
            ] {
                // A compiler that checks by compiling uses the PCH in a check,
                // as the spec specifies; only the others are tested here.
                if kind.checks_by_compiling() && matches!(products, Products::Programs { .. }) {
                    continue;
                }
                let only = Plan {
                    kind,
                    pch: Some((header, Lang::Cxx)),
                    ..unity_plan(&sources, products, &layout, None, &compile, &link)
                };
                let graph = super::plan(&only);
                for (source, step) in compiles(&graph) {
                    assert!(step.after.is_empty(), "{kind:?} {source:?}");
                    let uses = step.args.iter().any(|a| {
                        let a = a.to_string_lossy();
                        a.starts_with("/Yu")
                            || a.starts_with("/Yc")
                            || a == "-include-pch"
                            || a == "-Winvalid-pch"
                    });
                    assert!(!uses, "{kind:?} {source:?}");
                }
            }
        }
    }

    /// A PCH is made only where a source takes it: none for a package with
    /// no source of the header's language, such as a header-only library;
    /// none for MSVC's test build of C, whose sources each define their
    /// own `CUNO_TEST_UNIT`; never given to cuno's test runtime or the
    /// framework sources it compiles; made from `pch.c` for a C package on
    /// cl; and GCC's file is kept per header (`docs/en/specs/build.md`,
    /// "Build settings").
    ///
    /// Mutations:
    /// - make a PCH no source takes
    /// - use it in MSVC's test build of C
    /// - leave it unmade in MSVC's program build of C, or its test build
    ///   of C++
    /// - give the runtime or a framework's sources the header
    /// - compile those as C
    /// - link doctest's main beside cuno's, or link its implementation into
    ///   neither executable
    /// - make cl's C PCH from `pch.cpp`
    /// - put two headers' GCC files in one directory
    ///
    /// Each makes this test fail.
    #[test]
    fn a_pch_is_made_only_where_a_source_takes_it() {
        let target = Target::native(HostOs::Windows).unwrap();
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            target,
        );
        let c_package = c_sources();
        let header = Path::new("C:/p/src/pch.h");
        let runtime = Path::new("C:/home/cuno/test_main.c");
        let executables = [TestExecutable {
            name: "app".into(),
            file: None,
            cuno_beside: false,
        }];
        let plan_for_lang =
            |kind: CompilerKind, sources: &Sources, products: Products<'_>, pch: Lang| {
                let compile = move |lang, purpose: Purpose| {
                    compile_settings(
                        None,
                        kind,
                        Profile::DEV,
                        lang,
                        target,
                        Path::new(BUNDLED),
                        purpose.test,
                        purpose.mode,
                    )
                };
                let link = compile(Lang::C, PROGRAM);
                let plan = Plan {
                    kind,
                    pch: Some((header, pch)),
                    ..unity_plan(sources, products, &layout, None, &compile, &link)
                };
                (pch_files(&plan, purpose(&plan)), super::plan(&plan))
            };
        let plan_for = |kind: CompilerKind, sources: &Sources, products: Products<'_>| {
            plan_for_lang(kind, sources, products, Lang::C)
        };
        let programs = || Products::Programs {
            mode: Mode::Compile,
            library: None,
        };
        let tests = || Products::Tests {
            mode: Mode::Compile,
            executables: &executables,
            runtime,
            tests_runtime: runtime,
            framework_sources: None,
        };

        let (files, _) = plan_for(CompilerKind::Msvc, &c_package, programs());
        let files = files.unwrap();
        assert_eq!(
            files.source,
            Path::new("C:/p/target/debug/obj/app/pch/pch.c")
        );
        // Only a test build of C gives each source its own unit: MSVC's
        // program build of C and its test build of C++ make their PCH.
        assert!(files.made);
        let (files, _) = plan_for_lang(CompilerKind::Msvc, &test_sources(), tests(), Lang::Cxx);
        assert!(files.unwrap().made);
        let none = Sources {
            bins: Vec::new(),
            body: Vec::new(),
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        };
        assert_eq!(plan_for(CompilerKind::Msvc, &none, programs()).0, None);

        let (files, graph) = plan_for(CompilerKind::Msvc, &c_package, tests());
        assert!(!files.unwrap().made);
        assert!(compiles(&graph).iter().all(|(_, s)| s.after.is_empty()));
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            let (files, graph) = plan_for(kind, &c_package, tests());
            assert!(files.unwrap().made, "{kind:?}");
            let (_, given) = compiles(&graph)
                .into_iter()
                .find(|(source, _)| *source == runtime)
                .expect("the runtime is compiled");
            assert!(
                !given
                    .args
                    .iter()
                    .any(|a| a.to_string_lossy().contains("pch")),
                "{kind:?}: {:?}",
                given.args
            );
        }

        // A framework's sources cuno compiles are not the package's either.
        let doctest = FrameworkSources {
            implementation: PathBuf::from("C:/home/cuno/doctest_impl.cpp"),
            main: PathBuf::from("C:/home/cuno/doctest_main.cpp"),
        };
        let cxx_package = test_sources();
        let with_file = [
            TestExecutable {
                name: "tests-t".into(),
                file: Some(cxx_package.integration_tests[0].clone()),
                cuno_beside: false,
            },
            TestExecutable {
                name: "tests-t-cuno".into(),
                file: Some(cxx_package.integration_tests[0].clone()),
                cuno_beside: true,
            },
        ];
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                CompilerKind::Clang,
                Profile::DEV,
                lang,
                target,
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let link = compile(Lang::Cxx, PROGRAM);
        let products = Products::Tests {
            mode: Mode::Compile,
            executables: &with_file,
            runtime,
            tests_runtime: Path::new("C:/home/cuno/test_registry.c"),
            framework_sources: Some(&doctest),
        };
        let plan = Plan {
            kind: CompilerKind::Clang,
            pch: Some((header, Lang::Cxx)),
            ..unity_plan(&cxx_package, products, &layout, None, &compile, &link)
        };
        let graph = super::plan(&plan);
        let given = |path: &Path| {
            let (_, step) = (compiles(&graph).into_iter())
                .find(|(source, _)| *source == path)
                .unwrap_or_else(|| panic!("{} is compiled", path.display()));
            step.args
                .iter()
                .any(|a| a.to_string_lossy().contains("pch"))
        };
        assert!(given(Path::new("C:/p/tests/t.cpp")));
        assert!(!given(&doctest.implementation));
        assert!(!given(&doctest.main));
        // Both compiled as C++; the implementation linked into both
        // executables of the file, the main into the framework's alone,
        // each with its runtime.
        for source in [&doctest.implementation, &doctest.main] {
            let (_, step) = (compiles(&graph).into_iter())
                .find(|(s, _)| *s == source.as_path())
                .unwrap();
            assert!(
                step.args
                    .iter()
                    .any(|a| a.to_string_lossy().starts_with("-std=c++")),
                "{:?}",
                step.args
            );
        }
        let linked = |bin: &str| -> Vec<&Path> {
            let step = (graph.steps.iter())
                .find(|s| matches!(&s.kind, StepKind::Link { bin: b } if b == bin))
                .unwrap();
            (step.after.iter())
                .filter_map(|&i| match &graph.steps[i].kind {
                    StepKind::Compile { source } => Some(source.as_path()),
                    _ => None,
                })
                .filter(|s| s.starts_with("C:/home"))
                .collect()
        };
        assert_eq!(
            linked("tests-t"),
            [
                Path::new("C:/home/cuno/test_registry.c"),
                &doctest.implementation,
                &doctest.main
            ]
        );
        assert_eq!(
            linked("tests-t-cuno"),
            [runtime, doctest.implementation.as_path()]
        );

        let gcc = |header: &'static str| {
            let compile = |lang, purpose: Purpose| {
                compile_settings(
                    None,
                    CompilerKind::Gcc,
                    Profile::DEV,
                    lang,
                    target,
                    Path::new(BUNDLED),
                    purpose.test,
                    purpose.mode,
                )
            };
            let link = compile(Lang::C, PROGRAM);
            let plan = Plan {
                kind: CompilerKind::Gcc,
                pch: Some((Path::new(header), Lang::C)),
                ..unity_plan(&c_package, programs(), &layout, None, &compile, &link)
            };
            pch_files(&plan, purpose(&plan)).unwrap().source
        };
        let (one, other) = (gcc("C:/p/src/a/pch.h"), gcc("C:/p/src/b/pch.h"));
        assert_eq!(one.file_name(), other.file_name());
        assert_ne!(one.parent(), other.parent());
    }

    /// A package with an executable, a body source, a test file and a
    /// helper under `tests/`.
    fn test_sources() -> Sources {
        Sources {
            bins: vec![Bin {
                name: "app".into(),
                entry: source("C:/p/src/main.cpp", Lang::Cxx),
                subsystem: Subsystem::Console,
            }],
            body: vec![source("C:/p/src/a.cpp", Lang::Cxx)],
            integration_tests: vec![source("C:/p/tests/t.cpp", Lang::Cxx)],
            test_helpers: vec![source("C:/p/tests/common/h.c", Lang::C)],
            warnings: Vec::new(),
        }
    }

    const RUNTIME: &str = "C:/home/include/0.0.0/cuno/test_main.c";

    fn test_plan(products: Products<'_>, sources: &Sources) -> Graph {
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(Path::new("C:/p/target")),
            Profile::DEV,
            Path::new("C:/p"),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
        )
        .for_tests();
        let kind = CompilerKind::Clang;
        let compile = |lang, purpose: Purpose| {
            compile_settings(
                None,
                kind,
                Profile::DEV,
                lang,
                Target::native(HostOs::Windows).unwrap(),
                Path::new(BUNDLED),
                purpose.test,
                purpose.mode,
            )
        };
        let link = compile(
            Lang::Cxx,
            Purpose {
                test: true,
                mode: Mode::Compile,
            },
        );
        plan(&Plan {
            package: "app",
            sources,
            products,
            layout: &layout,
            kind,
            version: Version {
                major: 16,
                minor: 2,
                patch: 0,
            },
            program: Path::new("C:/clang.exe"),
            sanitizer_runtime: None,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: false,
            dependency_libraries: &[],
            run_dirs: &[],
            unity: None,
            pch: None,
        })
    }

    fn compiled(g: &Graph) -> Vec<PathBuf> {
        g.steps
            .iter()
            .filter_map(|s| match &s.kind {
                StepKind::Compile { source } => Some(source.clone()),
                _ => None,
            })
            .collect()
    }

    /// A check of the tests (`cuno check --tests`) checks the body and the
    /// sources under `tests/` with `CUNO_TEST`, in the test layout, and
    /// leaves out cuno's runtime, the entry files and every link.
    ///
    /// Mutations: check the tests
    /// - without `CUNO_TEST`
    /// - in the program's layout
    /// - with the runtime
    /// - with links
    ///
    /// Each makes this test fail.
    #[test]
    fn a_check_of_the_tests_checks_the_test_build_and_links_nothing() {
        let sources = test_sources();
        let executables = crate::sources::test_executables(
            Path::new("C:/p"),
            "app",
            &sources,
            false,
            HostOs::Windows,
        )
        .unwrap();
        let g = test_plan(
            Products::Tests {
                executables: &executables,
                runtime: Path::new(RUNTIME),
                tests_runtime: Path::new(RUNTIME),
                framework_sources: None,
                mode: Mode::Check,
            },
            &sources,
        );
        let checked: Vec<&Path> = g
            .steps
            .iter()
            .map(|s| match &s.kind {
                StepKind::Check { source } => source.as_path(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            checked,
            [
                Path::new("C:/p/src/a.cpp"),
                Path::new("C:/p/tests/t.cpp"),
                Path::new("C:/p/tests/common/h.c"),
            ]
        );
        for step in &g.steps {
            assert!(
                args(step).contains(&"-DCUNO_TEST".to_owned()),
                "{:?}",
                args(step)
            );
            assert!(
                step.output.starts_with("C:/p/target/debug/test/app"),
                "{}",
                step.output.display()
            );
        }
    }

    /// The test build compiles the body, the sources under `tests/` and the
    /// runtime with `CUNO_TEST`, each once and the runtime as C, never an
    /// entry file. It links the in-source tests from the body and the
    /// runtime, and each test file with the helpers, the same body and the
    /// runtime, each into its own place as a console program
    /// (`project-layout.md`, "Linking rules"; `build.md`, "Output directory").
    ///
    /// Mutations:
    /// - compile an entry file
    /// - compile the body twice
    /// - leave out the helpers, the body or the runtime from a link
    /// - give a helper an executable of its own
    /// - link a test file into the in-source tests
    /// - take the first test file for every `tests/` executable
    /// - compile the runtime as C++
    /// - link a test executable as a Windows program
    /// - put one anywhere but `test/<package>/bin/`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_test_build_links_each_test_executable_as_the_spec_says() {
        let mut sources = test_sources();
        sources
            .integration_tests
            .push(source("C:/p/tests/u.cpp", Lang::Cxx));
        let executables = crate::sources::test_executables(
            Path::new("C:/p"),
            "app",
            &sources,
            false,
            HostOs::Windows,
        )
        .unwrap();
        let g = test_plan(
            Products::Tests {
                executables: &executables,
                runtime: Path::new(RUNTIME),
                tests_runtime: Path::new(RUNTIME),
                framework_sources: None,
                mode: Mode::Compile,
            },
            &sources,
        );
        assert_eq!(
            compiled(&g),
            [
                PathBuf::from("C:/p/src/a.cpp"),
                PathBuf::from("C:/p/tests/t.cpp"),
                PathBuf::from("C:/p/tests/u.cpp"),
                PathBuf::from("C:/p/tests/common/h.c"),
                PathBuf::from(RUNTIME),
            ]
        );
        for step in &g.steps {
            if matches!(step.kind, StepKind::Compile { .. }) {
                assert!(args(step).contains(&"-DCUNO_TEST".to_owned()), "{step:?}");
            }
        }
        // The runtime is C, compiled to the C standard.
        let runtime_args = args(&g.steps[4]);
        assert!(
            runtime_args.iter().any(|a| a.starts_with("-std=c1")),
            "{runtime_args:?}"
        );
        let object = |i: usize| g.steps[i].output.clone();
        assert_eq!(
            object(4),
            PathBuf::from("C:/p/target/debug/test/app/cuno/test_main.c.obj")
        );
        let links: Vec<(&str, &Path, Vec<PathBuf>)> = g
            .steps
            .iter()
            .filter_map(|s| match &s.kind {
                StepKind::Link { bin } => Some((
                    bin.as_str(),
                    s.output.as_path(),
                    s.after.iter().map(|&i| object(i)).collect(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            links,
            [
                (
                    "app",
                    Path::new("C:/p/target/debug/test/app/bin/app.exe"),
                    vec![object(0), object(4)]
                ),
                (
                    "tests-t",
                    Path::new("C:/p/target/debug/test/app/bin/tests-t.exe"),
                    vec![object(1), object(3), object(0), object(4)]
                ),
                (
                    "tests-u",
                    Path::new("C:/p/target/debug/test/app/bin/tests-u.exe"),
                    vec![object(2), object(3), object(0), object(4)]
                ),
            ]
        );
        for step in &g.steps[5..] {
            assert!(
                args(step).contains(&"-Wl,/subsystem:console".to_owned()),
                "{step:?}"
            );
        }
    }

    /// What compile_commands.json describes: every source of the test
    /// build but the runtime, and the entry files, with no link (`build.md`,
    /// "Output").
    ///
    /// Mutation: leave out the entry files or the sources under `tests/`,
    /// add the runtime, or link; this test fails.
    #[test]
    fn editors_see_every_source_but_the_runtime() {
        let g = test_plan(Products::CompileCommands { benches: &[] }, &test_sources());
        assert_eq!(
            compiled(&g),
            [
                PathBuf::from("C:/p/src/a.cpp"),
                PathBuf::from("C:/p/src/main.cpp"),
                PathBuf::from("C:/p/tests/t.cpp"),
                PathBuf::from("C:/p/tests/common/h.c"),
            ]
        );
        assert_eq!(g.steps.len(), 4, "no links");
    }
}
