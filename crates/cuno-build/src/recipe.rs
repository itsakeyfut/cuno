//! Building a library from a recipe: planning its CMake configure, build
//! and install, holding its build directory in cuno home, and placing what
//! it installs beside the program (`docs/en/specs/dependencies.md`,
//! "Building").

use crate::BuildError;
use crate::exec::{self, Event};
use crate::graph::{BuiltLibrary, DependencyLibrary, Graph, Step, StepKind};
use crate::layout::Layout;
use crate::toolchain::Toolchain;
use cuno_core::Shell;
use cuno_manifest::{LibKind, Profile, RecipeBuild, ResolvedPackage};
use cuno_toolchain::flags::Runtime;
use cuno_toolchain::flags::{
    SanitizerSetup, Sanitizers, cmake_compiler, library_files, shared_library_files,
    static_library_file,
};
use cuno_toolchain::{HostOs, Target, TargetOs};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Every file under `dir`, for a step that reads them all.
pub(crate) fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// What stands for a recipe's home in the arguments its key is made from.
const KEY_HOME: &str = "<home>";

/// Where `dependency`'s build is kept in cuno home for `tool` and `profile`,
/// and the key it is kept by: every input of the build, one per line, the
/// configure's arguments among them (`docs/en/specs/dependencies.md`,
/// "Building"). The directory is named by
/// the key's first 16 digits; the whole key is its `.id`.
pub(crate) fn recipe_home(
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    dependency: &ResolvedPackage,
    recipe: &RecipeBuild,
    sanitize: Sanitizers,
) -> (PathBuf, String) {
    let package = &dependency.manifest.package;
    let kind = dependency
        .manifest
        .lib
        .as_ref()
        .map(|lib| lib.kind.as_str());
    let mut key = vec![
        format!("kind {}", kind.unwrap_or("")),
        format!("links {}", recipe.links.join(" ")),
    ];
    // Their settings are among the arguments; a feature that sets nothing,
    // or sets what is already set, still gives a different build key.
    key.extend((recipe.features.iter()).map(|feature| format!("feature {feature}")));
    key.push(format!("version {}", package.version));
    key.extend((tool.identity.iter()).map(|i| format!("identity {}", i.to_string_lossy())));
    // CMake runs the configure; its version is in its directory's name.
    key.push(format!("cmake {}", recipe.cmake.display()));
    // Every argument the configure is given, from the function that gives
    // it, so no argument reaches CMake without reaching the key. What CMake
    // is given another way needs a line of its own, as the environment has
    // (`identity`). The directory is the only part of the arguments that
    // comes from the key, so a stand-in takes its place.
    let ConfigureArgs { args, .. } = configure_args(
        tool,
        profile,
        target,
        dependency,
        recipe,
        sanitize,
        Path::new(KEY_HOME),
    );
    key.extend((args.iter()).map(|arg| format!("arg {}", arg.to_string_lossy())));
    let key = key.join("\n") + "\n";
    let digits = format!("{:016x}", crate::state::fnv(key.as_bytes()));
    let dir = (recipe.builds).join(format!("{}-{}-{digits}", package.name, package.version));
    (dir, key)
}

/// The runtime the package's compiles use for `dependency`: the root's,
/// which the dependency was given when it was resolved.
pub(crate) fn recipe_runtime(
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    dependency: &ResolvedPackage,
) -> cuno_toolchain::flags::Runtime {
    (dependency.manifest)
        .build_settings(
            cuno_manifest::Os::from(target.os()),
            cuno_manifest::CompilerName::from(tool.selected.kind),
            profile,
        )
        .runtime
}

/// Writes `key` to `dir`'s `.id`. A directory made for another key with the
/// same first digits is emptied first, so nothing in it is reused.
/// Called with `dir` held, so it never empties one another cuno is building
/// in; the `.id` is written whole through a file beside it, so another cuno
/// never reads half of it.
pub(crate) fn claim_recipe_home(dir: &Path, key: &str) -> Result<(), BuildError> {
    let mut id = dir.as_os_str().to_owned();
    id.push(".id");
    let id = PathBuf::from(id);
    if std::fs::read_to_string(&id).is_ok_and(|made_for| made_for == key) {
        return Ok(());
    }
    let unwritable = |path: &Path, e: std::io::Error| {
        BuildError::HomeUnwritable(cuno_core::held::HomeUnwritable::new(path, e))
    };
    if let Err(e) = std::fs::remove_dir_all(dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(unwritable(dir, e));
    }
    // A `.id` that is a directory, made by hand or by accident, would make
    // every later write fail, so it is removed.
    if id.is_dir() {
        std::fs::remove_dir_all(&id).map_err(|e| unwritable(&id, e))?;
    }
    if let Some(parent) = id.parent() {
        std::fs::create_dir_all(parent).map_err(|e| unwritable(parent, e))?;
    }
    let mut written = id.as_os_str().to_owned();
    written.push(format!(".tmp-{}", std::process::id()));
    let written = PathBuf::from(written);
    std::fs::write(&written, key).map_err(|e| unwritable(&written, e))?;
    std::fs::rename(&written, &id).map_err(|e| unwritable(&id, e))
}

/// Holds the cuno-home build of every recipe `package` uses until the
/// guards are dropped, so two cunos never build one at once. A build that
/// another cuno holds is waited for, with a message saying so
/// (`docs/en/specs/dependencies.md`, "Building"). Once held, each is
/// claimed for its key. They are taken in
/// the order of their directories' names, the same in every cuno, so two
/// cunos each holding one never wait for each other.
pub(crate) fn hold_recipe_homes(
    packages: &[&ResolvedPackage],
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    shell: &mut Shell,
) -> Result<Vec<std::fs::File>, BuildError> {
    // Every package's recipes at once, each held once: a recipe two members
    // of a workspace use has one home, and a second hold on it would wait
    // forever.
    let mut homes: Vec<(PathBuf, String, &cuno_manifest::Package)> = (packages.iter())
        .flat_map(|package| {
            // The package's own sanitizers, which its recipes are built
            // with.
            let sanitize = package.manifest.profile_settings(profile).sanitize;
            (package.dependencies_in_build_order().into_iter()).map(move |d| (d, sanitize))
        })
        .filter_map(|(dependency, sanitize)| {
            let recipe = dependency.recipe()?;
            let (dir, key) = recipe_home(tool, profile, target, dependency, recipe, sanitize);
            Some((dir, key, &dependency.manifest.package))
        })
        .collect();
    homes.sort_by(|a, b| a.0.cmp(&b.0));
    homes.dedup_by(|a, b| a.0 == b.0);
    let mut held = Vec::new();
    for (dir, key, package) in homes {
        let file = cuno_core::held::hold_home_dir(&dir, None, &mut || {
            shell.status(
                "Waiting",
                format!(
                    "for {} v{}, which another cuno is building",
                    package.name, package.version
                ),
            );
        })
        .map_err(BuildError::HomeUnwritable)?;
        held.push(file);
        claim_recipe_home(&dir, &key)?;
    }
    Ok(held)
}

/// What `event` changes in the progress line of the recipes building:
/// each one's stage, from its configure starting to its build and install
/// ending, and Ninja's count while it builds (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache"). Every other step leaves it as it is.
pub(crate) fn recipe_stage(progress: &mut cuno_core::progress::Progress, event: &Event<'_>) {
    use crate::graph::RecipeStage;
    let shown = |step: &Step| match &step.kind {
        StepKind::Recipe {
            progress: Some(shown),
            ..
        } => Some(shown.clone()),
        _ => None,
    };
    // A configure that succeeded changes nothing: its recipe stays
    // `[configure]` until its build starts.
    match event {
        Event::Started(step) => {
            if let Some(s) = shown(step) {
                let stage = match s.stage {
                    RecipeStage::Configure => "configure",
                    RecipeStage::BuildAndInstall => "build",
                };
                progress.building(&s.name, stage);
            }
        }
        Event::Line(step, line) => {
            if let Some(s) = shown(step).filter(|s| s.stage == RecipeStage::BuildAndInstall)
                && let Some(stage) = exec::ninja_stage(line)
            {
                progress.building(&s.name, stage);
            }
        }
        // Done once built and installed, or as soon as a stage fails.
        Event::Finished(step, output) => {
            if let Some(s) =
                shown(step).filter(|s| s.stage == RecipeStage::BuildAndInstall || !output.success)
            {
                progress.done(&s.name);
            }
        }
        Event::Replayed(..) | Event::DatedAhead(_) | Event::UpToDate(_) | Event::Tick => {}
    }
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

/// The longest a recipe's build directory may be: CMake fails at an
/// object path over 250 characters, and this leaves 100 for the library's
/// own paths under it.
pub(crate) const RECIPE_BUILD_LIMIT: usize = 150;

/// The error for a recipe `name` built in `build_dir` when, on a Windows
/// `host`, the directory leaves CMake too little room (`dependencies.md`,
/// "Building"): its length in UTF-16 units, as Windows counts.
pub(crate) fn recipe_too_deep(name: &str, build_dir: &Path, host: HostOs) -> Option<BuildError> {
    let length = build_dir.to_string_lossy().encode_utf16().count();
    (host == HostOs::Windows && length > RECIPE_BUILD_LIMIT).then(|| {
        BuildError::RecipeBuildTooDeep {
            name: name.to_owned(),
            dir: build_dir.to_owned(),
            length,
        }
    })
}

/// The text of the file CMake includes into a recipe's project to give its
/// targets the root package's sanitizers (`CMAKE_PROJECT_INCLUDE`), from the
/// variables `CUNO_SANITIZE_COMPILE` (C and C++ only, so an assembler is not
/// given them) and `CUNO_SANITIZE_LINK`.
const SANITIZE_INCLUDE: &str = "# Written by cuno: the root package's sanitizers, for the recipe's own\n\
# targets alone, not CMake's checks (docs/en/specs/dependencies.md).\n\
if(CUNO_SANITIZE_COMPILE)\n  \
add_compile_options(\"$<$<COMPILE_LANGUAGE:C,CXX>:${CUNO_SANITIZE_COMPILE}>\")\n\
endif()\n\
if(CUNO_SANITIZE_LINK)\n  \
add_link_options(${CUNO_SANITIZE_LINK})\n\
endif()\n";

/// The name, in `builds`, of the file that holds `SANITIZE_INCLUDE`. It
/// holds the text's hash, so the argument that names it puts the text in the
/// build's key, and two cuno versions with different texts never share one
/// file.
fn sanitize_include_name() -> String {
    format!(
        "cuno-sanitize-{:016x}.cmake",
        crate::state::fnv(SANITIZE_INCLUDE.as_bytes())
    )
}

/// Writes `SANITIZE_INCLUDE` to `path`. The same for every recipe: written
/// once, and again only if it differs, through a file of this process's own
/// so two cunos never write one at once.
fn write_sanitize_include(path: &Path) -> Result<(), BuildError> {
    if std::fs::read_to_string(path).is_ok_and(|text| text == SANITIZE_INCLUDE) {
        return Ok(());
    }
    let unwritable = |path: &Path, e: std::io::Error| {
        BuildError::HomeUnwritable(cuno_core::held::HomeUnwritable::new(path, e))
    };
    let builds = path.parent().expect("under the builds directory");
    std::fs::create_dir_all(builds).map_err(|e| unwritable(builds, e))?;
    let mut own = path.as_os_str().to_owned();
    own.push(format!(".{}", std::process::id()));
    let own = PathBuf::from(own);
    std::fs::write(&own, SANITIZE_INCLUDE).map_err(|e| unwritable(&own, e))?;
    if let Err(e) = std::fs::rename(&own, path) {
        let _ = std::fs::remove_file(&own);
        // Another cuno wrote it first, with the same content.
        if !std::fs::read_to_string(path).is_ok_and(|text| text == SANITIZE_INCLUDE) {
            return Err(unwritable(path, e));
        }
    }
    Ok(())
}

/// What the configure step of a recipe is given.
pub(crate) struct ConfigureArgs {
    pub(crate) args: Vec<OsString>,
    /// Where `SANITIZE_INCLUDE` is to be written, when the arguments name it.
    pub(crate) include: Option<PathBuf>,
}

/// Builds the arguments of `dependency`'s configure step, with its build
/// under `home`. It writes nothing: `plan_recipe` writes the file the
/// arguments name.
///
/// The build's key is made from these arguments (`recipe_home`), so an
/// argument added here reaches the key (`docs/en/specs/dependencies.md`,
/// "Building"). `recipe_home` passes a stand-in for `home`, so whatever
/// depends on the build directory is made from `home`; nothing that differs
/// by run or by project (the project's copy of the install, a process id)
/// goes into the arguments, or every build would have a key of its own and
/// none would be reused.
pub(crate) fn configure_args(
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    dependency: &ResolvedPackage,
    recipe: &RecipeBuild,
    sanitize: Sanitizers,
    home: &Path,
) -> ConfigureArgs {
    let kind = tool.selected.kind;
    let runtime = recipe_runtime(tool, profile, target, dependency);
    let compiler = cmake_compiler(kind, &tool.selected.executable, target, runtime);
    let build_dir = home.join("build");
    let install = home.join("install");
    let define = |key: &str, value: &dyn AsRef<std::ffi::OsStr>| {
        let mut arg = OsString::from(format!("-D{key}="));
        arg.push(value.as_ref());
        arg
    };
    let mut args: Vec<OsString> = vec![
        "--fresh".into(),
        "--no-warn-unused-cli".into(),
        "--log-level=WARNING".into(),
        "-S".into(),
        recipe.source.clone().into(),
        "-B".into(),
        build_dir.clone().into(),
        "-G".into(),
        "Ninja".into(),
        define("CMAKE_MAKE_PROGRAM", &recipe.ninja),
        define("CMAKE_C_COMPILER", &compiler.c),
        define("CMAKE_CXX_COMPILER", &compiler.cxx),
        define("CMAKE_BUILD_TYPE", &"RelWithDebInfo"),
        // Applies whatever minimum CMake version the library declares.
        define("CMAKE_POLICY_DEFAULT_CMP0091", &"NEW"),
        define("CMAKE_INSTALL_PREFIX", &install),
        // Part of the command line that decides whether the step is up to
        // date, so a new compiler at the same path builds the library again.
        define("CUNO_COMPILER_VERSION", &tool.selected.version.to_string()),
        // Packages registered on the machine are not the recipe's
        // (`docs/en/specs/dependencies.md`, "Building").
        define("CMAKE_FIND_USE_PACKAGE_REGISTRY", &"OFF"),
        define("CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY", &"OFF"),
    ];
    if let Some(runtime) = compiler.msvc_runtime {
        args.push(define("CMAKE_MSVC_RUNTIME_LIBRARY", &runtime));
    }
    if let Some(target) = compiler.target {
        args.push(define("CMAKE_C_COMPILER_TARGET", &target));
        args.push(define("CMAKE_CXX_COMPILER_TARGET", &target));
    }
    if compiler.position_independent {
        args.push(define("CMAKE_POSITION_INDEPENDENT_CODE", &"ON"));
    }
    // On macOS, the SDK and CPU that cuno's own build uses, given
    // explicitly rather than left to CMake's defaults (`dependencies.md`, "Building"). `SDKROOT`
    // is always set for a macOS build: the toolchain stops without an SDK.
    if let Some(architectures) = compiler.osx_architectures {
        args.push(define("CMAKE_OSX_ARCHITECTURES", &architectures));
        if let Some(sdk) = tool.env.get("SDKROOT") {
            args.push(define("CMAKE_OSX_SYSROOT", &sdk));
        }
    }
    // The root package's sanitizers, so the library is checked as its
    // code is and links with it: MSVC's standard library refuses to link
    // code built with AddressSanitizer to code built without
    // (`dependencies.md`, "Building"). Given to the recipe's own targets
    // through a file CMake includes into its project, so that CMake's
    // checks (`try_compile`, `try_run`) are not built with them and a
    // recipe that sets its own `CMAKE_C_FLAGS` keeps them.
    let sanitizers = SanitizerSetup::new(
        kind,
        target,
        sanitize,
        runtime,
        &tool.selected.executable,
        tool.sanitizer_runtime,
    )
    .cmake(runtime);
    let mut include = None;
    if let Some(flags) = &sanitizers.compile {
        let path = recipe.builds.join(sanitize_include_name());
        args.push(define("CMAKE_PROJECT_INCLUDE", &path));
        include = Some(path);
        args.push(define("CUNO_SANITIZE_COMPILE", flags));
        if !sanitizers.link.is_empty() {
            args.push(define("CUNO_SANITIZE_LINK", &sanitizers.link.join(";")));
        }
    }
    if !compiler.link_flags.is_empty() {
        for what in ["EXE", "SHARED", "MODULE"] {
            args.push(define(
                &format!("CMAKE_{what}_LINKER_FLAGS"),
                &compiler.link_flags,
            ));
        }
    }
    // The recipe's own options, which may not set what cuno sets above
    // (`recipe` refuses them).
    args.extend((recipe.options.iter()).map(|(key, value)| define(key, value)));
    ConfigureArgs { args, include }
}

/// Plans `dependency`, a library from a recipe, as CMake's configure and its
/// build and install, with the package's compiler and runtime, optimized
/// with debug information whatever the profile; what it installs is linked
/// like a library cuno built (`docs/en/specs/dependencies.md`, "Building").
/// The configure starts afresh whenever it runs, so a cache another
/// compiler left is never reused.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_recipe(
    tool: &Toolchain<'_>,
    profile: Profile,
    host: HostOs,
    target: Target,
    dependency: &ResolvedPackage,
    recipe: &RecipeBuild,
    sanitize: Sanitizers,
    graph: &mut Graph,
    built: &mut Vec<BuiltLibrary>,
) -> Result<(), BuildError> {
    let kind = tool.selected.kind;
    let name = &dependency.manifest.package.name;
    let shared = dependency
        .manifest
        .lib
        .as_ref()
        .is_some_and(|lib| lib.kind == LibKind::Shared);
    // Built and installed in cuno home, under the build's key, then copied
    // into the project (`dependencies.md`, "Building").
    // Claimed for its key once it is held, when the build runs.
    let (home, _) = recipe_home(tool, profile, target, dependency, recipe, sanitize);
    let build_dir = home.join("build");
    if let Some(error) = recipe_too_deep(name, &build_dir, host) {
        return Err(error);
    }
    let install = home.join("install");
    let copy = recipe.install_dir();
    let ConfigureArgs { args, include } =
        configure_args(tool, profile, target, dependency, recipe, sanitize, &home);
    if let Some(path) = &include {
        write_sanitize_include(path)?;
    }
    let shown = |stage| {
        Some(crate::graph::RecipeProgress {
            name: name.clone(),
            stage,
        })
    };
    let step = |args: Vec<OsString>,
                output: PathBuf,
                after: Vec<usize>,
                also: Vec<PathBuf>,
                clean: Vec<PathBuf>,
                stand_ins: Vec<(PathBuf, Vec<PathBuf>)>,
                progress: Option<crate::graph::RecipeProgress>| Step {
        package: name.clone(),
        kind: StepKind::Recipe {
            also,
            clean,
            stand_ins,
            progress,
        },
        program: recipe.cmake.clone(),
        args,
        output,
        after,
        echo: None,
        headers: None,
        reads: Vec::new(),
        searched: Vec::new(),
        looked_for: Vec::new(),
        color: Vec::new(),
        takes_color: false,
        dependency: Vec::new(),
        response: None,
        whole_machine: None,
        incremental: None,
    };
    let configure = graph.steps.len();
    // A configure starts from nothing: what an earlier version, compiler or
    // option set built or installed is never taken for this one's.
    graph.steps.push(step(
        args,
        build_dir.join("CMakeCache.txt"),
        Vec::new(),
        Vec::new(),
        vec![build_dir.clone(), install.clone()],
        Vec::new(),
        shown(crate::graph::RecipeStage::Configure),
    ));
    // What each name is installed as on this compiler, as cuno names its
    // own libraries.
    let file = |link: &str| {
        let name = if shared {
            let files = shared_library_files(target, kind, link);
            files.import.unwrap_or(files.shared)
        } else {
            static_library_file(target, kind, link)
        };
        install.join("lib").join(name)
    };
    // The recipe names at least one (`recipe` refuses none).
    let mut libraries = recipe.links.iter().map(|l| file(l));
    let first = libraries
        .next()
        .expect("a recipe links at least one library");
    let also: Vec<PathBuf> = libraries.collect();
    // A MinGW import library that the install named differently is found
    // as `ld` finds one for `-l<name>`, a static archive `lib<name>.a`
    // included (`docs/en/specs/dependencies.md`,
    // "Building").
    let stand_ins: Vec<(PathBuf, Vec<PathBuf>)> =
        if shared && kind.finds_import_library_by_several_names(target) {
            (recipe.links.iter())
                .map(|link| {
                    let expected = file(link);
                    // In `ld`'s order, without the name cuno expects itself.
                    let others = library_files(target, kind, link)
                        .into_iter()
                        .map(|name| install.join("lib").join(name))
                        .filter(|other| *other != expected)
                        .collect();
                    (expected, others)
                })
                .collect()
        } else {
            Vec::new()
        };
    // The same files in the project's copy.
    let copied = |file: &Path| copy.join(file.strip_prefix(&install).expect("installed under it"));
    let install_step = graph.steps.len();
    graph.steps.push(step(
        vec![
            "--build".into(),
            build_dir.clone().into(),
            "--target".into(),
            "install".into(),
        ],
        first.clone(),
        vec![configure],
        also.clone(),
        Vec::new(),
        stand_ins,
        shown(crate::graph::RecipeStage::BuildAndInstall),
    ));
    // CMake's build runs a parallel build of its own, so it takes every job
    // slot and is told how many (`docs/en/specs/build.md`, "Parallelism and
    // priority").
    graph.steps[install_step].whole_machine = Some("--parallel".into());
    // An edited vendored source builds again; Ninja then rebuilds what the
    // edit touched, and configures again for an edited `CMakeLists.txt`.
    if recipe.editable {
        let mut files = Vec::new();
        files_under(&recipe.source, &mut files);
        files.sort();
        graph.steps[install_step].reads = files;
    }
    // The copy starts from an empty directory, so nothing an earlier key
    // installed is used; it runs again whenever the install in cuno home
    // changed, which it waits for.
    let copy_step = graph.steps.len();
    graph.steps.push(step(
        vec![
            "-E".into(),
            "copy_directory".into(),
            install.clone().into(),
            copy.clone().into(),
        ],
        copied(&first),
        vec![install_step],
        also.iter().map(|f| copied(f)).collect(),
        vec![copy.clone()],
        Vec::new(),
        None,
    ));
    // An edit may change only what the import library does not show, a
    // DLL's body, so on Windows the copy reads the DLLs too. Elsewhere the
    // shared library is the file linked, which the copy already makes.
    if recipe.editable && shared && target.os() == TargetOs::Windows {
        // The DLLs an earlier install left, by their own names, which a
        // library may name differently from its import libraries (GLFW's
        // `glfw3.dll` beside `glfw3dll.lib`). Before any install, the names
        // the import libraries give, which are missing and so make the copy
        // run.
        let bin = install.join("bin");
        let mut installed: Vec<PathBuf> = std::fs::read_dir(&bin)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Sorted, so the record does not follow the directory's order.
        installed.sort();
        graph.steps[copy_step].reads = if installed.is_empty() {
            (recipe.links.iter())
                .map(|link| bin.join(shared_library_files(target, kind, link).shared))
                .collect()
        } else {
            installed
        };
    }
    // A recipe CMake builds does not declare its language, so its library,
    // static or shared, may hold C++ and counts as C++ for the dependent's
    // link: the C++ driver brings what a shared library cannot link
    // itself, such as clang's sanitizer runtime for C++
    // (`docs/en/specs/build.md`, "Linking").
    for file in std::iter::once(&first).chain(&also) {
        built.push(BuiltLibrary {
            package: name.clone(),
            library: DependencyLibrary {
                file: copied(file),
                cxx: true,
            },
            step: copy_step,
        });
    }
    Ok(())
}

/// The steps that install the recipes `package` uses, directly or not: its
/// compiles wait for them, as they include what they install.
pub(crate) fn recipe_installs(package: &ResolvedPackage, built: &[BuiltLibrary]) -> Vec<usize> {
    let recipes: Vec<String> = package
        .dependencies_in_build_order()
        .into_iter()
        .filter(|d| d.recipe().is_some())
        .map(|d| d.manifest.package.name.clone())
        .collect();
    let mut steps: Vec<usize> = built
        .iter()
        .filter(|b| recipes.contains(&b.package))
        .map(|b| b.step)
        .collect();
    steps.dedup();
    steps
}

/// Puts the shared libraries every recipe installed beside the executables
/// of `layout`, as a shared dependency cuno built is
/// (`docs/en/specs/dependencies.md`, "Building"): on Windows the DLLs of
/// its `install/bin`, on Linux the `*.so` and `*.so.*` of its
/// `install/lib`, each link of them copied as the file it leads to
/// (`docs/en/specs/build.md`, "Output"). One there already with the same
/// size and time is left alone.
pub(crate) fn place_recipe_shared_libraries(
    package: &ResolvedPackage,
    layout: &Layout,
) -> Result<(), BuildError> {
    let (dir, is_shared_library): (&str, fn(&str) -> bool) = match layout.target().os() {
        TargetOs::Windows => ("bin", |name| {
            Path::new(name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        }),
        TargetOs::Linux => ("lib", |name| name.ends_with(".so") || name.contains(".so.")),
        // A recipe's `.dylib`, with CMake's `@rpath/` install name.
        TargetOs::Macos => ("lib", |name| name.ends_with(".dylib")),
    };
    for dependency in package.dependencies_in_build_order() {
        let Some(recipe) = dependency.recipe() else {
            continue;
        };
        let dir = recipe.install_dir().join(dir);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let from = entry.path();
            if !is_shared_library(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let to = layout.beside_executables(&entry.file_name().to_string_lossy());
            place_copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Copies `from` to `to`, keeping its time, unless a file of the same size
/// and time is there already. This is how a recipe's shared libraries and a rule's
/// outputs are put beside the executables (`docs/en/specs/build.md`,
/// "Output", "Custom rules").
pub(crate) fn place_copy(from: &Path, to: &Path) -> Result<(), BuildError> {
    let same = |a: &Path, b: &Path| {
        let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
            return false;
        };
        a.len() == b.len() && a.modified().ok() == b.modified().ok()
    };
    if same(from, to) {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| BuildError::NotPlaced {
            file: dir.display().to_string(),
            reason: e.to_string(),
        })?;
    }
    let not_placed = |e: std::io::Error| BuildError::NotPlaced {
        file: to.display().to_string(),
        reason: e.to_string(),
    };
    // A copy cannot be written over a read-only one, as the copy of an
    // installed library may be: the old copy goes first.
    if to.symlink_metadata().is_ok() {
        std::fs::remove_file(to).map_err(not_placed)?;
    }
    std::fs::copy(from, to).map_err(not_placed)?;
    // The copy keeps the original's time, so the next build finds it the
    // same: Windows' copy keeps it itself; elsewhere it is set through a
    // handle opened for reading, which a read-only copy allows its owner,
    // where one opened for writing is refused.
    #[cfg(not(windows))]
    if let Ok(modified) = std::fs::metadata(from).and_then(|m| m.modified()) {
        std::fs::File::open(to)
            .and_then(|file| file.set_modified(modified))
            .map_err(not_placed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use cuno_core::{Env, NameCase};
    use cuno_manifest::Manifest;
    use cuno_manifest::PackageKind;
    use cuno_toolchain::Version;
    use cuno_toolchain::compiler::CompilerKind;
    use cuno_toolchain::select::Selected;

    use crate::pipeline::tests::clang;
    use crate::pipeline::tests::{package, package_with};
    #[cfg(unix)]
    use crate::pipeline::tests::{read_only, with_shared_recipe};

    /// A recipe's build directory is measured in UTF-16 units and only on
    /// Windows: 150 units pass and 151 do not, whatever bytes they take in
    /// UTF-8, and a character outside the BMP counts twice.
    ///
    /// Mutation: count bytes or chars, check on every host, or move the
    /// limit; this test fails.
    #[test]
    fn a_recipe_build_directory_is_measured_as_windows_counts() {
        let dir = |text: String| PathBuf::from(format!("C:/{text}"));
        let too_deep = |path: &PathBuf, host| recipe_too_deep("mini", path, host).is_some();
        // "C:/" is 3 units.
        let ascii_151 = dir("a".repeat(148));
        assert!(!too_deep(&dir("a".repeat(147)), HostOs::Windows));
        assert!(too_deep(&ascii_151, HostOs::Windows));
        // 150 units, 444 bytes.
        assert!(!too_deep(&dir("\u{65e5}".repeat(147)), HostOs::Windows));
        // Outside the BMP: 74 characters are 148 units, 151 with "C:/".
        assert!(too_deep(&dir("\u{1f600}".repeat(74)), HostOs::Windows));
        assert!(!too_deep(
            &dir("\u{1f600}".repeat(73) + "a"),
            HostOs::Windows
        ));
        assert!(!too_deep(&ascii_151, HostOs::Linux));
        match recipe_too_deep("mini", &ascii_151, HostOs::Windows) {
            Some(BuildError::RecipeBuildTooDeep { name, dir, length }) => {
                assert_eq!((name.as_str(), dir, length), ("mini", ascii_151, 151));
            }
            other => panic!("{other:?}"),
        }
    }

    /// The progress line a recipe's steps give: `configure` when its
    /// configure starts, `build` when its build starts, Ninja's count and
    /// `install` from that step's lines (not the configure's). The recipe
    /// is removed from the line once built, or once its configure fails
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    ///
    /// Mutations:
    /// - name the configure `build`
    /// - read the configure's lines
    /// - keep a recipe whose configure failed
    /// - keep one built
    ///
    /// Each makes this test fail.
    #[test]
    fn a_recipe_s_steps_move_its_progress() {
        use crate::graph::{RecipeProgress, RecipeStage};
        let step = |name: &str, stage| Step {
            package: "app".to_owned(),
            kind: StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: Vec::new(),
                progress: Some(RecipeProgress {
                    name: name.to_owned(),
                    stage,
                }),
            },
            program: PathBuf::from("cmake"),
            args: Vec::new(),
            output: PathBuf::new(),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        };
        let ok = exec::Output {
            success: true,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        let failed = exec::Output {
            success: false,
            ..ok.clone()
        };
        let configure = step("sdl3", RecipeStage::Configure);
        let build = step("sdl3", RecipeStage::BuildAndInstall);
        let other = step("glfw", RecipeStage::Configure);
        let mut progress = cuno_core::progress::Progress::default();
        let last = |event: Event<'_>, progress: &mut cuno_core::progress::Progress| {
            recipe_stage(progress, &event);
            progress.line(200)
        };
        let line = |s: &str| Some(s.to_owned());
        assert_eq!(
            last(Event::Started(&configure), &mut progress),
            line("    Building sdl3 [configure]")
        );
        // A configure's own lines are not Ninja's.
        assert_eq!(
            last(Event::Line(&configure, b"[1/2] x\n"), &mut progress),
            line("    Building sdl3 [configure]")
        );
        assert_eq!(
            last(Event::Finished(&configure, &ok), &mut progress),
            line("    Building sdl3 [configure]")
        );
        assert_eq!(
            last(Event::Started(&build), &mut progress),
            line("    Building sdl3 [build]")
        );
        assert_eq!(
            last(Event::Line(&build, b"[120/340] y\n"), &mut progress),
            line("    Building sdl3 [build 120/340]")
        );
        assert_eq!(
            last(Event::Started(&other), &mut progress),
            line("    Building sdl3 [build 120/340], glfw [configure]")
        );
        assert_eq!(
            last(Event::Finished(&other, &failed), &mut progress),
            line("    Building sdl3 [build 120/340]")
        );
        assert_eq!(
            last(
                Event::Line(&build, b"-- Install configuration: x\n"),
                &mut progress
            ),
            line("    Building sdl3 [install]")
        );
        assert_eq!(last(Event::Finished(&build, &ok), &mut progress), None);
    }

    /// A recipe's build in the cuno home whose claim cannot be written is
    /// reported as the cuno home's error, naming the file that could not be written
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    ///
    /// Mutation: give the claim its own error again, or name the build's
    /// directory instead of the file; this test fails.
    #[test]
    fn a_claim_that_cannot_be_written_names_its_file_in_the_cuno_home() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("x");
        // A directory occupies the path the claim is first written to.
        let written = home.path().join(format!("x.id.tmp-{}", std::process::id()));
        std::fs::create_dir(&written).unwrap();
        let refused = claim_recipe_home(&dir, "key").unwrap_err();
        let BuildError::HomeUnwritable(e) = &refused else {
            panic!("{refused:?}");
        };
        assert_eq!(e.path, written);
        assert!(
            refused.to_string().contains("in the cuno home: "),
            "{refused}"
        );
    }

    /// For a Linux target, the `*.so` and `*.so.*` a recipe installed in
    /// `install/lib` are put beside the executables, a link as the file it
    /// leads to and each with its original's time, and nothing else is
    /// (`docs/en/specs/build.md`, "Output"); for a Windows target, the
    /// DLLs of `install/bin`.
    ///
    /// Mutation: read `install/bin` on Linux, take only `*.so` (or every
    /// file), or keep the copy's own time; this test fails.
    #[cfg(unix)]
    #[test]
    fn a_linux_recipe_s_shared_libraries_are_put_beside_the_executables() {
        let (root, manifest) = package();
        let mut app = ResolvedPackage::new(root.path(), manifest);
        let (recipes, mini) = package_with("[lib]\nkind = \"shared\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja"),
        }));
        let install = mini.recipe().unwrap().install_dir();
        std::fs::create_dir_all(install.join("lib")).unwrap();
        std::fs::create_dir_all(install.join("bin")).unwrap();
        std::fs::write(install.join("lib/libmini.so.1.2"), "so").unwrap();
        std::os::unix::fs::symlink("libmini.so.1.2", install.join("lib/libmini.so.1")).unwrap();
        std::os::unix::fs::symlink("libmini.so.1", install.join("lib/libmini.so")).unwrap();
        std::fs::write(install.join("lib/libmini.a"), "a").unwrap();
        std::fs::write(install.join("bin/libother.so"), "elsewhere").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(install.join("lib/libmini.so.1.2"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        app.dependencies.push(std::sync::Arc::new(mini));
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            Profile::DEV,
            root.path(),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
        );
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let mut placed: Vec<String> = std::fs::read_dir(layout.profile_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        placed.sort();
        assert_eq!(placed, ["libmini.so", "libmini.so.1", "libmini.so.1.2"]);
        for name in &placed {
            let path = layout.profile_dir().join(name);
            assert!(!path.is_symlink(), "{name} is a link");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "so");
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            assert_eq!(modified, old, "{name}");
        }
    }

    /// A recipe's read-only `.so` is placed, its copy read-only too and
    /// with the original's time, and a second build leaves it alone.
    ///
    /// Mutation: set the copy's time through a handle opened for writing;
    /// this test fails.
    #[cfg(unix)]
    #[test]
    fn a_read_only_recipe_library_is_placed() {
        let (_dirs, app, install, layout) = with_shared_recipe();
        let old = read_only(&install.join("lib/libmini.so"), "so", 1_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let to = layout.beside_executables("libmini.so");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "so");
        let placed = std::fs::metadata(&to).unwrap();
        assert!(placed.permissions().readonly());
        assert_eq!(placed.modified().unwrap(), old);
        place_recipe_shared_libraries(&app, &layout).unwrap();
    }

    /// A recipe's `.so` that changed is copied again over its read-only
    /// copy from an earlier build.
    ///
    /// Mutation: copy over the old copy without removing it first; this
    /// test fails.
    #[cfg(unix)]
    #[test]
    fn a_read_only_copy_is_replaced_when_its_library_changes() {
        let (_dirs, app, install, layout) = with_shared_recipe();
        let from = install.join("lib/libmini.so");
        read_only(&from, "so", 1_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let new = read_only(&from, "so, rebuilt", 2_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let to = layout.beside_executables("libmini.so");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "so, rebuilt");
        assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), new);
    }

    /// Holding a package's recipes claims the home its build plans, with the
    /// package's own sanitizers in its key. Holding one for another key
    /// would leave the planned home unheld while two cunos build it.
    ///
    /// Mutation: hold with no sanitizers, or with another package's; this
    /// test fails.
    #[test]
    fn a_recipe_is_held_where_its_sanitized_build_is() {
        let (recipes, mini) = package_with("[lib]\nkind = \"static\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        let recipe = RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("cmake"),
            ninja: PathBuf::from("ninja"),
        };
        mini.kind = PackageKind::Recipe(Box::new(recipe.clone()));
        let mini = std::sync::Arc::new(mini);
        let (root, manifest) = package_with(
            "[profile.dev]\nsanitize = [\"address\", \"undefined\"]\n",
            &[],
        );
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(mini.clone());
        let env = Env::from_pairs([], NameCase::Insensitive);
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected: clang(Version::find_in("22.1.8").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let target = Target::native(HostOs::current()).unwrap();
        let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
        let held = hold_recipe_homes(&[&app], &tool, Profile::DEV, target, &mut shell).unwrap();
        let both = [
            cuno_toolchain::flags::Sanitizer::Address,
            cuno_toolchain::flags::Sanitizer::Undefined,
        ]
        .into_iter()
        .collect::<cuno_toolchain::flags::Sanitizers>();
        let (planned, key) = recipe_home(&tool, Profile::DEV, target, &mini, &recipe, both);
        assert!(
            key.contains(
                "arg -DCUNO_SANITIZE_COMPILE=-fsanitize=address,undefined;-fno-sanitize-recover=undefined\n"
            ),
            "{key}"
        );
        let mut id = planned.into_os_string();
        id.push(".id");
        assert_eq!(std::fs::read_to_string(id).unwrap(), key);
        drop(held);
    }

    /// A recipe two members of a workspace use is held once for a build of
    /// both: held twice, the second hold would wait on the first forever
    /// (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutation: hold every package's recipes without dropping repeats;
    /// this test fails when its timeout cuts the hold short.
    #[test]
    fn a_recipe_two_members_share_is_held_once() {
        let (recipes, mini) = package_with("[lib]\nkind = \"static\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("cmake"),
            ninja: PathBuf::from("ninja"),
        }));
        let mini = std::sync::Arc::new(mini);
        let member = || {
            let (root, manifest) = package();
            let mut member = ResolvedPackage::new(root.path(), manifest);
            member.dependencies.push(mini.clone());
            (root, member)
        };
        let ((a, game), (b, editor)) = (member(), member());
        let (done, waited) = std::sync::mpsc::channel();
        // On a thread of its own, left behind if it never ends, so a hang
        // fails this test instead of stopping the run.
        std::thread::spawn(move || {
            let _dirs = (a, b, recipes);
            let env = Env::from_pairs([], NameCase::Insensitive);
            let tool = Toolchain {
                sanitizer_runtime: None,
                selected: clang(Version::find_in("22.1.8").unwrap()),
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, None),
                include: Vec::new(),
                bundled_include: None,
                identity: vec![OsString::from("22.1.8")],
            };
            let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
            let held = hold_recipe_homes(
                &[&game, &editor],
                &tool,
                Profile::DEV,
                Target::native(HostOs::current()).unwrap(),
                &mut shell,
            )
            .unwrap();
            done.send(held.len()).unwrap();
        });
        let held = waited
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("holding the shared recipe did not finish");
        assert_eq!(held, 1);
    }

    /// An include file with other text at its path, left by a crash or
    /// written by hand, is replaced before CMake reads it, and nothing of
    /// cuno's own is left beside it; a path that cannot be written is
    /// reported as cuno home being unwritable, naming the path.
    ///
    /// Mutations, each failing this test:
    /// - keep any file found at the path
    /// - drop the write's error
    #[test]
    fn an_include_file_with_other_text_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("builds").join(sanitize_include_name());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "# other text\n").unwrap();
        write_sanitize_include(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SANITIZE_INCLUDE);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        // A directory where the file goes cannot be replaced by it.
        let blocked = dir.path().join("blocked").join(sanitize_include_name());
        std::fs::create_dir_all(&blocked).unwrap();
        match write_sanitize_include(&blocked) {
            Err(BuildError::HomeUnwritable(e)) => {
                assert!(e.to_string().contains(&sanitize_include_name()), "{e}")
            }
            other => panic!("{other:?}"),
        }
    }

    /// The configure step runs exactly the arguments the build's key holds,
    /// in order, with the real home where the key has its stand-in, and the
    /// file they have CMake read is named by its text's hash and holds that
    /// text (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutations, each failing this test:
    /// - push an argument in `plan_recipe` after `configure_args`
    /// - leave the argument lines out of the key
    /// - plan the configure with the key's stand-in home
    /// - name another include file than the one written, or one whose name
    ///   does not hold the text's hash
    /// - write another text than `SANITIZE_INCLUDE` into it
    #[test]
    fn the_configure_step_runs_what_the_key_holds() {
        let dir = tempfile::tempdir().unwrap();
        let toml = "[package]\nname = \"mini\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"shared\"\n";
        let manifest =
            cuno_manifest::parse_manifest(toml, &dir.path().join("Cuno.toml"), dir.path())
                .unwrap()
                .value;
        let package = ResolvedPackage::new(dir.path(), manifest);
        let recipe = RecipeBuild {
            source: PathBuf::from("H/sources/url/0123/mini-1.0.0"),
            editable: false,
            dir: PathBuf::from("T/recipes/mini"),
            builds: dir.path().join("builds"),
            options: [("A".to_owned(), "1".to_owned())].into_iter().collect(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja"),
        };
        let env = Env::from_pairs([], NameCase::Insensitive);
        let runtimes = cuno_toolchain::flags::SharedSanitizerRuntime {
            dir: PathBuf::from("/llvm/lib/clang/22/lib/linux"),
            address: true,
            thread: true,
        };
        let tool = Toolchain {
            sanitizer_runtime: Some(&runtimes),
            selected: clang(Version::find_in("22.1.8").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let linux = Target::native(HostOs::Linux).unwrap();
        let sanitize = Sanitizers::parse(["address", "undefined"]).unwrap();
        let mut graph = Graph::default();
        let mut built = Vec::new();
        plan_recipe(
            &tool,
            Profile::DEV,
            HostOs::Linux,
            linux,
            &package,
            &recipe,
            sanitize,
            &mut graph,
            &mut built,
        )
        .unwrap();
        let (home, key) = recipe_home(&tool, Profile::DEV, linux, &package, &recipe, sanitize);
        let configure = &graph.steps[0].args;
        assert!(configure.contains(&home.join("build").into_os_string()));
        let home = home.to_string_lossy().into_owned();
        let ran: Vec<String> = graph.steps[0]
            .args
            .iter()
            .map(|arg| arg.to_string_lossy().replace(&home, KEY_HOME))
            .collect();
        let held: Vec<&str> = key.lines().filter_map(|l| l.strip_prefix("arg ")).collect();
        assert_eq!(ran, held);
        let include = recipe.builds.join(sanitize_include_name());
        let named = format!("-DCMAKE_PROJECT_INCLUDE={}", include.display());
        assert!(ran.contains(&named), "{ran:?}");
        assert_eq!(std::fs::read_to_string(&include).unwrap(), SANITIZE_INCLUDE);
        // The file's name holds its text's hash, so the text is in the key.
        let hash = format!("{:016x}", crate::state::fnv(SANITIZE_INCLUDE.as_bytes()));
        assert!(include.to_string_lossy().contains(&hash));
    }

    /// A recipe's CMake build takes every job slot and is told how many
    /// (`--parallel`); its configure, like every other step, takes one
    /// (`docs/en/specs/build.md`, "Parallelism and priority").
    ///
    /// Mutation: leave the build step's `whole_machine` unset, or set it on
    /// the configure too; this test fails.
    #[test]
    fn a_recipe_s_build_takes_every_job_slot() {
        let dir = tempfile::tempdir().unwrap();
        let toml = "[package]\nname = \"mini\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"static\"\n";
        let manifest =
            cuno_manifest::parse_manifest(toml, &dir.path().join("Cuno.toml"), dir.path())
                .unwrap()
                .value;
        let package = ResolvedPackage::new(dir.path(), manifest);
        let recipe = RecipeBuild {
            source: PathBuf::from("H/sources/url/0123/mini-1.0.0"),
            editable: false,
            dir: PathBuf::from("T/recipes/mini"),
            builds: PathBuf::from("H/builds"),
            options: std::collections::BTreeMap::new(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        };
        let env = Env::from_pairs([], NameCase::Insensitive);
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected: clang(Version::find_in("22.1.8").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let mut graph = Graph::default();
        let mut built = Vec::new();
        plan_recipe(
            &tool,
            Profile::DEV,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
            &package,
            &recipe,
            Sanitizers::default(),
            &mut graph,
            &mut built,
        )
        .unwrap();
        let whole: Vec<(bool, bool)> = (graph.steps.iter())
            .map(|s| {
                (
                    s.args.first().is_some_and(|a| a == "--build"),
                    s.whole_machine.is_some(),
                )
            })
            .collect();
        assert!(whole.contains(&(true, true)), "{whole:?}");
        assert!(whole.iter().all(|&(build, all)| build == all), "{whole:?}");
        let build = graph
            .steps
            .iter()
            .find(|s| s.whole_machine.is_some())
            .unwrap();
        assert_eq!(
            build.whole_machine.as_deref(),
            Some(std::ffi::OsStr::new("--parallel"))
        );
    }

    /// Every input of a recipe's build changes the directory it is kept in,
    /// one at a time: its options, links, version and kind, its source, the
    /// compiler's kind, path, version and environment, the runtime (on
    /// Windows and, as link flags alone, on Linux), macOS's SDK, and CMake
    /// and Ninja; the same inputs give the same directory, and the whole key
    /// is what its `.id` checks (`dependencies.md`, "Building").
    ///
    /// Mutations, each failing this test:
    /// - leave any of these lines out of the key (`kind`, `version`
    ///   included, which the directory's name also holds)
    /// - leave the linker-flag or `CMAKE_OSX_` arguments out of it
    /// - name the shared sanitizer runtime for a set that does not link it
    #[test]
    fn a_recipe_s_key_holds_every_input_of_its_build() {
        let dir = tempfile::tempdir().unwrap();
        let versioned = |version: &str, extra: &str| {
            let toml = format!(
                "[package]\nname = \"mini\"\nversion = \"{version}\"\n\n[lib]\nkind = \"shared\"\n{extra}"
            );
            cuno_manifest::parse_manifest(&toml, &dir.path().join("Cuno.toml"), dir.path())
                .unwrap()
                .value
        };
        let manifest = |extra: &str| versioned("1.0.0", extra);
        let recipe = RecipeBuild {
            source: PathBuf::from("H/sources/url/0123/mini-1.0.0"),
            editable: false,
            dir: PathBuf::from("T/recipes/mini"),
            builds: PathBuf::from("H/builds"),
            options: [("A".to_owned(), "1".to_owned())].into_iter().collect(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        };
        let env = Env::from_pairs([], NameCase::Insensitive);
        let toolchain = |selected: &'static Selected, identity: &str| Toolchain {
            sanitizer_runtime: None,
            selected,
            env: Box::leak(Box::new(env.clone())),
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from(identity)],
        };
        let base = clang(Version::find_in("22.1.8").unwrap());
        let key = |tool: &Toolchain<'_>, manifest: Manifest, recipe: &RecipeBuild| {
            let package = ResolvedPackage::new(dir.path(), manifest);
            recipe_home(
                tool,
                Profile::DEV,
                Target::native(HostOs::Windows).unwrap(),
                &package,
                recipe,
                Sanitizers::default(),
            )
        };
        let (home, text) = key(&toolchain(base, "INCLUDE=a"), manifest(""), &recipe);
        // The root's sanitizers give another build key; without any, no
        // argument names them.
        assert!(!text.contains("sanitize"), "{text}");
        let package = ResolvedPackage::new(dir.path(), manifest(""));
        let (sanitized, sanitized_text) = recipe_home(
            &toolchain(base, "INCLUDE=a"),
            Profile::DEV,
            Target::native(HostOs::Windows).unwrap(),
            &package,
            &recipe,
            [cuno_toolchain::flags::Sanitizer::Address]
                .into_iter()
                .collect::<cuno_toolchain::flags::Sanitizers>(),
        );
        assert_ne!(sanitized, home);
        assert!(
            sanitized_text.contains("arg -DCUNO_SANITIZE_COMPILE="),
            "{sanitized_text}"
        );
        // The shared runtime's directory is in the link's arguments, and
        // only when the set links it: here AddressSanitizer's is shared and
        // ThreadSanitizer's is not.
        let runtimes = cuno_toolchain::flags::SharedSanitizerRuntime {
            dir: PathBuf::from("/llvm/lib/clang/22/lib/linux"),
            address: true,
            thread: false,
        };
        let shared_tool = Toolchain {
            sanitizer_runtime: Some(&runtimes),
            ..toolchain(base, "INCLUDE=a")
        };
        let runtime_line = |set: &str| {
            recipe_home(
                &shared_tool,
                Profile::DEV,
                Target::native(HostOs::Linux).unwrap(),
                &package,
                &recipe,
                cuno_toolchain::flags::Sanitizers::parse([set]).unwrap(),
            )
            .1
            .contains("/llvm/lib/clang/22/lib/linux")
        };
        assert!(runtime_line("address"));
        assert!(!runtime_line("thread"));
        assert_eq!(
            key(&toolchain(base, "INCLUDE=a"), manifest(""), &recipe).0,
            home
        );
        assert!(home.starts_with("H/builds"), "{}", home.display());
        assert!(
            home.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("mini-1.0.0-")
        );
        assert!(text.contains("INCLUDE=a"), "{text}");
        let other_compiler = |kind: CompilerKind, exe: &str, version: &str| -> &'static Selected {
            Box::leak(Box::new(Selected {
                kind,
                executable: PathBuf::from(exe),
                version: Version::find_in(version).unwrap(),
                msvc: None,
                source: cuno_toolchain::select::Source::CommandLine,
            }))
        };
        let with = |change: &dyn Fn(&mut RecipeBuild)| {
            let mut changed = recipe.clone();
            change(&mut changed);
            changed
        };
        let changes: Vec<(&str, PathBuf)> = vec![
            (
                "an option",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| {
                        r.options
                            .insert("A".to_owned(), "2".to_owned())
                            .map_or((), |_| ())
                    }),
                )
                .0,
            ),
            (
                "a feature that sets nothing",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.features.push("quiet".to_owned())),
                )
                .0,
            ),
            (
                "links",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.links.push("more".to_owned())),
                )
                .0,
            ),
            (
                "the source",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.source = PathBuf::from("H/sources/url/4567/mini-1.0.0")),
                )
                .0,
            ),
            (
                "CMake",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.cmake = PathBuf::from("H/tools/cmake-4.6.0/cmake.exe")),
                )
                .0,
            ),
            (
                "Ninja",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.ninja = PathBuf::from("H/tools/ninja-1.14.0/ninja.exe")),
                )
                .0,
            ),
            (
                "the compiler's environment",
                key(&toolchain(base, "INCLUDE=b"), manifest(""), &recipe).0,
            ),
            (
                "the compiler's version",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::Clang, "clang.exe", "22.1.9"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the compiler's path",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::Clang, "C:/other/clang.exe", "22.1.8"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the compiler",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::ClangCl, "clang.exe", "22.1.8"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the runtime",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest("\n[build]\nruntime = \"static\"\n"),
                    &recipe,
                )
                .0,
            ),
            (
                "the version",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    versioned("1.0.1", ""),
                    &recipe,
                )
                .0,
            ),
        ];
        for (what, changed) in changes {
            assert_ne!(changed, home, "{what} is not in the key");
        }
        // Compared by the key's text, where the directory's name holds the
        // input too: the version, and the library's kind.
        let text_of = |tool: &Toolchain<'_>, target: Target, manifest: Manifest| {
            let package = ResolvedPackage::new(dir.path(), manifest);
            recipe_home(
                tool,
                Profile::DEV,
                target,
                &package,
                &recipe,
                Sanitizers::default(),
            )
            .1
        };
        let windows = Target::native(HostOs::Windows).unwrap();
        let tool = toolchain(base, "INCLUDE=a");
        assert_ne!(text_of(&tool, windows, versioned("1.0.1", "")), text);
        let static_lib = cuno_manifest::parse_manifest(
            "[package]\nname = \"mini\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"static\"\n",
            &dir.path().join("Cuno.toml"),
            dir.path(),
        )
        .unwrap()
        .value;
        assert_ne!(text_of(&tool, windows, static_lib), text);
        // On Linux the runtime reaches CMake as link flags alone.
        let gcc = toolchain(
            other_compiler(CompilerKind::Gcc, "/usr/bin/gcc", "15.1.0"),
            "INCLUDE=a",
        );
        let linux = Target::native(HostOs::Linux).unwrap();
        assert_ne!(
            text_of(&gcc, linux, manifest("\n[build]\nruntime = \"static\"\n")),
            text_of(&gcc, linux, manifest(""))
        );
        // On macOS, the SDK reaches CMake as `CMAKE_OSX_SYSROOT`.
        let macos = Target::native(HostOs::Macos).unwrap();
        let apple = other_compiler(CompilerKind::AppleClang, "/usr/bin/clang", "17.0.0");
        let with_sdk = |sdk: &str| {
            let env = Box::leak(Box::new(Env::from_pairs(
                [(OsString::from("SDKROOT"), OsString::from(sdk))],
                NameCase::Sensitive,
            )));
            Toolchain {
                env,
                rule_env: crate::toolchain::RuleEnv::new(env, None),
                ..toolchain(apple, "INCLUDE=a")
            }
        };
        assert_ne!(
            text_of(&with_sdk("/sdk/a"), macos, manifest("")),
            text_of(&with_sdk("/sdk/b"), macos, manifest(""))
        );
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
