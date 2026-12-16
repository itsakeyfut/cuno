//! `cuno test`'s coverage: the tools refused or found before the build, the
//! earlier run's counts removed, the tests run so that they count, and the
//! counts read, kept to the tested packages' `src/`, written as LCOV and
//! summed up (`docs/en/specs/testing.md`, "Coverage").

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cuno_core::paths::Place;
use cuno_core::{Env, HostOs, Shell};
use cuno_manifest::{Profile, ResolvedPackage};
use cuno_toolchain::Target;
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::coverage::{CoverageTools, coverage_tools};
use cuno_toolchain::select::Selected;

use crate::build::{CommandError, write_whole};

/// Where the counts are kept, below the profile's directory.
const COVERAGE_DIR: &str = "coverage";

/// The coverage of one `cuno test` run.
pub(crate) struct Coverage {
    /// The tools that read the counts.
    tools: CoverageTools,
    /// `<profile dir>/coverage`.
    dir: PathBuf,
    /// Each package counted: its `src/`, and the test build's directory
    /// of it, where GCC's counts are kept beside the objects.
    packages: Vec<(Place, PathBuf)>,
    /// The project's root, which the report's paths are relative to, and
    /// where the steps ran.
    root: PathBuf,
    /// How the file system compares names.
    case: cuno_core::NameCase,
    /// MSVC's collecting session, once started.
    session: Option<String>,
}

/// The coverage `packages` ask for in `profile`, or `None` when none does:
/// its tools found, and what cannot work refused, before anything is
/// built. `root` is the project's, or the workspace's.
// Each argument answers its own question; a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    packages: &[&ResolvedPackage],
    profile: Profile,
    selected: &Selected,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    root: &Path,
    env: &Env,
) -> Result<Option<Coverage>, CommandError> {
    let counted: Vec<&&ResolvedPackage> = packages
        .iter()
        .filter(|p| p.manifest.profile_settings(profile).coverage)
        .collect();
    if counted.is_empty() {
        return Ok(None);
    }
    if selected.kind == CompilerKind::Msvc
        && counted
            .iter()
            .any(|p| !p.manifest.profile_settings(profile).debug_info)
    {
        return Err(CommandError::CoverageNeedsDebugInfo {
            profile: profile.as_str().to_owned(),
        });
    }
    let xcrun = |name: &str| -> Option<PathBuf> {
        let output = cuno_core::program::command(
            Path::new("xcrun"),
            &["--find".into(), name.into()],
            env,
            root,
        )
        .output()
        .ok()
        .filter(|o| o.status.success())?;
        let found = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        found.is_absolute().then_some(found)
    };
    // A link, such as a distribution's `/usr/bin/clang`, is looked beside
    // where it leads too.
    let real = std::fs::canonicalize(&selected.executable).ok();
    let tools = coverage_tools(
        selected.kind,
        &selected.executable,
        real.as_deref(),
        &|p| p.is_file(),
        &xcrun,
    )
    .map_err(|missing| CommandError::CoverageToolMissing {
        missing,
        profile: profile.as_str().to_owned(),
    })?;
    let layout = |package: &ResolvedPackage| {
        cuno_build::layout::Layout::new(target_dir, profile, package.root(), host, target)
    };
    let dir = layout(counted[0]).profile_dir().join(COVERAGE_DIR);
    if matches!(tools, CoverageTools::Llvm { .. }) && dir.to_string_lossy().contains('%') {
        return Err(CommandError::CoveragePercentInPath { dir });
    }
    let case = host.name_case();
    Ok(Some(Coverage {
        tools,
        dir,
        packages: counted
            .iter()
            .map(|p| {
                (
                    Place::of(&p.root().join(cuno_build::sources::SRC_DIR), case),
                    layout(p)
                        .for_tests()
                        .test_dir()
                        .join(&p.manifest.package.name),
                )
            })
            .collect(),
        root: root.to_owned(),
        case,
        session: None,
    }))
}

impl Coverage {
    /// Removes the earlier run's counts and report, so neither is taken
    /// for this run's: what cannot be removed is left to the run's own
    /// writes to fail on.
    pub(crate) fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        if matches!(self.tools, CoverageTools::Gcov { .. }) {
            for (_, dir) in &self.packages {
                for gcda in files_named(dir, "gcda") {
                    let _ = std::fs::remove_file(gcda);
                }
            }
        }
    }

    /// The environment the tests run with: LLVM's counts written to a file
    /// per process in the coverage directory, and GCC's left beside the
    /// objects, where the user's `GCOV_PREFIX` would move them.
    pub(crate) fn env(&self, env: &Env) -> Env {
        match &self.tools {
            CoverageTools::Llvm { .. } => {
                let file = self.dir.join("raw").join("%p-%m.profraw");
                env.with("LLVM_PROFILE_FILE", file.into_os_string())
            }
            CoverageTools::Gcov { .. } => env.without(&["GCOV_PREFIX", "GCOV_PREFIX_STRIP"]),
            CoverageTools::Microsoft { .. } => env.clone(),
        }
    }

    /// Starts MSVC's collecting session, which the instrumented copies
    /// report to; the other compilers' executables count by themselves.
    pub(crate) fn start(&mut self, env: &Env, shell: &mut Shell) {
        let CoverageTools::Microsoft { console } = &self.tools else {
            return;
        };
        let _ = std::fs::create_dir_all(&self.dir);
        let session = format!("cuno-{}", std::process::id());
        let args: Vec<OsString> = vec![
            "collect".into(),
            "--server-mode".into(),
            "--background".into(),
            "--session-id".into(),
            session.as_str().into(),
            "--output-format".into(),
            "cobertura".into(),
            "--output".into(),
            self.cobertura().into(),
            "--nologo".into(),
        ];
        // The collector keeps running in the background, holding whatever
        // streams it was given open: waited for by its exit alone, with
        // none, or cuno would wait for the collector to end.
        let started = cuno_core::program::command(console, &args, env, &self.root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match started {
            Ok(status) if status.success() => self.session = Some(session),
            Ok(status) => shell.warning(format!(
                "cannot start collecting coverage: {} ended with {status}",
                console.display()
            )),
            Err(e) => shell.warning(format!(
                "cannot start collecting coverage: {}: {e}",
                console.display()
            )),
        }
    }

    /// The executable to run for `exe`: itself, or for MSVC a copy of it
    /// the counting is put into, in the coverage directory. A copy that
    /// cannot be made is warned about, and `exe` runs uncounted.
    pub(crate) fn executable(
        &self,
        exe: PathBuf,
        package: &str,
        env: &Env,
        shell: &mut Shell,
    ) -> PathBuf {
        let (CoverageTools::Microsoft { console }, Some(session)) = (&self.tools, &self.session)
        else {
            return exe;
        };
        let Some(name) = exe.file_name() else {
            return exe;
        };
        let copy = self.dir.join("bin").join(package).join(name);
        let _ = std::fs::create_dir_all(copy.parent().unwrap_or(&self.dir));
        let args: Vec<OsString> = vec![
            "instrument".into(),
            exe.as_os_str().into(),
            "--session-id".into(),
            session.as_str().into(),
            "--output".into(),
            copy.as_os_str().into(),
            "--nologo".into(),
        ];
        // The tool can fail and still exit 0: the copy says whether it
        // worked (testing.md, "Coverage").
        let _ = std::fs::remove_file(&copy);
        match run(console, &args, env, &self.root) {
            Ok(_) if copy.is_file() => copy,
            Ok(output) | Err(output) => {
                shell.warning(format!(
                    "cannot count the lines {} runs; it runs uncounted: {}",
                    exe.display(),
                    output.trim()
                ));
                exe
            }
        }
    }

    /// Reads what the run counted, keeps the tested packages' `src/`,
    /// writes `lcov.info` and prints the summary; a count that cannot be
    /// read or a file that cannot be written is warned about, and leaves
    /// the exit code to the tests (`testing.md`, "Coverage").
    /// `executables` are the test executables as built.
    pub(crate) fn finish(
        &mut self,
        executables: &[PathBuf],
        env: &Env,
        cwd: &Path,
        shell: &mut Shell,
    ) {
        let read = match self.read(executables, env) {
            Ok(read) => read,
            Err(reason) => {
                shell.warning(format!("cannot read the coverage counts: {reason}"));
                return;
            }
        };
        let root = Place::of(&self.root, self.case);
        let named = read.named(&|raw: &str| {
            let place = Place::of(Path::new(raw), self.case);
            self.packages
                .iter()
                .any(|(src, _)| place.within(src))
                .then(|| place.relative(&root))
                .flatten()
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        });
        let quiet = shell.verbosity() == cuno_core::Verbosity::Quiet;
        let lcov = self.dir.join("lcov.info");
        let written =
            std::fs::create_dir_all(&self.dir).and_then(|()| write_whole(&lcov, &named.lcov()));
        shell.detail("");
        for line in named.summary(quiet) {
            shell.detail(line);
        }
        if written.is_ok() {
            shell.detail(format!(
                "wrote {}",
                cuno_core::program::shown(&lcov, cwd).display()
            ));
        }
        if let Err(e) = written {
            shell.warning(format!("cannot write {}: {e}", lcov.display()));
        }
    }

    /// The counts, by each source's path as the tool wrote it.
    fn read(
        &mut self,
        executables: &[PathBuf],
        env: &Env,
    ) -> Result<cuno_test::coverage::Lines, String> {
        match &self.tools {
            CoverageTools::Llvm { profdata, cov } => {
                let raw = files_named(&self.dir.join("raw"), "profraw");
                if raw.is_empty() || executables.is_empty() {
                    return Ok(Default::default());
                }
                let list = self.dir.join("profraw.list");
                let listed: String = raw.iter().map(|p| format!("{}\n", p.display())).collect();
                std::fs::write(&list, listed).map_err(|e| e.to_string())?;
                let merged = self.dir.join("merged.profdata");
                let args: Vec<OsString> = vec![
                    "merge".into(),
                    "-sparse".into(),
                    "-f".into(),
                    list.into(),
                    "-o".into(),
                    merged.as_os_str().into(),
                ];
                run(profdata, &args, env, &self.root)?;
                let mut args: Vec<OsString> = vec![
                    "export".into(),
                    "-format=lcov".into(),
                    format!("-instr-profile={}", merged.display()).into(),
                    executables[0].as_os_str().into(),
                ];
                for exe in &executables[1..] {
                    args.extend(["-object".into(), exe.as_os_str().into()]);
                }
                Ok(cuno_test::coverage::read_lcov(&run(
                    cov, &args, env, &self.root,
                )?))
            }
            CoverageTools::Gcov { gcov } => {
                let mut out = cuno_test::coverage::Lines::default();
                for (_, dir) in &self.packages {
                    let gcda = files_named(dir, "gcda");
                    if gcda.is_empty() {
                        continue;
                    }
                    let mut args: Vec<OsString> = vec!["--json-format".into(), "--stdout".into()];
                    args.extend(gcda.into_iter().map(OsString::from));
                    // Where the compiles ran, as their sources' paths are.
                    let text = run(gcov, &args, env, &self.root)?;
                    out.add(cuno_test::coverage::read_gcov_json(&text)?);
                }
                Ok(out)
            }
            CoverageTools::Microsoft { console } => {
                let Some(session) = self.session.take() else {
                    return Ok(Default::default());
                };
                let args: Vec<OsString> =
                    vec!["shutdown".into(), session.into(), "--nologo".into()];
                run(console, &args, env, &self.root)?;
                let text = std::fs::read_to_string(self.cobertura())
                    .map_err(|e| format!("{}: {e}", self.cobertura().display()))?;
                cuno_test::coverage::read_cobertura(&text)
            }
        }
    }

    /// The file MSVC's collector writes.
    fn cobertura(&self) -> PathBuf {
        self.dir.join("msvc.cobertura.xml")
    }
}

/// Runs `tool` and returns its standard output, or why it failed.
fn run(tool: &Path, args: &[OsString], env: &Env, cwd: &Path) -> Result<String, String> {
    let output = cuno_core::program::command(tool, args, env, cwd)
        .output()
        .map_err(|e| format!("{}: {e}", tool.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "{} failed: {}",
            tool.display(),
            stderr.lines().next().unwrap_or(stdout.trim())
        ))
    }
}

/// The files under `dir`, at any depth, whose extension is `extension`.
fn files_named(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => dirs.push(path),
                Ok(_) if path.extension().is_some_and(|e| e == extension) => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}
