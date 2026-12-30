//! What each step read and ran with when it last succeeded, and whether it
//! must run again (`docs/en/specs/build.md`, "Deciding what changed").
//!
//! A step's record is a file beside its output, `<output>.cuno-state`:
//!
//! ```text
//! cuno-state <cuno version>
//! command <hash of what identifies the command>
//! <modified ns> <size> <content hash> <input path>
//! present <path of a same-named file the search could also find>
//! no-output
//! end <number of inputs>
//! ```
//!
//! `no-output` says no output was saved for the step: it printed nothing,
//! or what it printed could not be saved. A check that finds it up to date
//! then has nothing to open. A record without the line is read as one with
//! saved output, so a record written before the line existed still has its
//! output shown.
//!
//! The format is cuno's own. A record another cuno wrote, or one that
//! cannot be read, counts as none.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cuno_core::NameCase;
use cuno_core::paths::Place;
use xxhash_rust::xxh3::{Xxh3DefaultBuilder, xxh3_64};

use crate::graph::{Step, StepKind};

mod memory;

/// How long before a step's start an input's modification time still
/// counts as during the step, where that time may be earlier than when the
/// input was written: a whole-second time, which a coarse file system may
/// have cut down, or any time when the start was read from cuno's clock,
/// which ticks differently from the file system's (`docs/en/specs/build.md`,
/// "Deciding what changed").
const SETTLE: Duration = Duration::from_secs(2);

/// When a step started: on cuno's clock, which the outputs of the steps it
/// waited for are judged by, and on the file system's clock from the start
/// probe beside its output ([`start_probe`]), which its other inputs are
/// judged by, bounded by cuno's clock (`docs/en/specs/build.md`, "Deciding
/// what changed").
#[derive(Clone, Copy, Debug)]
pub struct Started {
    /// cuno's clock, read just before the step ran.
    pub process: SystemTime,
    /// The start probe's modification time, in nanoseconds since the epoch.
    pub probe: Option<u128>,
}

impl From<SystemTime> for Started {
    fn from(process: SystemTime) -> Started {
        Started {
            process,
            probe: None,
        }
    }
}

/// What an input of a record is to the step that read it.
#[derive(Clone, Copy)]
enum Read {
    /// A file the step read that no step of this build wrote.
    Input,
    /// An output of a step this one waited for, written before it started:
    /// judged by cuno's clock with no margin, since nobody's edit races it.
    Built,
}

/// Why a step was left unrecorded, and so runs again next time.
#[derive(Debug)]
pub enum NotRecorded {
    /// Inputs, or same-named files its search could find, dated later than
    /// when the step was recorded: dated in the future, so there is no way
    /// to tell whether they changed while the step ran
    /// (`docs/en/specs/build.md`, "Deciding what changed"). All of them are
    /// kept, so the error can name each one.
    DatedAhead(Vec<PathBuf>),
    /// Anything else: an input that changed while the step ran or since
    /// the build first saw it, one that cannot be read or written in the
    /// record, or a failed write.
    Other(io::Error),
}

impl From<io::Error> for NotRecorded {
    fn from(e: io::Error) -> NotRecorded {
        NotRecorded::Other(e)
    }
}

/// The first line of every record.
const HEADER: &str = concat!("cuno-state ", env!("CARGO_PKG_VERSION"));

/// An input as it was: when it was modified, its size and its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Stamp {
    modified: u128,
    size: u64,
    hash: u64,
}

/// A file read, where it leads and the names it is looked for by.
type Named = (Arc<Place>, Vec<PathBuf>);

/// A directory's names, folded as the host compares them, each with its
/// spelling in the directory and whether it is a link (a junction
/// included).
type Listing = HashMap<OsString, (OsString, bool)>;

/// The places looked in, by search and by the directories of the files read.
type LookedInBy = HashMap<(u64, Vec<PathId>), Arc<LookedIn>>;

/// The same-named files each file read could be found as, by search and
/// places looked in, then by the file's number.
type FoundBy = HashMap<(u64, usize), Vec<Option<Arc<[PathBuf]>>>>;

/// The places a compile looks in for a same-named file
/// ([`Records::looked_in`]).
struct LookedIn {
    /// Which set of places this is, unique in the build.
    id: usize,
    /// The directories the compile searches by name, as places.
    searched: Vec<Arc<Place>>,
    /// The directories looked in, as written.
    dirs: HashSet<PathBuf>,
}

/// When a file was modified and its size, as one stat saw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Meta {
    modified: u128,
    size: u64,
}

/// A path as this build knows it: one number for each path, so a check
/// looks a path up by that number rather than hashing and cloning it again
/// for each of the hundreds of steps that read it (#1017). Numbers are
/// given from 0 up and never reused, so tables by number are vectors
/// ([`slot`], [`put`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct PathId(u32);

/// Every path this build has numbered, and each one's directory.
///
/// Two spellings that `Path` compares as equal (`a/./b` and `a/b`, or `/`
/// and `\` on Windows) are one path with one number, as they were one key
/// when the tables were keyed by `PathBuf`: a file a step wrote under one
/// spelling must be judged as written by a step that reads it under the
/// other. A spelling seen before is found by its bytes, the cheap way;
/// a new one is put in `Path`'s own form, its components, to find the
/// path it spells. Hashed with XXH3, which reads long paths faster than the
/// standard library's hasher.
///
/// On a host that ignores case, a spelling the components do not match is
/// one path with a known one when the file system resolves both to the same
/// name. A compile reports the files it read in its own spelling: MSVC's
/// `/sourceDependencies` in lowercase and with long names
/// (`c:\users\runneradmin\...` for `C:\Users\RUNNER~1\...`), and clang as
/// the `#include` and `-I` were written. A rule's output is known by the
/// spelling cuno gave it. With two numbers for one file, the stamp
/// [`Records::produced`] takes after the rule runs never reaches the
/// compile's check, which trusts its old record by time and size (#1061).
/// The candidates are the known paths with the same file name, folded as
/// the host compares names, so that a short directory name still finds
/// the file; folding is never trusted alone, because `char::to_uppercase`
/// folds pairs NTFS keeps apart (`i` and `ı`, `σ` and `ς`), and a
/// directory may be case-sensitive on a host that is not.
struct Interner {
    /// How the host compares names: on a host that does not ignore case,
    /// spellings are never joined through the file system.
    case: NameCase,
    /// Each spelling seen, by its bytes.
    spelled: HashMap<Box<[u8]>, PathId, Xxh3DefaultBuilder>,
    /// Each path, by the bytes of its components joined.
    components: HashMap<Box<[u8]>, PathId, Xxh3DefaultBuilder>,
    /// The paths whose file name, folded as the host compares names, is
    /// these bytes: the candidates a new spelling may be.
    folded: HashMap<Box<[u8]>, Vec<PathId>, Xxh3DefaultBuilder>,
    /// Each candidate's name as the file system stores it, once asked;
    /// `None` when it could not be resolved.
    real: HashMap<PathId, Option<PathBuf>>,
    /// Each path as first spelled, by number.
    paths: Vec<Arc<Path>>,
    /// The number of each path's directory, by number; `None` for a path
    /// with no directory.
    parents: Vec<Option<PathId>>,
}

impl Interner {
    fn new(case: NameCase) -> Interner {
        Interner {
            case,
            spelled: HashMap::default(),
            components: HashMap::default(),
            folded: HashMap::default(),
            real: HashMap::new(),
            paths: Vec::new(),
            parents: Vec::new(),
        }
    }

    /// `path`'s number, given it the first time the path is seen in any
    /// spelling.
    fn id(&mut self, path: &Path) -> PathId {
        let bytes = path.as_os_str().as_encoded_bytes();
        if let Some(&id) = self.spelled.get(bytes) {
            return id;
        }
        let joined: PathBuf = path.components().collect();
        let folded = (path.file_name())
            .filter(|_| self.case == NameCase::Insensitive)
            .map(|name| self.case.fold(name));
        let folded = folded.as_ref().map(|name| name.as_encoded_bytes());
        let joined = joined.as_os_str().as_encoded_bytes();
        let id = match self.components.get(joined) {
            Some(&id) => id,
            None => match self.same_file_as(path, folded) {
                Some(id) => id,
                None => {
                    let parent = path
                        .parent()
                        .filter(|dir| !dir.as_os_str().is_empty())
                        .map(|dir| self.id(dir));
                    let id =
                        PathId(u32::try_from(self.paths.len()).expect("a build sees fewer paths"));
                    self.paths.push(Arc::from(path));
                    self.parents.push(parent);
                    self.components.insert(joined.into(), id);
                    if let Some(folded) = folded {
                        self.folded.entry(folded.into()).or_default().push(id);
                    }
                    id
                }
            },
        };
        self.spelled.insert(bytes.into(), id);
        id
    }

    /// The known path that `path`, whose file name folds to `folded`, is
    /// the same file as, asked of the file system: both resolved to the
    /// names it stores. `None` when no known path's name folds the same, or
    /// when either cannot be resolved (a file that is not there yet), which
    /// keeps the two apart as every spelling was before #1061.
    fn same_file_as(&mut self, path: &Path, folded: Option<&[u8]>) -> Option<PathId> {
        let candidates = self.folded.get(folded?)?.clone();
        let real = std::fs::canonicalize(path).ok()?;
        candidates.into_iter().find(|&id| {
            let known = Arc::clone(self.path(id));
            let other = self
                .real
                .entry(id)
                .or_insert_with(|| std::fs::canonicalize(&known).ok());
            other.as_ref() == Some(&real)
        })
    }

    /// The path numbered `id`, as first spelled.
    fn path(&self, id: PathId) -> &Arc<Path> {
        &self.paths[id.0 as usize]
    }

    /// The number of the directory of the path numbered `id`.
    fn parent(&self, id: PathId) -> Option<PathId> {
        self.parents[id.0 as usize]
    }
}

/// What is held for path `id` in a table by number, if anything.
fn slot<T: Copy>(table: &[Option<T>], id: PathId) -> Option<T> {
    table.get(id.0 as usize).copied().flatten()
}

/// What is held for path `id` in a table by number, by reference.
fn slot_ref<T>(table: &[Option<T>], id: PathId) -> Option<&T> {
    table.get(id.0 as usize).and_then(Option::as_ref)
}

/// Holds `value` for path `id` in a table by number.
fn put<T>(table: &mut Vec<Option<T>>, id: PathId, value: T) {
    let at = id.0 as usize;
    if table.len() <= at {
        table.resize_with(at + 1, || None);
    }
    table[at] = Some(value);
}

/// A step's record, its inputs named by path or by number.
#[derive(Clone)]
struct Record<P = PathBuf> {
    command: u64,
    inputs: Vec<(P, Stamp)>,
    /// The same-named files its search could also have found that were
    /// there when it was recorded: see [`Records::found_of`]. Places, not
    /// files: compared by [`Records::place_key`], which follows no link.
    present: BTreeSet<PathBuf>,
    /// Whether no output was saved for the step (the `no-output` line).
    no_output: bool,
}

/// What [`Records::check`] finds of a step that need not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpToDate {
    /// Whether output was saved for the step when it last ran, to be shown
    /// again ([`Records::saved_output`]). Without it, nothing is opened.
    pub printed: bool,
}

/// Why a step is not up to date: the first difference from its record that
/// [`Records::check`] meets, which is the reason it runs
/// (`docs/en/specs/build.md`, "Deciding what changed").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stale {
    /// It has no record that can be read: it never ran, ran and failed, or
    /// was left unrecorded.
    NoRecord,
    /// Its command differs from the recorded one: the compiler (its
    /// location, version and what else identifies it), its arguments or
    /// the environment it is given.
    CommandChanged,
    /// Its output, or a file it makes with it, is not there.
    Missing(PathBuf),
    /// An input it read holds other content than when it last ran.
    Changed(PathBuf),
    /// An input it read before cannot be read now.
    Unreadable(PathBuf),
    /// A file of the name of one the step read appeared in a place its
    /// search looks (a header of that name in another include directory, a
    /// library in another of `lib-dirs`), before or after the one read: the
    /// search order is not reproduced (`docs/en/specs/build.md`, "Deciding
    /// what changed").
    Appeared(PathBuf),
}

/// The records of one build: what besides a step's own arguments
/// identifies its command, and the content hashes already taken, since
/// many compiles read the same headers.
pub struct Records {
    identity: Vec<u8>,
    /// Every path this build has seen, by number.
    paths: Mutex<Interner>,
    /// The stamp known of each path, by number.
    known: Mutex<Vec<Option<Stamp>>>,
    /// Each file as the build first saw it: every check of whether a step
    /// runs judges a file by one stat per build (`build.md`, "Deciding
    /// what changed", "Deciding by the state at the start of the build").
    /// Recording a step that ran stats its inputs once more, to compare
    /// them with this view.
    /// A file a step of this build writes is first looked at after it is
    /// written: a step is checked only once the steps it waits for are
    /// done, so what it reads of theirs is already written. Should the
    /// build have stat'ed such a file earlier, [`Records::produced`]
    /// replaces that stat with one taken after the write.
    seen: Mutex<Vec<Option<Meta>>>,
    /// How many times a file was stat'ed, for the tests to count.
    stats: AtomicUsize,
    /// How many times a file was read to hash it, for the tests to count.
    reads: AtomicUsize,
    /// The file the profile directory's records are gathered in, when
    /// [`Records::remembering`] opened it.
    memory: Option<memory::Memory>,
    /// The names each file read is looked for by, for a set of searched
    /// directories: the same for every step of a package, so worked out
    /// once per file rather than per step (#868). Keyed by the hash of what
    /// they depend on and the file.
    names: Mutex<HashMap<(u64, PathId), Arc<Named>>>,
    /// The compiler's own include directories (`INCLUDE` or the ones it
    /// lists, and the headers it ships with), where a header found is
    /// named relative to its directory but no file is looked for.
    system: Vec<Place>,
    /// Where the compiler is installed, as the planner gives it: a header
    /// read under it and outside every named directory, such as libc++'s
    /// for a Linux Clang given `-stdlib=libc++`, is looked for by its file
    /// name. It is not one of the compiler's own directories: a user's
    /// include directory under it is still looked in.
    installed: Option<Place>,
    /// How the host compares names.
    case: NameCase,
    /// Where each path leads, worked out once for the build.
    places: Mutex<HashMap<PathBuf, Arc<Place>>>,
    /// The places compiles look in for a same-named file, by search and by
    /// the directories of the files read: see [`Records::looked_in`].
    looked_in: Mutex<LookedInBy>,
    /// The same-named files each file read could be found as, by search
    /// and places looked in (the [`LookedIn`]'s id), then by file: the same
    /// for every compile that shares them (#1017).
    found: Mutex<FoundBy>,
    /// How many files' same-named files were worked out rather than found
    /// in `found`, for the tests to count.
    found_worked_out: AtomicUsize,
    /// The names in each directory looked in, folded as `case` compares
    /// them, read once for the build.
    listings: Mutex<HashMap<PathBuf, Listing>>,
    /// For each folded name, the directories listed so far that hold it.
    holders: Mutex<HashMap<OsString, Vec<PathBuf>>>,
}

impl Records {
    /// Records for a build whose commands are also identified by
    /// `identity`: the compiler's version and the environment variables
    /// cuno builds that decide what it reads (`build.md`, "Deciding what
    /// changed"). `system` is the compiler's own include directories, and
    /// `case` how the host compares names.
    pub fn new<'a>(
        identity: impl IntoIterator<Item = &'a OsStr>,
        system: &[PathBuf],
        case: NameCase,
    ) -> Records {
        let mut bytes = Vec::new();
        for part in identity {
            framed(&mut bytes, part.as_encoded_bytes());
        }
        Records {
            identity: bytes,
            paths: Mutex::new(Interner::new(case)),
            known: Mutex::new(Vec::new()),
            seen: Mutex::new(Vec::new()),
            stats: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            memory: None,
            names: Mutex::new(HashMap::new()),
            system: system.iter().map(|dir| Place::of(dir, case)).collect(),
            installed: None,
            case,
            places: Mutex::new(HashMap::new()),
            looked_in: Mutex::new(HashMap::new()),
            found: Mutex::new(HashMap::new()),
            found_worked_out: AtomicUsize::new(0),
            listings: Mutex::new(HashMap::new()),
            holders: Mutex::new(HashMap::new()),
        }
    }

    /// These records with `dir` as where the compiler is installed
    /// (`docs/en/specs/build.md`, "Deciding what changed").
    pub fn installed_in(mut self, dir: Option<&Path>) -> Records {
        self.installed = dir.map(|dir| Place::of(dir, self.case));
        self
    }

    /// `self`, answering checks from the file in which the records of
    /// `dir`, a profile directory, are gathered (`docs/en/specs/build.md`,
    /// "Deciding what changed", "The file that collects the records"). It
    /// takes the build's start from a probe it makes in `dir` now, so it is
    /// called before any step runs; with no `dir` yet (a first build), the
    /// memory is off.
    pub fn remembering(mut self, dir: &Path) -> Records {
        self.memory = memory::Memory::open(dir, &self.paths);
        self
    }

    /// Writes the file [`Records::remembering`] read, with the records of
    /// `outputs`, the steps of the graph this build ran, when it gains an
    /// entry a later build can use.
    pub fn save_memory(&self, outputs: &[&Path]) {
        if let Some(memory) = &self.memory {
            memory.save(outputs, &self.paths);
        }
    }

    /// Whether `step` need not run: its output is there, its record says
    /// it last ran with this command, and every input it read is
    /// unchanged. An input whose time or size moved but whose content did
    /// not counts as unchanged, and its record is brought up to date.
    pub fn up_to_date(&self, step: &Step) -> bool {
        self.check(step).is_ok()
    }

    /// [`Records::up_to_date`], rewriting a record in the same way, with
    /// whether output was saved for the step; when it must run, why.
    pub fn check(&self, step: &Step) -> Result<UpToDate, Stale> {
        // With the memory, the record's stat is taken before anything is
        // read from it or from the memory: a record rewritten after this
        // stat then looks newer than the entry kept from it.
        let witness =
            (self.memory.as_ref()).and_then(|_| read_meta(&state_path(&step.output)).ok());
        let remembered = match (&self.memory, witness) {
            (Some(memory), Some(now)) => memory.take(&step.output, now),
            _ => None,
        };
        let read_at = remembered.as_ref().map(|(_, read)| *read);
        let record = match remembered {
            Some((record, _)) => record,
            None => {
                let text =
                    fs::read_to_string(state_path(&step.output)).map_err(|_| Stale::NoRecord)?;
                let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
                parse(&text, &mut |path| paths.id(Path::new(path))).ok_or(Stale::NoRecord)?
            }
        };
        {
            // What was recorded is what is known until it is seen to differ.
            let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            for &(id, stamp) in &record.inputs {
                if slot(&known, id).is_none() {
                    put(&mut known, id, stamp);
                }
            }
        }
        // A DLL's import library too (`docs/en/specs/build.md`, "Building a
        // library").
        if record.command != self.command(step) {
            return Err(Stale::CommandChanged);
        }
        if !cuno_core::stat::is_file(&step.output) {
            return Err(Stale::Missing(step.output.clone()));
        }
        if let Some(f) = (step.kind.also_required().iter()).find(|f| !cuno_core::stat::is_file(f)) {
            return Err(Stale::Missing(f.clone()));
        }
        let mut moved = false;
        // Most inputs were seen by an earlier check of this build and are
        // known at that time and size: those are judged under one hold of
        // the locks, and only the rest are stat'ed or hashed (#1017).
        let mut rest = Vec::new();
        {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            let known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            for &(id, recorded) in &record.inputs {
                match (slot(&seen, id), slot(&known, id)) {
                    (Some(meta), Some(now))
                        if now.modified == meta.modified && now.size == meta.size =>
                    {
                        if now.hash != recorded.hash {
                            return Err(Stale::Changed(self.path_of(id).to_path_buf()));
                        }
                        moved |= now != recorded;
                    }
                    _ => rest.push((id, recorded)),
                }
            }
        }
        for (id, recorded) in rest {
            let path = self.path_of(id);
            let Ok(now) = self.stamp_of(id, &path) else {
                // A file that is there but changed after this build first
                // saw it is a change, not a file that cannot be read.
                return Err(if cuno_core::stat::is_file(&path) {
                    Stale::Changed(path.to_path_buf())
                } else {
                    Stale::Unreadable(path.to_path_buf())
                });
            };
            if now.hash != recorded.hash {
                return Err(Stale::Changed(path.to_path_buf()));
            }
            moved |= now != recorded;
        }
        let read: Vec<PathId> = record.inputs.iter().map(|&(id, _)| id).collect();
        let present: std::collections::HashSet<std::ffi::OsString> =
            (record.present.iter()).map(|p| self.place_key(p)).collect();
        if let Some(appeared) = (self.found_of(step, &read).into_iter())
            .find(|found| !present.contains(&self.place_key(found)))
        {
            return Err(Stale::Appeared(appeared));
        }
        if moved {
            let inputs: Vec<(PathBuf, Read)> = (read.iter())
                .map(|&id| (self.path_of(id).to_path_buf(), Read::Input))
                .collect();
            let _ = self.write(step, &inputs, None);
        }
        let printed = !record.no_output;
        match (&self.memory, witness) {
            // `moved`: the record was rewritten above, so its time is no
            // longer the witness taken before it was read. Nothing is kept;
            // a later build reads it once it settles.
            (Some(_), Some(_)) if moved => {}
            (Some(memory), Some(witness)) => memory.keep(&step.output, record, witness, read_at),
            _ => {}
        }
        Ok(UpToDate { printed })
    }

    /// The inputs of `step`'s record whose content is no longer what was
    /// recorded, or that cannot be read; `None` when there is no record.
    /// Read before the step runs, while its record is still there.
    pub fn changed_inputs(&self, step: &Step) -> Option<Vec<PathBuf>> {
        let text = fs::read_to_string(state_path(&step.output)).ok()?;
        let record = {
            let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
            parse(&text, &mut |path| paths.id(Path::new(path)))?
        };
        Some(
            (record.inputs.iter())
                .filter(|&&(id, recorded)| {
                    let path = self.path_of(id);
                    self.stamp_of(id, &path)
                        .map_or(true, |now| now.hash != recorded.hash)
                })
                .map(|&(id, _)| self.path_of(id).to_path_buf())
                .collect(),
        )
    }

    /// Removes `step`'s record, and what it printed last time, before it
    /// runs, so a step that then fails has none and runs again next time,
    /// and one that then prints nothing shows no stale output.
    pub fn forget(&self, step: &Step) {
        let _ = fs::remove_file(state_path(&step.output));
        let _ = fs::remove_file(output_path(&step.output));
    }

    /// Keeps what `step` printed when it succeeded, as it was shown, for
    /// [`Records::saved_output`]; nothing is kept for a step that printed
    /// nothing, whose last output [`Records::forget`] has already removed
    /// (`docs/en/specs/build.md`, "Deciding what changed"). A write that
    /// fails keeps nothing either, which shows nothing the next time the
    /// step is up to date, as the spec says ("Output directory").
    pub fn save_output(&self, step: &Step, shown: &[u8]) {
        if !shown.is_empty() {
            let _ = write_beside(&output_path(&step.output), shown);
        }
    }

    /// What `step` printed when it last succeeded, shown again when it is
    /// up to date (`docs/en/specs/commands.md`, "Format"); empty when it
    /// printed nothing or what it printed cannot be read.
    pub fn saved_output(&self, step: &Step) -> Vec<u8> {
        fs::read(output_path(&step.output)).unwrap_or_default()
    }

    /// Records that `step`, started at `started`, succeeded having read
    /// `inputs` and `built`, the outputs of the steps it waited for. The
    /// step is left unrecorded, and so runs again, in three cases. One is
    /// an input that may have been modified while it ran, since the
    /// compiler may have read either version (`docs/en/specs/build.md`,
    /// "Deciding what changed"). Another is an input whose time or size now
    /// differs from what the build first saw, which the record would
    /// otherwise hold. The third is a path the record cannot hold. A step is
    /// never judged up to date on inputs it may not have read. `built` is judged by cuno's
    /// clock with no margin: this build finished writing them before the
    /// step started, so nobody's edit can race it.
    pub fn record(
        &self,
        step: &Step,
        inputs: &[PathBuf],
        built: &[PathBuf],
        started: impl Into<Started>,
    ) -> Result<(), NotRecorded> {
        let read: Vec<(PathBuf, Read)> = inputs
            .iter()
            .map(|p| (p.clone(), Read::Input))
            .chain(built.iter().map(|p| (p.clone(), Read::Built)))
            .collect();
        self.write(step, &read, Some(started.into()))
    }

    /// Writes `step`'s record. When `started` is given, an input modified
    /// while the step ran ([`changed_during`]) is refused, as is one that
    /// differs from the build's first view of it, and so are the
    /// same-named files its search could find. When any of them is dated
    /// after now, the error is [`NotRecorded::DatedAhead`], naming all of
    /// them. The record is written next to the old one and then renamed
    /// over it, so it is never seen half written.
    fn write(
        &self,
        step: &Step,
        inputs: &[(PathBuf, Read)],
        started: Option<Started>,
    ) -> Result<(), NotRecorded> {
        let during = |read: Read, modified: u128| {
            started.is_some_and(|started| changed_during(started, read, modified))
        };
        // Every refused file is looked at, so all those dated ahead are
        // named at once rather than one per build. The clock is read at
        // each refusal, after the file's stat: one read before the loop
        // would take a file saved since for one dated ahead.
        let mut ahead = Vec::new();
        let mut changed = None;
        let mut refuse = |path: &Path, modified: Option<u128>, why: &'static str| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            match modified {
                Some(modified) if modified > now => ahead.push(path.to_owned()),
                _ => changed = Some(why),
            }
        };
        let mut text = format!("{HEADER}\ncommand {:016x}\n", self.command(step));
        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        for (path, read) in inputs {
            let id = self.id(path);
            if !seen.insert(id) {
                continue;
            }
            ids.push(id);
            let stamp = self.stamp_of(id, path)?;
            if during(*read, stamp.modified) {
                refuse(
                    path,
                    Some(stamp.modified),
                    "an input changed while the step ran",
                );
                continue;
            }
            // The stamp holds the build's first view of the input. The input
            // may have been edited after that view and changed back while
            // the step ran. The first-seen time is then older than the step,
            // so the check above passes it, and only a new stat shows the
            // change (`docs/en/specs/build.md`, "Deciding what changed").
            // An output of a step this one waited for is not stat'ed again:
            // this build wrote it before the step, so no edit races it.
            if started.is_some() && matches!(read, Read::Input) {
                self.stats.fetch_add(1, Ordering::Relaxed);
                let current = read_meta(path)?;
                if current.modified != stamp.modified || current.size != stamp.size {
                    refuse(
                        path,
                        Some(current.modified),
                        "an input changed after the build first saw it",
                    );
                    continue;
                }
            }
            // A path that is not Unicode cannot be written. (A line break,
            // which no Windows path has, would leave the record unreadable,
            // and so the step would run again.)
            let Some(name) = path.to_str() else {
                return Err(io::Error::other("an input's path cannot be recorded").into());
            };
            text.push_str(&format!(
                "{} {} {:016x} {name}\n",
                stamp.modified, stamp.size, stamp.hash
            ));
        }
        for path in self.found_of(step, &ids) {
            // A file that appeared while the step ran, or just before, may
            // come earlier in the search than what was read, without the
            // compiler having seen it. A time that cannot be read counts as
            // during the step.
            let modified = fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .map(|t| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
            if started.is_some() && modified.is_none_or(|m| during(Read::Input, m)) {
                refuse(
                    &path,
                    modified,
                    "a same-named file appeared as the step ran",
                );
                continue;
            }
            let Some(name) = path.to_str() else {
                return Err(io::Error::other("a path cannot be recorded").into());
            };
            text.push_str(&format!("present {name}\n"));
        }
        if !ahead.is_empty() {
            return Err(NotRecorded::DatedAhead(ahead));
        }
        if let Some(why) = changed {
            return Err(io::Error::other(why).into());
        }
        // Whether output is saved is read from the file system, not from
        // the old record: a record rewritten by a check keeps it, and output
        // that could not be saved, or was removed, is not looked for.
        // `save_output` runs before `record` (`exec::perform`).
        if !output_path(&step.output).exists() {
            text.push_str("no-output\n");
        }
        text.push_str(&format!("end {}\n", seen.len()));
        write_beside(&state_path(&step.output), text.as_bytes())?;
        Ok(())
    }

    /// Takes the stamp of `output`, once the step of this build that wrote
    /// it has succeeded, so the steps that read it find its hash known
    /// instead of reading the file again (#869). The stat replaces any the
    /// build took before the step wrote the file. A failure is not an
    /// error: when the file cannot be read or changes while it is read,
    /// nothing is kept, and a step that reads it hashes it itself.
    pub fn produced(&self, output: &Path) {
        let Ok(meta) = read_meta(output) else {
            return;
        };
        let Ok(stamp) = self.hashed(output, meta) else {
            return;
        };
        let id = self.id(output);
        put(
            &mut self.seen.lock().unwrap_or_else(|e| e.into_inner()),
            id,
            meta,
        );
        put(
            &mut self.known.lock().unwrap_or_else(|e| e.into_inner()),
            id,
            stamp,
        );
    }

    /// The hash of everything that identifies `step`'s command: cuno's
    /// identity for this build, the program and every argument.
    fn command(&self, step: &Step) -> u64 {
        let mut bytes = self.identity.clone();
        framed(&mut bytes, step.program.as_os_str().as_encoded_bytes());
        match &step.kind {
            // A rule's later commands are its command too: editing one runs
            // the rule again (`build.md`, "Custom rules", "Deciding what
            // changed"). Each command's arguments are counted first, so the
            // same words split into commands differently (an argument `q`
            // moved to be the next command's program) make a different
            // command.
            StepKind::Rule { then, .. } => {
                let args: Vec<&OsString> = step.run_args().collect();
                framed(&mut bytes, args.len().to_string().as_bytes());
                for arg in args {
                    framed(&mut bytes, arg.as_encoded_bytes());
                }
                framed(&mut bytes, then.len().to_string().as_bytes());
                for (program, args) in then {
                    framed(&mut bytes, program.as_os_str().as_encoded_bytes());
                    framed(&mut bytes, args.len().to_string().as_bytes());
                    for arg in args {
                        framed(&mut bytes, arg.as_encoded_bytes());
                    }
                }
            }
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Link { .. }
            | StepKind::Archive { .. }
            | StepKind::LinkShared { .. }
            | StepKind::Recipe { .. } => {
                for arg in step.run_args() {
                    framed(&mut bytes, arg.as_encoded_bytes());
                }
            }
        }
        fnv(&bytes)
    }

    /// The files `step`'s search could find in place of one it read, that
    /// exist now: for each file read, the same relative name in each place
    /// the step searches (`build.md`, "Deciding what changed"). The search
    /// order is not reproduced: a file already there when the step was
    /// recorded comes later in that order, so only one that appeared since
    /// counts.
    ///
    /// A compile looks for what `read` holds (its source and headers) in
    /// its include directories and beside each file read, except in the
    /// compiler's own directories; a link looks for every library it
    /// links, found or not, in `lib-dirs`.
    fn found_of(&self, step: &Step, read: &[PathId]) -> BTreeSet<PathBuf> {
        let mut found = BTreeSet::new();
        // A match, so adding a kind requires deciding how its search is checked
        // (`architecture.md`, "Crate layout").
        match step.kind {
            // A link's `searched` is its `lib-dirs`; an archive's is empty,
            // as it reads only the objects it waits for.
            StepKind::Link { .. } | StepKind::Archive { .. } | StepKind::LinkShared { .. } => {
                // Whether a library found in `lib-dirs` is the one the link
                // read is a question of files, so it is answered by number,
                // however each is spelled (#1085).
                let reads: Vec<PathId> = step.reads.iter().map(|r| self.id(r)).collect();
                for dir in &step.searched {
                    for name in &step.looked_for {
                        if self.listed(dir, name) {
                            let candidate = dir.join(name);
                            if !reads.contains(&self.id(&candidate)) {
                                found.insert(candidate);
                            }
                        }
                    }
                }
                return found;
            }
            // A rule's program searches where it likes, which cuno does not
            // know; what it read is in its dependency file, if it writes one.
            // CMake's build likewise; what it installs is judged by its
            // command and outputs.
            StepKind::Rule { .. } | StepKind::Recipe { .. } => return found,
            StepKind::Compile { .. } | StepKind::Check { .. } => {}
        }
        // The compiler's own directories are those the planner gave, the
        // same for every step: `INCLUDE` or the compiler's listed ones, and
        // the headers it ships with (`docs/en/specs/build.md`, "Deciding
        // what changed").
        let own = |place: &Place| self.system.iter().any(|s| place.within(s));
        // What the names of a file depend on besides the file: the
        // directories searched by name. A hash, as for `names` since #868:
        // two searches with one hash would share what they find, which 64
        // bits make unlikely enough to accept.
        let key = {
            let mut bytes = Vec::new();
            for dir in &step.searched {
                framed(&mut bytes, dir.as_os_str().as_encoded_bytes());
            }
            fnv(&bytes)
        };
        // Sorted, so compiles that read files in the same directories share
        // one set of places whatever order they read them in.
        let mut parents: Vec<PathId> = {
            let paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
            (read.iter()).filter_map(|&id| paths.parent(id)).collect()
        };
        parents.sort_unstable();
        parents.dedup();
        let looked_in = self.places_looked_in(step, key, parents, &own);
        // What each file finds is the same for every step with this search
        // and these places, so it is worked out once for the build (#1017).
        let mut missing = Vec::new();
        {
            let shared = self.found.lock().unwrap_or_else(|e| e.into_inner());
            let shared = shared.get(&(key, looked_in.id));
            for &file in read {
                match shared.and_then(|by_file| slot_ref(by_file, file)) {
                    Some(candidates) => found.extend(candidates.iter().cloned()),
                    None => missing.push(file),
                }
            }
        }
        if missing.is_empty() {
            return found;
        }
        for dir in &looked_in.dirs {
            self.load(dir);
        }
        let mut worked_out = Vec::new();
        for file in missing {
            let candidates = self.found_for(key, &looked_in, file);
            found.extend(candidates.iter().cloned());
            worked_out.push((file, candidates));
        }
        self.found_worked_out
            .fetch_add(worked_out.len(), Ordering::Relaxed);
        let mut shared = self.found.lock().unwrap_or_else(|e| e.into_inner());
        let by_file = shared.entry((key, looked_in.id)).or_default();
        for (file, candidates) in worked_out {
            put(by_file, file, candidates);
        }
        found
    }

    /// `path` as a place in a search: its parts as written, `.` and `..`
    /// taken lexically, and folded as the host compares names, but no link
    /// followed. A record's `present` places are compared with what is
    /// found now by this key: a place that did not exist then, though it
    /// now leads to a file that did (a junction made to a later include
    /// directory), is a new place the compiler reads first (#1085;
    /// `docs/en/specs/build.md`, "Deciding what changed").
    fn place_key(&self, path: &Path) -> std::ffi::OsString {
        let lexical = cuno_core::paths::lexical(path);
        match self.case {
            NameCase::Insensitive => self.case.fold(lexical.as_os_str()),
            NameCase::Sensitive => lexical.into_os_string(),
        }
    }

    /// [`Records::found_of`] for the files `read`, by path.
    #[cfg(test)]
    fn found_elsewhere(&self, step: &Step, read: &[PathBuf]) -> BTreeSet<PathBuf> {
        let ids: Vec<PathId> = read.iter().map(|path| self.id(path)).collect();
        self.found_of(step, &ids)
    }

    /// The places a compile with search `key` looks in for a same-named
    /// file: the directories it searches and those of the files it read,
    /// less the compiler's own. Worked out once per search and set of
    /// directories, which the compiles of a package share. Each set gets an
    /// id from the number of sets so far; sets are never removed, so an id
    /// is never reused, which `found` relies on.
    fn places_looked_in(
        &self,
        step: &Step,
        key: u64,
        parents: Vec<PathId>,
        own: &dyn Fn(&Place) -> bool,
    ) -> Arc<LookedIn> {
        let mut known = self.looked_in.lock().unwrap_or_else(|e| e.into_inner());
        let id = known.len();
        let entry = known
            .entry((key, parents))
            .or_insert_with_key(|(_, parents)| {
                let mut places: Vec<(PathBuf, Arc<Place>)> = Vec::new();
                let parents: Vec<PathBuf> = (parents.iter())
                    .map(|&dir| self.path_of(dir).to_path_buf())
                    .collect();
                for dir in step.searched.iter().chain(&parents) {
                    let place = self.place(dir);
                    if !own(&place) && !places.iter().any(|(_, p)| p.same(&place)) {
                        places.push((dir.to_owned(), place));
                    }
                }
                Arc::new(LookedIn {
                    id,
                    searched: step.searched.iter().map(|dir| self.place(dir)).collect(),
                    dirs: places.into_iter().map(|(dir, _)| dir).collect(),
                })
            });
        Arc::clone(entry)
    }

    /// Every same-named file that a compile with search `key`, looking in
    /// `looked_in`, could find for the file numbered `id`, which it read,
    /// other than that file itself. It depends on `key`, `looked_in` and the
    /// file alone, so `found` keeps it for every compile that shares them.
    fn found_for(&self, key: u64, looked_in: &LookedIn, id: PathId) -> Arc<[PathBuf]> {
        let file = self.path_of(id);
        let known = self
            .names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(key, id))
            .cloned();
        let entry = known.unwrap_or_else(|| {
            let file_place = self.file_place(&file);
            // Named relative to the directories searched by name: a
            // header found beside its includer was found in the first
            // place searched, so nothing comes before it there.
            let mut names: BTreeSet<PathBuf> = (looked_in.searched.iter().map(|p| &**p))
                .chain(&self.system)
                .filter_map(|base| file_place.relative(base))
                .filter(|rel| rel.file_name().is_some())
                .collect();
            // A header the compiler found by a search of its own, outside
            // every named directory but where it is installed, is looked
            // for by its file name.
            if names.is_empty()
                && (self.installed.as_ref()).is_some_and(|dir| file_place.within(dir))
            {
                names.extend(file.file_name().map(PathBuf::from));
            }
            let entry = Arc::new((file_place, names.into_iter().collect::<Vec<_>>()));
            self.names
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((key, id), Arc::clone(&entry));
            entry
        });
        let (file_place, names) = &*entry;
        let mut found = Vec::new();
        for name in names {
            // Only the places whose listing holds the name's first
            // part can hold it, so the rest are never checked.
            let Some(first) = name.components().next() else {
                continue;
            };
            for dir in self.holding(first.as_os_str(), &looked_in.dirs) {
                if self.listed(&dir, name) {
                    let candidate = dir.join(name);
                    if !self.place(&candidate).same(file_place) {
                        found.push(candidate);
                    }
                }
            }
        }
        found.into()
    }

    /// Whether `a` and `b` are one file, as the host names files. A path
    /// as a compiler spelled it may differ from cuno's in case or
    /// separators, so names that differ by more than ASCII case are known
    /// to differ without querying the file system.
    pub fn same_file(&self, a: &Path, b: &Path) -> bool {
        a == b
            || a.file_name()
                .zip(b.file_name())
                .is_some_and(|(x, y)| x.eq_ignore_ascii_case(y))
                && self.place(a).same(&self.place(b))
    }

    /// Where the file `path` leads, worked out once for the build. When its
    /// directory's listing holds its name under the same spelling and does
    /// not mark it as a link, its place is the directory's place and the
    /// name ([`Place::listed_child`]), which is what resolving the whole
    /// path gives, without resolving it again for each of the thousands of
    /// headers a build reads (#1017). Anything else, a link included, is
    /// resolved whole by [`Records::place`].
    fn file_place(&self, path: &Path) -> Arc<Place> {
        if let Some(place) = self
            .places
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
        {
            return Arc::clone(place);
        }
        let lexical = cuno_core::paths::lexical(path);
        let listed = lexical
            .parent()
            .zip(lexical.file_name())
            .and_then(|(dir, name)| {
                self.load(dir);
                let listings = self.listings.lock().unwrap_or_else(|e| e.into_inner());
                // A name that matches only once folded may be another file, as
                // cuno's folding is not the file system's.
                match listings.get(dir)?.get(&self.case.fold(name))? {
                    (spelled, false) if spelled == name => Some(spelled.clone()),
                    _ => None,
                }
            });
        let Some(spelled) = listed else {
            return self.place(path);
        };
        let Some(dir) = lexical.parent() else {
            return self.place(path);
        };
        match self.place(dir).listed_child(&spelled) {
            Some(place) => {
                let place = Arc::new(place);
                (self.places.lock().unwrap_or_else(|e| e.into_inner()))
                    .insert(path.to_owned(), Arc::clone(&place));
                place
            }
            None => self.place(path),
        }
    }

    /// Where `path` leads, worked out once for the build.
    fn place(&self, path: &Path) -> Arc<Place> {
        let mut places = self.places.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(place) = places.get(path) {
            return Arc::clone(place);
        }
        let place = Arc::new(Place::of(path, self.case));
        places.insert(path.to_owned(), Arc::clone(&place));
        place
    }

    /// Whether `dir` holds `name`, which may name a file in a directory
    /// under it, judged from each directory's listing, read once for the
    /// build. One listing serves every name looked up there, whereas a
    /// lookup per name made a no-op build of a project with many header
    /// directories more than ten times slower.
    fn listed(&self, dir: &Path, name: &Path) -> bool {
        let mut here = dir.to_owned();
        for part in name.components() {
            let part = self.case.fold(part.as_os_str());
            self.load(&here);
            let listings = self.listings.lock().unwrap_or_else(|e| e.into_inner());
            if !listings
                .get(&here)
                .is_some_and(|names| names.contains_key(&part))
            {
                return false;
            }
            here.push(&part);
        }
        true
    }

    /// Reads the names in `dir`, folded as the host compares them, once
    /// for the build, and notes `dir` under each name it holds.
    fn load(&self, dir: &Path) {
        let mut listings = self.listings.lock().unwrap_or_else(|e| e.into_inner());
        if listings.contains_key(dir) {
            return;
        }
        let listing: Listing = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| {
                        let name = entry.file_name();
                        let link = entry.file_type().map_or(true, |t| t.is_symlink());
                        (self.case.fold(&name), (name, link))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut holders = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        for name in listing.keys() {
            holders
                .entry(name.clone())
                .or_default()
                .push(dir.to_owned());
        }
        listings.insert(dir.to_owned(), listing);
    }

    /// The directories among `among`, all already listed, whose listing
    /// holds `name`.
    fn holding(&self, name: &OsStr, among: &HashSet<PathBuf>) -> Vec<PathBuf> {
        let holders = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        holders
            .get(&self.case.fold(name))
            .map(|dirs| {
                dirs.iter()
                    .filter(|d| among.contains(*d))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `path`'s number for this build.
    fn id(&self, path: &Path) -> PathId {
        self.paths
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .id(path)
    }

    /// The path numbered `id`.
    fn path_of(&self, id: PathId) -> Arc<Path> {
        Arc::clone(
            self.paths
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .path(id),
        )
    }

    /// [`Records::stamp_of`] of `path`.
    #[cfg(test)]
    fn stamp(&self, path: &Path) -> io::Result<Stamp> {
        self.stamp_of(self.id(path), path)
    }

    /// `path`, numbered `id`, as the build first saw it ([`Records::meta_of`]). Its content is hashed only when
    /// its time or size differs from what is known of it.
    fn stamp_of(&self, id: PathId, path: &Path) -> io::Result<Stamp> {
        let meta = self.meta_of(id, path)?;
        let known = slot(&self.known.lock().unwrap_or_else(|e| e.into_inner()), id);
        if let Some(stamp) = known
            && stamp.modified == meta.modified
            && stamp.size == meta.size
        {
            return Ok(stamp);
        }
        let stamp = self.hashed(path, meta)?;
        put(
            &mut self.known.lock().unwrap_or_else(|e| e.into_inner()),
            id,
            stamp,
        );
        Ok(stamp)
    }

    /// `path`'s stamp at `meta`, read from the file; an error when the
    /// file no longer has that time and size once it is read. The hash
    /// must be of the file as `meta` saw it. A file edited since the build
    /// first saw it (or while it was read) has no hash for that time and
    /// size: for [`Records::stamp_of`] the check runs the step and a record is
    /// not written, so the edit is never recorded under the old time; for
    /// [`Records::produced`] nothing is kept.
    fn hashed(&self, path: &Path, meta: Meta) -> io::Result<Stamp> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let bytes = fs::read(path)?;
        if read_meta(path)? != meta {
            return Err(io::Error::other(
                "an input changed after the build first saw it",
            ));
        }
        Ok(Stamp {
            modified: meta.modified,
            size: meta.size,
            hash: xxh3_64(&bytes),
        })
    }

    /// [`Records::meta_of`] of `path`.
    #[cfg(test)]
    fn meta(&self, path: &Path) -> io::Result<Meta> {
        self.meta_of(self.id(path), path)
    }

    /// The time and size of `path`, numbered `id`, as the build first saw
    /// them, stat'ing it only the first time.
    fn meta_of(&self, id: PathId, path: &Path) -> io::Result<Meta> {
        if let Some(meta) = slot(&self.seen.lock().unwrap_or_else(|e| e.into_inner()), id) {
            return Ok(meta);
        }
        self.stats.fetch_add(1, Ordering::Relaxed);
        let meta = read_meta(path)?;
        // The first stat stays the build's view, if another step's stat
        // got there first.
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(first) = slot(&seen, id) {
            return Ok(first);
        }
        put(&mut seen, id, meta);
        Ok(meta)
    }

    /// How many times a file was stat'ed so far.
    #[cfg(test)]
    fn stat_count(&self) -> usize {
        self.stats.load(Ordering::Relaxed)
    }

    /// How many files' same-named files were worked out so far.
    #[cfg(test)]
    fn worked_out_count(&self) -> usize {
        self.found_worked_out.load(Ordering::Relaxed)
    }

    /// How many times a file was read to hash it so far.
    #[cfg(test)]
    fn read_count(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    /// Whether `path`'s stamp is known to this build.
    #[cfg(test)]
    pub(crate) fn knows(&self, path: &Path) -> bool {
        let id = self.id(path);
        slot(&self.known.lock().unwrap_or_else(|e| e.into_inner()), id).is_some()
    }
}

/// Whether an input `read` by a step that `started` then, modified at
/// `modified` (nanoseconds since the epoch), may have changed while the
/// step ran (`docs/en/specs/build.md`, "Deciding what changed").
///
/// An input is judged against the start probe or cuno's clock, whichever
/// is earlier: at or after it is during the step. The probe is stamped by
/// the clock that stamps the input, so a file saved just after the start
/// is not taken for one saved before it. cuno's clock bounds a probe on a
/// volume whose clock runs ahead, which would otherwise hide an edit made
/// during the step. A probe 2 s or more behind cuno's clock is not used,
/// as every input would then look changed on every build. A whole-second
/// time may have been cut down by a coarse clock, so it keeps a 2 s
/// margin. Without a probe, every input keeps the margin against cuno's
/// clock. What this build wrote is judged against cuno's clock alone.
fn changed_during(started: Started, read: Read, modified: u128) -> bool {
    let nanos = |t: SystemTime| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let (process, settle) = (nanos(started.process), SETTLE.as_nanos());
    let start = started
        .probe
        .filter(|&probe| probe > process.saturating_sub(settle))
        .map(|probe| probe.min(process));
    match (read, start) {
        (Read::Built, _) => modified >= process,
        (Read::Input, Some(start)) if modified.is_multiple_of(1_000_000_000) => {
            modified >= start.saturating_sub(settle)
        }
        (Read::Input, Some(start)) => modified >= start,
        (Read::Input, None) => modified >= process.saturating_sub(settle),
    }
}

/// Makes the start probe beside `output`, an empty file new each time, and
/// returns its modification time: when the step started, on the file
/// system's clock (`docs/en/specs/build.md`, "Deciding what changed").
/// `None` when it cannot be made; the step is then judged by cuno's clock.
/// The last run's probe is removed first, so that the file is created now
/// and its time is this run's. Whatever else is at its name (a link) is
/// replaced, never written through, as the file is created new.
pub fn start_probe(output: &Path) -> Option<u128> {
    let [_, _, probe] = kept_beside(output);
    fs::create_dir_all(probe.parent()?).ok()?;
    match fs::remove_file(&probe) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return None,
        _ => {}
    }
    let file = fs::File::create_new(&probe).ok()?;
    let modified = file.metadata().ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_nanos())
}

/// `path`'s modification time and size, from the file system.
fn read_meta(path: &Path) -> io::Result<Meta> {
    let stat = cuno_core::stat::file_stat(path)?;
    Ok(Meta {
        modified: stat.modified,
        size: stat.size,
    })
}

/// The files kept beside `output`, in this order: its record, what the
/// step that writes it printed, and the probe its start is measured by.
/// Callers take them by position. The path-length check measures all three
/// before anything runs (`build.md`, "Output directory").
pub fn kept_beside(output: &Path) -> [PathBuf; 3] {
    [".cuno-state", ".cuno-output", ".cuno-start"].map(|suffix| {
        let mut path = output.as_os_str().to_owned();
        path.push(suffix);
        PathBuf::from(path)
    })
}

/// Writes `bytes` to `path`, a file kept beside an output, through a
/// partial file beside it, so the rename stays in one directory. The name
/// is unique to this process and this write, so concurrent steps and
/// concurrent builds never share one (`build.md`, "Output directory").
fn write_beside(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_new(&next_partial(path), path, bytes)
}

/// A partial file for `path` that no other write in this process uses, in
/// `path`'s own directory.
fn next_partial(path: &Path) -> PathBuf {
    let n = PARTIALS_MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    partial_name(path.parent().unwrap_or(Path::new("")), n)
}

/// Writes `bytes` to `partial`, made new, and renames it to `path`. What
/// is already at `partial` (what an earlier process with the same id left,
/// or a link a crafted project put there) is removed first, and the file is
/// only ever made new, so nothing is written through it; when it cannot be
/// removed, nothing is written.
fn write_new(partial: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = fs::remove_file(partial);
    let file = fs::File::create_new(partial)?;
    let written =
        io::Write::write_all(&mut { file }, bytes).and_then(|()| fs::rename(partial, path));
    // Reached only once `create_new` made the file, so what is removed is
    // the file this write made, never one that was there.
    if written.is_err() {
        let _ = fs::remove_file(partial);
    }
    written
}

/// The partial file a file kept in `dir` is written to before it is
/// renamed into place: named after this process and the write's number
/// `n` (`build.md`, "Output directory").
fn partial_name(dir: &Path, n: u64) -> PathBuf {
    partial_in(dir, std::process::id(), n)
}

/// The longest name a record's partial write beside `output` can take,
/// which the path-length check measures (`build.md`, "Output directory").
pub fn longest_partial(output: &Path) -> PathBuf {
    partial_in(output.parent().unwrap_or(Path::new("")), u32::MAX, u64::MAX)
}

fn partial_in(dir: &Path, process: u32, n: u64) -> PathBuf {
    dir.join(format!(".cuno-partial-{process}-{n}"))
}

/// How many partial files this process has made, which keeps their names
/// distinct. Process-wide rather than per [`Records`]: steps run
/// concurrently, and one
/// process may keep several `Records` writing into the same directories.
static PARTIALS_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Where `output`'s record is kept.
pub fn state_path(output: &Path) -> PathBuf {
    let [state, _, _] = kept_beside(output);
    state
}

/// Where what the step that writes `output` printed is kept, beside its
/// record.
fn output_path(output: &Path) -> PathBuf {
    let [_, printed, _] = kept_beside(output);
    printed
}

/// The record at `path`, or `None` when there is none, another cuno wrote
/// it, or it cannot be read.
#[cfg(test)]
fn read(path: &Path) -> Option<Record> {
    parse(&fs::read_to_string(path).ok()?, &mut |path| {
        PathBuf::from(path)
    })
}

/// A record's text, each path named by what `name` makes of it; `None`
/// when it is not a whole record of this cuno.
fn parse<P>(text: &str, name: &mut dyn FnMut(&str) -> P) -> Option<Record<P>> {
    let mut lines: Vec<&str> = text.lines().collect();
    // A record cut short (cuno stopped while writing it) has no end line
    // giving its own length, so nothing in it is trusted.
    let count: usize = lines.pop()?.strip_prefix("end ")?.parse().ok()?;
    let mut lines = lines.into_iter();
    if lines.next()? != HEADER {
        return None;
    }
    let command = u64::from_str_radix(lines.next()?.strip_prefix("command ")?, 16).ok()?;
    let mut present = BTreeSet::new();
    let mut no_output = false;
    let inputs = lines
        .filter(|line| {
            if *line == "no-output" {
                no_output = true;
                return false;
            }
            match line.strip_prefix("present ") {
                Some(path) => {
                    present.insert(PathBuf::from(path));
                    false
                }
                None => true,
            }
        })
        .map(|line| {
            let mut parts = line.splitn(4, ' ');
            let modified = parts.next()?.parse().ok()?;
            let size = parts.next()?.parse().ok()?;
            let hash = u64::from_str_radix(parts.next()?, 16).ok()?;
            let path = name(parts.next()?);
            Some((
                path,
                Stamp {
                    modified,
                    size,
                    hash,
                },
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    (inputs.len() == count).then_some(Record {
        command,
        inputs,
        present,
        no_output,
    })
}

/// Appends `part` with its length first, so no two lists of parts make the
/// same bytes.
fn framed(bytes: &mut Vec<u8>, part: &[u8]) {
    bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
    bytes.extend_from_slice(part);
}

/// 64-bit FNV-1a: fixed, so a hash recorded by one run means the same to
/// the next, which the standard library's hasher does not promise.
///
/// `cuno-build` names directories and files on disk by it: a recipe's build
/// in the cuno home, which outlives an upgrade of cuno, a PCH's and a unity
/// batch's. Changing it renames them all. The content of the inputs a
/// record keeps is hashed with XXH3 instead, which reads large files far
/// faster. That hash can change with a release: a record from another
/// release is never read, and a hash from another function runs its step
/// again.
pub fn fnv(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A no-op build stats each file once, however many steps read it.
    ///
    /// Mutation: stat on every call in `meta`; this test fails.
    #[test]
    fn a_file_is_stat_ed_once_per_build() {
        let (case, _) = recorded();
        let records = fresh();
        for _ in 0..5 {
            assert!(records.up_to_date(&case.step));
        }
        // The input once; the output is checked to exist, not stat'ed here.
        assert_eq!(records.stat_count(), 1);
    }

    /// A step that printed nothing is recorded with `no-output`, so its
    /// check says there is nothing to open; one that printed is not, and a
    /// record without the line (written before it existed) is read as one
    /// with saved output, so its output is still shown (#1054).
    ///
    /// Mutations:
    /// - write `no-output` whatever the step printed, or never
    /// - read a record without the line as having no output
    ///
    /// Each makes this test fail.
    #[test]
    fn a_record_says_whether_its_step_printed() {
        let (case, _) = recorded();
        assert_eq!(fresh().check(&case.step), Ok(UpToDate { printed: false }));

        let records = fresh();
        records.save_output(&case.step, b"a.cpp(1): warning C4101\n");
        (records.record(&case.step, std::slice::from_ref(&case.input), &[], later())).unwrap();
        assert_eq!(fresh().check(&case.step), Ok(UpToDate { printed: true }));

        records.forget(&case.step);
        (records.record(&case.step, std::slice::from_ref(&case.input), &[], later())).unwrap();
        let path = state_path(&case.step.output);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\nno-output\n"), "{text}");
        fs::write(&path, text.replace("\nno-output\n", "\n")).unwrap();
        assert_eq!(fresh().check(&case.step), Ok(UpToDate { printed: true }));
    }

    /// A check that rewrites a record, because an input's time moved but
    /// its content did not, keeps whether output was saved: a step that
    /// printed still shows it, and one that did not still opens nothing.
    ///
    /// Mutation: write `no-output` on every rewrite, or on none; this test
    /// fails.
    #[test]
    fn a_rewritten_record_keeps_whether_output_was_saved() {
        for printed in [true, false] {
            let (case, records) = recorded();
            if printed {
                records.save_output(&case.step, b"a.cpp(1): warning C4101\n");
                (records.record(&case.step, std::slice::from_ref(&case.input), &[], later()))
                    .unwrap();
            }
            let before = fs::read_to_string(state_path(&case.step.output)).unwrap();
            set_time(&case.input, 2_000);
            assert_eq!(fresh().check(&case.step), Ok(UpToDate { printed }));
            let after = fs::read_to_string(state_path(&case.step.output)).unwrap();
            assert_ne!(before, after, "{printed}: the record was rewritten");
            assert_eq!(
                fresh().check(&case.step),
                Ok(UpToDate { printed }),
                "{printed}"
            );
        }
    }

    /// `changed_inputs` names the recorded inputs whose content changed or
    /// that are gone, none when nothing changed, and returns `None` for a
    /// step without a record; a time that moved with the same content is no
    /// change (`docs/en/specs/build.md`, "Incremental linking").
    ///
    /// Mutations run, each making this test fail:
    /// - answer an empty list without a record
    /// - compare times instead of content
    /// - leave out an input that cannot be read
    #[test]
    fn changed_inputs_names_what_changed_since_the_record() {
        let (case, _) = recorded();
        assert_eq!(fresh().changed_inputs(&case.step), Some(Vec::new()));
        set_time(&case.input, 2_000);
        assert_eq!(
            fresh().changed_inputs(&case.step),
            Some(Vec::new()),
            "time only"
        );
        fs::write(&case.input, "int edited and longer;").unwrap();
        let changed = fresh().changed_inputs(&case.step).unwrap();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert!(fresh().same_file(&changed[0], &case.input), "{changed:?}");
        fs::remove_file(&case.input).unwrap();
        assert_eq!(
            fresh().changed_inputs(&case.step).map(|c| c.len()),
            Some(1),
            "gone"
        );
        fs::remove_file(state_path(&case.step.output)).unwrap();
        assert_eq!(fresh().changed_inputs(&case.step), None, "no record");
    }

    /// A build judges a file by what it first saw: an edit during the
    /// build is not seen by its later checks.
    ///
    /// Mutation: stat on every call in `meta`; this test fails.
    #[test]
    fn an_edit_during_the_build_waits_for_the_next() {
        let (case, _) = recorded();
        let records = fresh();
        assert!(records.up_to_date(&case.step));
        fs::write(&case.input, "int edited and longer;").unwrap();
        assert!(records.up_to_date(&case.step), "seen as at the start");
        assert!(!fresh().up_to_date(&case.step), "the next build sees it");
    }

    /// A step that ran is recorded only if its inputs still have the time
    /// and size the build first saw: one saved again before the step read
    /// it, even with the same bytes (a save and revert), may have been read
    /// as another version (`docs/en/specs/build.md`, "Deciding what
    /// changed"; #1121). What this build wrote is not stat'ed again, and a
    /// scan that runs nothing stats each input once.
    ///
    /// Mutations, each failing this test:
    /// - compare against the first view instead of a new stat
    /// - leave out the new stat, or its size comparison
    /// - refuse only a newer time
    /// - pass no time, or the first view's, to `refuse` (dated ahead lost)
    /// - keep the first view when the new stat fails
    /// - stat built inputs again too
    /// - stat again on the scan path
    #[test]
    fn a_step_is_recorded_only_on_inputs_as_first_seen() {
        let (case, _) = recorded();
        let records = fresh();
        records.stamp(&case.input).unwrap();
        // The step runs, as `exec` runs it, with its old record forgotten.
        records.forget(&case.step);
        // The same bytes saved again, before the step started.
        set_time(&case.input, 1_500);
        let refused = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(refused.is_err(), "the reverted save is recorded");
        assert!(!fresh().up_to_date(&case.step), "the step must run again");

        // Another size, the time kept.
        let (case, _) = recorded();
        let records = fresh();
        records.stamp(&case.input).unwrap();
        fs::write(&case.input, "int a, longer;").unwrap();
        set_time(&case.input, 1_000);
        let changed = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(changed.is_err(), "a size change is recorded");

        // Gone since the first view.
        let (case, _) = recorded();
        let records = fresh();
        records.stamp(&case.input).unwrap();
        fs::remove_file(&case.input).unwrap();
        let gone = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(gone.is_err(), "a deleted input is recorded");

        // Saved back with an older time, as a copy that keeps times does.
        let (case, _) = recorded();
        let records = fresh();
        records.stamp(&case.input).unwrap();
        set_time(&case.input, 500);
        let older = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(older.is_err(), "an older time is recorded");

        // Saved since the first view with a time ahead of the clock: named,
        // as the warning about it needs.
        let (case, _) = recorded();
        let records = fresh();
        records.stamp(&case.input).unwrap();
        set_time(&case.input, 4_000_000_000);
        let ahead = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(
            matches!(&ahead, Err(NotRecorded::DatedAhead(named)) if named[..] == [case.input.clone()]),
            "{ahead:?}"
        );

        let built = case.input.with_file_name("gen.h");
        fs::write(&built, "int g;").unwrap();
        set_time(&built, 1_000);
        let records = fresh();
        records.stamp(&built).unwrap();
        set_time(&built, 1_200);
        let (other, _) = recorded();
        (records.record(
            &other.step,
            std::slice::from_ref(&other.input),
            &[built],
            later(),
        ))
        .expect("a built input is judged by this build's clock alone");

        // A scan whose record moved (time only) rewrites it with no new stat.
        let (case, _) = recorded();
        set_time(&case.input, 2_000);
        let records = fresh();
        assert!(records.up_to_date(&case.step));
        assert_eq!(records.stat_count(), 1);
    }

    /// `fnv` is FNV-1a with its published offset and prime: names on disk
    /// depend on it (a recipe's build in the cuno home), so it must not
    /// change.
    ///
    /// Mutation: change the offset basis or the prime; this test fails.
    #[test]
    fn fnv_is_fixed_fnv_1a() {
        assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv(b"foobar"), 0x8594_4171_f739_67e8);
    }
    use crate::graph::StepKind;
    use std::ffi::OsString;
    use std::time::{Duration, SystemTime};

    struct Case {
        _root: tempfile::TempDir,
        step: Step,
        input: PathBuf,
    }

    /// A compile of `a.cpp` into `a.obj` that has run and been recorded.
    fn recorded() -> (Case, Records) {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("a.cpp");
        fs::write(&input, "int a;").unwrap();
        set_time(&input, 1_000);
        let output = root.path().join("a.obj");
        fs::write(&output, "obj").unwrap();
        let step = Step {
            package: "app".to_owned(),
            kind: StepKind::Compile {
                source: input.clone(),
            },
            program: "cl.exe".into(),
            args: vec![OsString::from("/c")],
            output,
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
        let records = fresh();
        records
            .record(&step, std::slice::from_ref(&input), &[], later())
            .unwrap();
        (
            Case {
                _root: root,
                step,
                input,
            },
            records,
        )
    }

    /// Another build's records, so nothing is known from this one.
    fn fresh() -> Records {
        Records::new(
            [OsStr::new("19.52"), OsStr::new("C:/inc")],
            &[],
            NameCase::Insensitive,
        )
    }

    /// A file as a compiler spells it, in another case and with other
    /// separators on Windows, through `.` elsewhere, is the file cuno wrote,
    /// as the file system finds it; a file of another name is not.
    ///
    /// Mutation: compare only paths spelled alike, or take two files of one
    /// name for one file; this test fails.
    #[test]
    fn a_file_is_the_same_however_a_compiler_spells_it() {
        let dir = tempfile::tempdir().unwrap();
        let written = dir.path().join("gen").join("Shader.h");
        std::fs::create_dir_all(written.parent().unwrap()).unwrap();
        std::fs::write(&written, "").unwrap();
        // Windows folds case and takes either separator; elsewhere a name in
        // another case is another file, and the path is spelled through `.`.
        let spelled = if cfg!(windows) {
            PathBuf::from(
                written
                    .to_string_lossy()
                    .replace("Shader.h", "shader.h")
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            )
        } else {
            dir.path().join("gen").join(".").join("Shader.h")
        };
        assert!(fresh().same_file(&spelled, &written));
        assert!(!fresh().same_file(&dir.path().join("gen").join("other.h"), &written));
        // A file of the same name elsewhere is another file.
        let elsewhere = dir.path().join("other").join("Shader.h");
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::write(&elsewhere, "").unwrap();
        assert!(!fresh().same_file(&elsewhere, &written));
    }

    /// A start time after every file a test writes.
    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60)
    }

    fn set_time(path: &Path, seconds: u64) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }

    /// Rewrites `path` with other bytes of the same length, keeping its
    /// time: a record only the memory can still answer for.
    fn garble(path: &Path) {
        let meta = fs::metadata(path).unwrap();
        fs::write(path, "x".repeat(meta.len() as usize)).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(meta.modified().unwrap()).unwrap();
    }

    /// One build with the memory in `dir`: checks `steps`, then saves the
    /// memory for them; what each check answered.
    fn remembered_build(dir: &Path, steps: &[&Step]) -> Vec<bool> {
        let records = fresh().remembering(dir);
        let answers = steps.iter().map(|step| records.up_to_date(step)).collect();
        let outputs: Vec<&Path> = steps.iter().map(|step| step.output.as_path()).collect();
        records.save_memory(&outputs);
        answers
    }

    /// A step's record, dated well before the build that read it, is
    /// answered from the memory: a later build finds the step up to date
    /// though the record itself no longer parses, its time and size kept.
    ///
    /// Mutation: always read the per-step record; this test fails.
    #[test]
    fn a_settled_entry_is_used_without_reading_the_record() {
        let (case, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        set_time(&state_path(&case.step.output), 1_000);
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        garble(&state_path(&case.step.output));
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        assert!(!fresh().up_to_date(&case.step));
    }

    /// An entry is not used once its record has another time, another size,
    /// or is gone: the record is read, as without the memory.
    ///
    /// Mutation: use an entry without comparing its witness; this test
    /// fails.
    #[test]
    fn an_entry_whose_record_changed_is_not_used() {
        type Change = fn(&Path);
        let changes: [(&str, Change); 3] = [
            ("time", |state| set_time(state, 3_000)),
            ("size", |state| {
                fs::write(state, "garbled").unwrap();
                set_time(state, 1_000);
            }),
            ("gone", |state| fs::remove_file(state).unwrap()),
        ];
        for (what, change) in changes {
            let (case, _) = recorded();
            let memory = tempfile::tempdir().unwrap();
            let state = state_path(&case.step.output);
            set_time(&state, 1_000);
            assert_eq!(
                remembered_build(memory.path(), &[&case.step]),
                [true],
                "{what}"
            );
            garble(&state);
            change(&state);
            assert_eq!(
                remembered_build(memory.path(), &[&case.step]),
                [false],
                "{what}"
            );
        }
    }

    /// An entry read less than two seconds after its record was written is
    /// not used: on a coarse clock, the record could have been rewritten
    /// within the same tick without its time moving.
    ///
    /// Mutation: use an entry whatever its read time; this test fails.
    #[test]
    fn an_entry_read_within_two_seconds_of_its_record_is_not_used() {
        let (case, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        garble(&state_path(&case.step.output));
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [false]);
    }

    /// An entry answers only for the step's record: the output, the command
    /// and the inputs are still judged as without the memory. A settled
    /// entry that would otherwise be used does not keep a step up to date
    /// once its output is gone, its command changed, or an input changed.
    ///
    /// Mutation: take an entry as the step being up to date; this test
    /// fails.
    #[test]
    fn an_entry_answers_only_for_the_record() {
        type Change = fn(&mut Case);
        let changes: [(&str, Change); 3] = [
            ("output gone", |case| {
                fs::remove_file(&case.step.output).unwrap()
            }),
            ("command", |case| case.step.args.push(OsString::from("/O2"))),
            ("input", |case| {
                fs::write(&case.input, "int changed;").unwrap();
                set_time(&case.input, 4_000);
            }),
        ];
        for (what, change) in changes {
            let (mut case, _) = recorded();
            let memory = tempfile::tempdir().unwrap();
            set_time(&state_path(&case.step.output), 1_000);
            assert_eq!(
                remembered_build(memory.path(), &[&case.step]),
                [true],
                "{what}"
            );
            change(&mut case);
            assert_eq!(
                remembered_build(memory.path(), &[&case.step]),
                [false],
                "{what}"
            );
        }
    }

    /// The `s` line of `output` in the gathered file in `dir`, split.
    fn saved_line(dir: &Path, output: &Path) -> Vec<String> {
        let text = fs::read_to_string(dir.join(memory::FILE)).unwrap();
        let line = (text.lines())
            .find(|l| l.starts_with("s ") && l.ends_with(output.to_str().unwrap()))
            .unwrap_or_else(|| panic!("{text}"));
        line.split(' ').map(str::to_owned).collect()
    }

    /// An entry used unchanged keeps the time its content was first read,
    /// though a later save writes it again: a later read time would claim
    /// the record settled longer than it was known to be.
    ///
    /// Mutation: give a kept entry this build's start; this test fails.
    #[test]
    fn a_used_entry_keeps_its_read_time() {
        let (a, _) = recorded();
        let (b, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        set_time(&state_path(&a.step.output), 1_000);
        assert_eq!(remembered_build(memory.path(), &[&a.step]), [true]);
        let first = saved_line(memory.path(), &a.step.output)[3].clone();
        std::thread::sleep(Duration::from_millis(20));
        // `b`, read for the first time and settled, makes the next build save.
        set_time(&state_path(&b.step.output), 1_000);
        assert_eq!(
            remembered_build(memory.path(), &[&a.step, &b.step]),
            [true, true]
        );
        assert_eq!(saved_line(memory.path(), &a.step.output)[3], first);
    }

    /// A step of the graph that no check answered for (one that ran) is
    /// saved from its own record at the end, but only once that record is
    /// settled and parses.
    ///
    /// Mutations:
    /// - save a step's record before it settled
    /// - save a record that does not parse
    ///
    /// Each makes this test fail.
    #[test]
    fn a_step_that_ran_is_saved_from_its_settled_record() {
        let save = |dir: &Path, case: &Case| {
            fresh()
                .remembering(dir)
                .save_memory(&[case.step.output.as_path()]);
            dir.join(memory::FILE).exists()
        };
        let (fresh_record, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        assert!(!save(memory.path(), &fresh_record));
        let (settled, _) = recorded();
        set_time(&state_path(&settled.step.output), 1_000);
        let unparsed = tempfile::tempdir().unwrap();
        garble(&state_path(&settled.step.output));
        assert!(!save(unparsed.path(), &settled));
        let (good, _) = recorded();
        set_time(&state_path(&good.step.output), 1_000);
        assert!(save(memory.path(), &good));
    }

    /// A gathered file that cannot be read as one, whatever it holds, is
    /// nothing: the build reads the records and is right.
    #[test]
    fn an_unreadable_gathered_file_is_nothing() {
        let contents: [&[u8]; 4] = [
            b"",
            &[0xff, 0xfe, 0, 0x80],
            b"\xef\xbb\xbfcuno-records",
            &[b'x'; 100_000],
        ];
        for content in contents {
            let (case, _) = recorded();
            let memory = tempfile::tempdir().unwrap();
            fs::write(memory.path().join(memory::FILE), content).unwrap();
            assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        }
        let (case, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        fs::create_dir(memory.path().join(memory::FILE)).unwrap();
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
    }

    /// A build right after its record was written gains nothing a later
    /// build could use, so it writes no file: its checks cost what they did
    /// without the memory.
    ///
    /// Mutations:
    /// - keep an entry read before its record settled
    /// - save whether or not an entry was gained
    ///
    /// Each makes this test fail.
    #[test]
    fn nothing_is_saved_before_a_record_settles() {
        let (case, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        assert!(!memory.path().join(memory::FILE).exists());
    }

    /// A save keeps another graph's entries while their record is
    /// unchanged and drops them once it changed; a build whose checks all
    /// used entries unchanged writes nothing.
    ///
    /// Mutations:
    /// - write only this graph's entries
    /// - keep another graph's entry whatever its record became
    /// - save whether or not anything changed
    ///
    /// Each makes this test fail.
    #[test]
    fn a_save_keeps_other_graphs_unchanged_entries() {
        // Records dated in seconds since the epoch, long before any build
        // here starts, so they are settled when read.
        let (a, _) = recorded();
        let (b, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        for case in [&a, &b] {
            set_time(&state_path(&case.step.output), 1_000);
        }
        assert_eq!(
            remembered_build(memory.path(), &[&a.step, &b.step]),
            [true, true]
        );
        // A build of `a` alone: `b`'s entry stays, and is used later.
        assert_eq!(remembered_build(memory.path(), &[&a.step]), [true]);
        // The file dated back: a build that writes nothing leaves that date.
        let file = memory.path().join(memory::FILE);
        set_time(&file, 5_000);
        assert_eq!(remembered_build(memory.path(), &[&a.step]), [true]);
        assert_eq!(
            read_meta(&file).unwrap().modified,
            Duration::from_secs(5_000).as_nanos()
        );
        // `b` is answered from its kept entry: its own record no longer parses.
        garble(&state_path(&b.step.output));
        assert_eq!(remembered_build(memory.path(), &[&b.step]), [true]);
        // `b`'s record changes while a build of `a` alone saves: dropped.
        // A save drops it: one happens when the build of `a` reads a's
        // record again, settled.
        set_time(&state_path(&b.step.output), 2_000);
        set_time(&state_path(&a.step.output), 1_500);
        assert_eq!(remembered_build(memory.path(), &[&a.step]), [true]);
        let saved = fs::read_to_string(&file).unwrap();
        assert!(!saved.contains(b.step.output.to_str().unwrap()), "{saved}");
        assert_eq!(remembered_build(memory.path(), &[&b.step]), [false]);
    }

    /// Without a probe, nothing is remembered: where the probe cannot be
    /// made (a directory stands at its name), the build reads every record
    /// and writes no memory.
    ///
    /// Mutation: open the memory without its start; this test fails.
    #[test]
    fn without_a_probe_nothing_is_remembered() {
        let (case, _) = recorded();
        let memory = tempfile::tempdir().unwrap();
        fs::create_dir(memory.path().join(memory::PROBE)).unwrap();
        assert_eq!(remembered_build(memory.path(), &[&case.step]), [true]);
        assert!(!memory.path().join(memory::FILE).exists());
    }

    /// Nothing changed: the step need not run.
    ///
    /// Mutation: always run; this test fails.
    #[test]
    fn an_unchanged_step_is_up_to_date() {
        let (case, _) = recorded();
        assert!(fresh().up_to_date(&case.step));
    }

    /// A new time with the same bytes is not a change, and the record is
    /// updated to the new time, so the bytes are not read again next time.
    ///
    /// Mutation: judge by time alone, or leave the record as it was; this test
    /// fails.
    #[test]
    fn a_new_time_with_the_same_bytes_is_no_change() {
        let (case, _) = recorded();
        set_time(&case.input, 2_000);
        assert!(fresh().up_to_date(&case.step));
        let record = read(&state_path(&case.step.output)).unwrap();
        assert_eq!(
            record.inputs[0].1.modified,
            Duration::from_secs(2_000).as_nanos()
        );
    }

    /// A file put back with an older time and other bytes of the same size,
    /// as a restore from a backup does, is a change: the record is compared,
    /// not the output's time.
    ///
    /// Mutation: judge by "newer than the output", or skip the hash; this test
    /// fails.
    #[test]
    fn an_older_file_with_other_bytes_is_a_change() {
        let (case, _) = recorded();
        fs::write(&case.input, "int b;").unwrap();
        set_time(&case.input, 500);
        assert!(!fresh().up_to_date(&case.step));
    }

    /// A different size is a change.
    ///
    /// Mutation: compare only times; this test fails.
    #[test]
    fn a_different_size_is_a_change() {
        let (case, _) = recorded();
        fs::write(&case.input, "int a; int b;").unwrap();
        set_time(&case.input, 1_000);
        assert!(!fresh().up_to_date(&case.step));
    }

    /// Another argument, another compiler version or another environment, or
    /// another cuno's record, means the step runs.
    ///
    /// Mutation: ignore the arguments, the identity or the header line; this
    /// test fails.
    #[test]
    fn another_command_or_cuno_is_a_change() {
        let (case, _) = recorded();
        let mut other = case.step.clone();
        other.args.push("/O2".into());
        assert!(!fresh().up_to_date(&other));
        let newer = Records::new(
            [OsStr::new("19.53"), OsStr::new("C:/inc")],
            &[],
            NameCase::Insensitive,
        );
        assert!(!newer.up_to_date(&case.step));
        let sdk = Records::new(
            [OsStr::new("19.52"), OsStr::new("C:/other")],
            &[],
            NameCase::Insensitive,
        );
        assert!(!sdk.up_to_date(&case.step));

        let path = state_path(&case.step.output);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replacen(HEADER, "cuno-state another", 1)).unwrap();
        assert!(!fresh().up_to_date(&case.step));
    }

    /// A missing output or input, a record forgotten before a run, or no
    /// record at all, means the step runs.
    ///
    /// Mutation: trust the record without the output, or keep a record across
    /// a run that then fails; this test fails.
    #[test]
    fn what_is_missing_is_a_change() {
        let (case, _) = recorded();
        fs::remove_file(&case.step.output).unwrap();
        assert!(!fresh().up_to_date(&case.step));

        let (case, records) = recorded();
        records.forget(&case.step);
        assert!(!fresh().up_to_date(&case.step));

        let (case, _) = recorded();
        fs::remove_file(&case.input).unwrap();
        assert!(!fresh().up_to_date(&case.step));
    }

    /// A file a step must write besides its output (a rule's second output,
    /// a shared library's import library) is needed for the step to count
    /// as done: missing, or a directory in its place, the step runs.
    ///
    /// Mutation: leave `also_required` out of the check in `Records::check`;
    /// this test fails.
    #[test]
    fn what_a_step_also_writes_is_needed_for_it_to_be_done() {
        let (case, _) = recorded();
        let also = case.input.with_file_name("a.lib");
        fs::write(&also, "lib").unwrap();
        let step = Step {
            kind: StepKind::Rule {
                input: case.input.clone(),
                also: vec![also.clone()],
                then: Vec::new(),
                beside: false,
                dir: case.input.clone(),
            },
            ..case.step.clone()
        };
        let records = fresh();
        records
            .record(&step, std::slice::from_ref(&case.input), &[], later())
            .unwrap();
        assert!(fresh().up_to_date(&step));
        fs::remove_file(&also).unwrap();
        assert!(!fresh().up_to_date(&step));
        fs::create_dir(&also).unwrap();
        assert!(!fresh().up_to_date(&step));
    }

    /// An input path containing a space, and an input recorded twice, are
    /// read back as they were written.
    ///
    /// Mutation: split the path at a space, or record a duplicate; this test
    /// fails.
    #[test]
    fn paths_with_spaces_are_recorded_once() {
        let (case, records) = recorded();
        let spaced = case.input.with_file_name("inc dir.h");
        fs::write(&spaced, "#pragma once").unwrap();
        records
            .record(
                &case.step,
                &[case.input.clone(), spaced.clone(), spaced.clone()],
                &[],
                later(),
            )
            .unwrap();
        let record = read(&state_path(&case.step.output)).unwrap();
        let paths: Vec<&PathBuf> = record.inputs.iter().map(|(p, _)| p).collect();
        assert_eq!(paths, [&case.input, &spaced]);
        assert!(fresh().up_to_date(&case.step));
    }

    /// An input modified after the step started may or may not be what the
    /// compiler read. Seen first by the step's own record, it is refused;
    /// seen earlier in the build, the record keeps the earlier stamp. Either
    /// way the next build runs the step.
    ///
    /// Mutations:
    /// - record whatever the inputs are when the step ends
    /// - hash the file as it is now under the earlier time and size
    ///
    /// Each makes this test fail.
    #[test]
    fn an_input_changed_while_the_step_ran_runs_again_next_build() {
        // Not seen before the record: refused.
        let (case, _) = recorded();
        let records = fresh();
        records.forget(&case.step);
        let started = SystemTime::now() - Duration::from_secs(60);
        fs::write(&case.input, "int edited;").unwrap();
        assert!(
            records
                .record(&case.step, std::slice::from_ref(&case.input), &[], started)
                .is_err()
        );
        assert!(!state_path(&case.step.output).exists());
        assert!(!fresh().up_to_date(&case.step));
        // Seen and hashed before the edit, as a check would: the record
        // holds the stamp from before the edit.
        let (case, records) = recorded();
        assert!(records.up_to_date(&case.step));
        fs::write(&case.input, "int edited;").unwrap();
        let _ = records.record(&case.step, std::slice::from_ref(&case.input), &[], later());
        assert!(!fresh().up_to_date(&case.step));
        // Seen but not hashed before the edit: no hash for the old time.
        let (case, _) = recorded();
        let records = fresh();
        records.meta(&case.input).unwrap();
        fs::write(&case.input, "int edited;").unwrap();
        assert!(
            records
                .record(&case.step, std::slice::from_ref(&case.input), &[], later())
                .is_err()
        );
    }

    /// Without a start probe, the start is cuno's own clock: an input whose
    /// time is at the start, or within two seconds before it, may have been
    /// saved after the start under a coarser clock, so the step is left
    /// unrecorded; one older than that is recorded.
    ///
    /// Mutations:
    /// - refuse only an input later than the start
    /// - drop the margin
    /// - widen it past two seconds
    /// - refuse every input
    ///
    /// Each makes this test fail.
    #[test]
    fn an_input_saved_just_before_the_step_is_not_recorded() {
        let (case, _) = recorded();
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        let at = |time: SystemTime| {
            fs::File::options()
                .write(true)
                .open(&case.input)
                .unwrap()
                .set_modified(time)
                .unwrap();
            // Each time is another build's view of the file.
            fresh()
                .record(&case.step, std::slice::from_ref(&case.input), &[], started)
                .is_ok()
        };
        assert!(!at(started), "at the start");
        assert!(!at(started - Duration::from_secs(1)), "1 s before");
        assert!(!at(started - Duration::from_millis(1_999)), "just within");
        assert!(
            !at(started - Duration::from_secs(2)),
            "exactly two seconds before"
        );
        assert!(at(started - Duration::from_millis(2_001)), "just outside");
        assert!(at(started - Duration::from_secs(3)), "3 s before");
    }

    /// With a start probe, an input is judged against the probe's time,
    /// both stamped by the file system's clock: one with a time finer than a
    /// second is recorded when it is before the probe, however shortly, and
    /// not when it is at or after it. A whole-second time may have been cut
    /// down by a coarse clock, so it is not recorded from two seconds before
    /// the probe on (`docs/en/specs/build.md`, "Deciding what changed").
    ///
    /// Mutations:
    /// - judge by cuno's clock less two seconds, ignoring the probe
    /// - drop the whole-second margin
    /// - refuse only an input later than the probe or the margin (`>` for
    ///   `>=`)
    ///
    /// Each makes this test fail.
    #[test]
    fn an_input_is_judged_against_the_start_probe() {
        let probe = UNIX_EPOCH + Duration::from_millis(10_000_500);
        let ms = Duration::from_millis;
        let whole = |s: u64| UNIX_EPOCH + Duration::from_secs(s);
        let recorded = judged(probe, probe);
        assert!(recorded(probe - ms(1)), "fine, just before the probe");
        assert!(recorded(probe - ms(1_250)), "fine, 1.25 s before the probe");
        assert!(!recorded(probe), "fine, at the probe");
        assert!(!recorded(probe + ms(1)), "fine, after the probe");
        assert!(!recorded(whole(10_000)), "whole, 0.5 s before");
        assert!(!recorded(whole(9_999)), "whole, 1.5 s before");
        assert!(recorded(whole(9_998)), "whole, 2.5 s before");
        // A probe on a whole second: two seconds before it is within.
        let recorded = judged(whole(10_000), whole(10_000));
        assert!(!recorded(whole(9_998)), "whole, exactly 2 s before");
        assert!(recorded(whole(9_997)), "whole, 3 s before");
    }

    /// A probe is bounded by cuno's clock: on an output volume whose clock
    /// runs ahead, an input edited after cuno's start is still taken as
    /// during the step, and on one whose clock runs 2 s or more behind, the
    /// probe is not used, so inputs are not refused on every build
    /// (`docs/en/specs/build.md`, "Deciding what changed").
    ///
    /// Mutations:
    /// - judge against the probe alone, ignoring cuno's clock
    /// - use a probe however far behind cuno's clock
    ///
    /// Each makes this test fail.
    #[test]
    fn a_start_probe_is_bounded_by_cuno_s_clock() {
        let start = UNIX_EPOCH + Duration::from_millis(10_000_500);
        let ms = Duration::from_millis;
        let ahead = judged(start, start + Duration::from_secs(60));
        assert!(!ahead(start + ms(1)), "edited after the start");
        assert!(ahead(start - ms(1)), "saved before the start");
        let behind = judged(start, start - Duration::from_secs(3_600));
        assert!(behind(start - Duration::from_secs(600)), "10 min old");
        assert!(!behind(start - ms(1_500)), "within the margin");
    }

    /// Whether a step started at `process` on cuno's clock, with a probe at
    /// `probe`, is recorded with its one input modified at a given time.
    fn judged(process: SystemTime, probe: SystemTime) -> impl Fn(SystemTime) -> bool {
        let (case, _) = recorded();
        let started = Started {
            process,
            probe: Some(probe.duration_since(UNIX_EPOCH).unwrap().as_nanos()),
        };
        move |time: SystemTime| {
            // The whole case, its directory included, not only the fields
            // used below.
            let case = &case;
            fs::File::options()
                .write(true)
                .open(&case.input)
                .unwrap()
                .set_modified(time)
                .unwrap();
            fresh()
                .record(&case.step, std::slice::from_ref(&case.input), &[], started)
                .is_ok()
        }
    }

    /// What this build made before the step started (a link's objects) has
    /// no margin: written moments before, it is recorded, while the same
    /// time on one of the step's own inputs is refused. It is judged by
    /// cuno's clock even when a start probe was made.
    ///
    /// Mutations:
    /// - give the outputs of earlier steps the margin, or none to the step's
    ///   own inputs
    /// - accept an output stamped at the start itself
    /// - judge the outputs of earlier steps against the probe
    ///
    /// Each makes this test fail.
    #[test]
    fn what_the_build_made_before_the_step_has_no_margin() {
        let (case, _) = recorded();
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        fs::File::options()
            .write(true)
            .open(&case.input)
            .unwrap()
            .set_modified(started - Duration::from_millis(500))
            .unwrap();
        let input = std::slice::from_ref(&case.input);
        assert!(fresh().record(&case.step, &[], input, started).is_ok());
        assert!(fresh().record(&case.step, input, &[], started).is_err());
        // Written at the start itself, it may be after the start: refused.
        fs::File::options()
            .write(true)
            .open(&case.input)
            .unwrap()
            .set_modified(started)
            .unwrap();
        assert!(fresh().record(&case.step, &[], input, started).is_err());
        // With a probe a second before cuno's clock, an output written half
        // a second before the start is still recorded.
        fs::File::options()
            .write(true)
            .open(&case.input)
            .unwrap()
            .set_modified(started - Duration::from_millis(500))
            .unwrap();
        let probed = Started {
            process: started,
            probe: Some(
                (started - Duration::from_secs(1))
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
            ),
        };
        assert!(fresh().record(&case.step, &[], input, probed).is_ok());
    }

    /// The start probe is `<output>.cuno-start`, beside the record and the
    /// saved output, which it must not replace (`docs/en/specs/build.md`,
    /// "Deciding what changed").
    ///
    /// Mutation: name the probe as one of the other files; this test fails.
    #[test]
    fn the_start_probe_is_named_beside_the_records() {
        let [state, printed, probe] = kept_beside(Path::new("obj/a.obj"));
        assert_eq!(state, Path::new("obj/a.obj.cuno-state"));
        assert_eq!(printed, Path::new("obj/a.obj.cuno-output"));
        assert_eq!(probe, Path::new("obj/a.obj.cuno-start"));
    }

    /// A record cut short, as when cuno is stopped while writing it, is not
    /// trusted, whatever inputs it still holds.
    ///
    /// Mutation: drop the end line, or accept a record whose count differs;
    /// this test fails.
    #[test]
    fn a_record_cut_short_is_none() {
        let (case, records) = recorded();
        let header = case.input.with_file_name("a.h");
        fs::write(&header, "#define A 1").unwrap();
        records
            .record(
                &case.step,
                &[case.input.clone(), header.clone()],
                &[],
                later(),
            )
            .unwrap();
        let path = state_path(&case.step.output);
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.last(), Some(&"end 2"));
        fs::write(&path, format!("{}\n", lines[..3].join("\n"))).unwrap();
        assert!(!fresh().up_to_date(&case.step));
        fs::write(&path, format!("{}\nend 2\n", lines[..3].join("\n"))).unwrap();
        assert!(!fresh().up_to_date(&case.step));
    }

    /// A file kept beside an output is written to a partial file made new:
    /// a hard link a project put at that name, to a file outside the
    /// project, is not written through, and the file still lands.
    ///
    /// Mutation: write the partial file with `fs::write`, without removing
    /// what is there first; this test fails.
    #[test]
    fn the_partial_file_is_made_new() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let theirs = outside.path().join("theirs.txt");
        fs::write(&theirs, "theirs").unwrap();
        let partial = partial_name(root.path(), 0);
        fs::hard_link(&theirs, &partial).unwrap();
        let record = root.path().join("a.obj.cuno-state");
        write_new(&partial, &record, b"record").unwrap();
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(&record).unwrap(), "record");
        assert!(!partial.exists());
    }

    /// What a step printed is kept through a partial file too: a hard
    /// link a project put at `<output>.cuno-output`, to a file outside the
    /// project, is replaced rather than written through.
    ///
    /// Mutation: write `<output>.cuno-output` with `fs::write`; this test
    /// fails.
    #[test]
    fn printed_output_is_not_written_through_a_link() {
        let (case, records) = recorded();
        let outside = tempfile::tempdir().unwrap();
        let theirs = outside.path().join("theirs.txt");
        fs::write(&theirs, "theirs").unwrap();
        fs::hard_link(&theirs, output_path(&case.step.output)).unwrap();
        records.save_output(&case.step, b"warning: x");
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
        assert_eq!(records.saved_output(&case.step), b"warning: x");
    }

    /// Each write gets a partial file of its own, in the directory of the
    /// file it is for: the record and the printed output of one step,
    /// written one after the other, never share one.
    ///
    /// Mutation: use the same number for every write, or put the partial
    /// file anywhere but beside its file; this test fails.
    #[test]
    fn each_write_has_its_own_partial_file_beside_its_file() {
        let dir = Path::new(r"C:/t/debug");
        let state = next_partial(&dir.join("a.obj.cuno-state"));
        let output = next_partial(&dir.join("a.obj.cuno-output"));
        assert_ne!(state, output);
        assert_eq!(state.parent(), Some(dir));
        assert_eq!(output.parent(), Some(dir));
    }

    /// A write that fails, here because a directory stands at the kept
    /// file's name, leaves no partial file behind.
    ///
    /// Mutation: keep the partial file when the rename fails; this test
    /// fails.
    #[test]
    fn a_failed_write_leaves_no_partial_file() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("a.obj.cuno-state");
        fs::create_dir(&record).unwrap();
        assert!(write_new(&partial_name(root.path(), 0), &record, b"record").is_err());
        let names: Vec<_> = fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [OsString::from("a.obj.cuno-state")]);
    }

    /// A partial file is named after this process, so concurrent builds
    /// never share one, and is placed in the directory it is given. The
    /// longest name is measured beside the output, with the most digits.
    ///
    /// Mutation: leave the process id out of the name, or measure the
    /// longest name somewhere else; this test fails.
    #[test]
    fn a_partial_file_is_named_after_the_process() {
        let dir = Path::new(r"C:\t\debug");
        assert_eq!(
            partial_name(dir, 5),
            dir.join(format!(".cuno-partial-{}-5", std::process::id()))
        );
        assert_eq!(
            longest_partial(&dir.join("a.exe")),
            dir.join(".cuno-partial-4294967295-18446744073709551615")
        );
    }

    /// Another program with the same arguments is another command, and the
    /// parts of a command are kept distinct: `/Da` then `b` is not `/Dab`.
    ///
    /// Mutation: leave the program out of the command, or join the parts
    /// without their lengths; this test fails.
    #[test]
    fn the_program_and_each_part_identify_the_command() {
        let (case, _) = recorded();
        let mut other = case.step.clone();
        other.program = "C:/other/cl.exe".into();
        assert!(!fresh().up_to_date(&other));

        let split = Step {
            args: vec!["/Da".into(), "b".into()],
            ..case.step.clone()
        };
        let joined = Step {
            args: vec!["/Dab".into()],
            ..case.step.clone()
        };
        assert_ne!(fresh().command(&split), fresh().command(&joined));
        let a = Records::new(
            [OsStr::new("ab"), OsStr::new("c")],
            &[],
            NameCase::Insensitive,
        );
        let b = Records::new(
            [OsStr::new("a"), OsStr::new("bc")],
            &[],
            NameCase::Insensitive,
        );
        assert_ne!(a.command(&case.step), b.command(&case.step));
    }

    /// Every command of a rule is part of its identity: the same words split
    /// into commands differently (`p a then q` as one command, or `p a` then
    /// `q`; an argument moved to be the next command's), and a later
    /// command's program alone, make a different command (`build.md`, "Custom rules",
    /// "Deciding what changed").
    ///
    /// Mutation: mark a later command with a word instead of counting the
    /// arguments; leave a later command's program out; this test fails.
    #[test]
    fn a_rule_s_commands_identify_it_however_they_are_split() {
        let (case, _) = recorded();
        let rule = |args: &[&str], then: Vec<(&str, Vec<&str>)>| Step {
            kind: StepKind::Rule {
                input: case.input.clone(),
                also: Vec::new(),
                then: (then.into_iter())
                    .map(|(p, a)| {
                        (
                            PathBuf::from(p),
                            a.into_iter().map(OsString::from).collect(),
                        )
                    })
                    .collect(),
                beside: false,
                dir: case.input.clone(),
            },
            program: PathBuf::from("p"),
            args: args.iter().map(OsString::from).collect(),
            dependency: Vec::new(),
            ..case.step.clone()
        };
        let records = fresh();
        let one = rule(&["a", "then", "q"], Vec::new());
        let two = rule(&["a"], vec![("q", Vec::new())]);
        assert_ne!(records.command(&one), records.command(&two));
        let moved = rule(&["a", "b"], vec![("q", Vec::new())]);
        let other = rule(&["a"], vec![("b", vec!["q"])]);
        assert_ne!(records.command(&moved), records.command(&other));
        // Counted, not only marked: `a 1 q` alone, and `a` then `q`.
        let counted = rule(&["a", "1", "q"], Vec::new());
        assert_ne!(records.command(&counted), records.command(&two));
        let program = rule(&["a"], vec![("r", Vec::new())]);
        assert_ne!(records.command(&two), records.command(&program));
    }

    /// An input whose time and size match the record is not read again: a
    /// change that keeps both is the one miss the spec accepts, and this
    /// test shows the bytes are not hashed on every build.
    ///
    /// Mutation: hash every input every time, or ignore what the record
    /// holds for it; this test fails.
    #[test]
    fn a_matching_time_and_size_is_not_read_again() {
        let (case, _) = recorded();
        fs::write(&case.input, "int b;").unwrap();
        set_time(&case.input, 1_000);
        assert!(fresh().up_to_date(&case.step));
    }

    /// The names a file is looked for by depend on the step's searched
    /// directories: two steps of one build reading the same header
    /// through different directories each look for its name as they
    /// would find it.
    ///
    /// Mutation: key the remembered names by the file alone (a constant
    /// in place of the searched directories' hash); this test fails.
    #[test]
    fn a_file_s_names_follow_each_step_s_search() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let compile = || StepKind::Compile {
            source: root.join("src/a.cpp"),
        };
        let through_inc = searching(compile(), root, &["inc/sub/x.h"], &["early", "inc"]);
        let through_sub = searching(compile(), root, &["inc/sub/x.h"], &["early", "inc/sub"]);
        fs::write(root.join("early/x.h"), "earlier").unwrap();
        let read = [root.join("inc/sub/x.h")];
        let records = fresh();
        // Seen as `sub/x.h` first, which `early` does not hold.
        assert!(records.found_elsewhere(&through_inc, &read).is_empty());
        // Seen as `x.h`, which `early` now holds and comes first.
        assert_eq!(
            records.found_elsewhere(&through_sub, &read),
            BTreeSet::from([root.join("early").join("x.h")])
        );
    }

    /// A user's include directory under the compiler's prefix, such as a
    /// Homebrew library's beside Homebrew's GCC, is looked in like any
    /// other: a header newly placed there, earlier on the search path than
    /// the one read, makes the compile run again. Only the directories the
    /// planner gives are the compiler's own (`docs/en/specs/build.md`,
    /// "Deciding what changed").
    ///
    /// Mutation: take everything where the compiler is installed as the
    /// compiler's own again; this test fails.
    #[test]
    fn an_include_directory_under_the_compiler_s_prefix_is_looked_in() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut step = searching(
            StepKind::Compile {
                source: root.join("src/a.cpp"),
            },
            root,
            &["src/a.cpp", "lib/include/x.h"],
            &["brew/opt/sdl/include", "lib/include"],
        );
        step.program = root.join("brew/bin/gcc-14");
        let read = [root.join("src/a.cpp"), root.join("lib/include/x.h")];
        let records = || fresh().installed_in(Some(&root.join("brew")));
        records().record(&step, &read, &[], later()).unwrap();
        assert!(records().up_to_date(&step));
        fs::write(root.join("brew/opt/sdl/include/x.h"), "earlier").unwrap();
        assert!(!records().up_to_date(&step));
    }

    /// A header the compiler found by a search of its own, outside every
    /// directory named and the compiler's listed ones but where it is
    /// installed, such as libc++'s for a Linux Clang given
    /// `-stdlib=libc++`, is looked for by its file name: one created in
    /// `include-dirs` makes the compile run again (`docs/en/specs/build.md`,
    /// "Deciding what changed").
    ///
    /// Mutation: give no name to a header under where the compiler is
    /// installed; this test fails.
    #[test]
    fn a_header_the_compiler_found_where_it_is_installed_is_looked_for() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut step = searching(
            StepKind::Compile {
                source: root.join("src/a.cpp"),
            },
            root,
            &["src/a.cpp", "llvm/include/c++/v1/vector"],
            &["inc"],
        );
        step.program = root.join("llvm/bin/clang");
        let read = [
            root.join("src/a.cpp"),
            root.join("llvm/include/c++/v1/vector"),
        ];
        let records = || {
            Records::new(
                [OsStr::new("18.1.3")],
                &[root.join("llvm/lib/clang/18/include")],
                NameCase::Insensitive,
            )
            .installed_in(Some(&root.join("llvm")))
        };
        records().record(&step, &read, &[], later()).unwrap();
        assert!(records().up_to_date(&step));
        fs::write(root.join("inc/vector"), "shadow").unwrap();
        assert!(!records().up_to_date(&step));
    }

    /// An edit during a build that keeps the file's size but not its time
    /// leaves no hash for the stamp the build first saw.
    ///
    /// Mutation: compare only the sizes after reading; this test fails.
    #[test]
    fn a_same_size_edit_after_the_first_stat_is_not_hashed_as_the_old() {
        let (case, _) = recorded();
        let records = fresh();
        records.meta(&case.input).unwrap();
        fs::write(&case.input, "int b;").unwrap();
        set_time(&case.input, 2_000);
        assert!(records.stamp(&case.input).is_err());
    }

    /// Two compiles with the same search that read one header from
    /// directories of their own look in different places: a same-named file
    /// in one compile's directory is found for that compile alone, though
    /// what each finds is shared with compiles like it (#1017).
    ///
    /// Mutation: share what a file finds by search alone, not by the places
    /// looked in; this test fails.
    #[test]
    fn compiles_looking_in_other_places_do_not_share_what_they_find() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let compile = |source: &str| StepKind::Compile {
            source: root.join(source),
        };
        let here = searching(
            compile("src/a.cpp"),
            root,
            &["src/a.cpp", "inc/x.h"],
            &["inc"],
        );
        let there = searching(
            compile("other/b.cpp"),
            root,
            &["other/b.cpp", "inc/x.h"],
            &["inc"],
        );
        fs::write(root.join("src/x.h"), "beside a.cpp").unwrap();
        let records = fresh();
        let found = |step: &Step, source: &str| {
            records.found_elsewhere(step, &[root.join(source), root.join("inc/x.h")])
        };
        assert_eq!(
            found(&here, "src/a.cpp"),
            BTreeSet::from([root.join("src").join("x.h")])
        );
        assert!(found(&there, "other/b.cpp").is_empty());
    }

    /// What a file read could be found as is worked out once for the
    /// compiles that share a search and places, not once per compile, in
    /// whatever order each met the directories it read from (#1017).
    ///
    /// Mutations:
    /// - work it out for each compile
    /// - key the places by the directories in the order they were met
    ///
    /// Each makes this test fail.
    #[test]
    fn what_a_file_finds_is_worked_out_once_for_compiles_alike() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let compile = |source: &str| StepKind::Compile {
            source: root.join(source),
        };
        let files = ["src/a.cpp", "src/b.cpp", "inc/x.h", "inc/y.h"];
        let a = searching(compile("src/a.cpp"), root, &files, &["inc"]);
        let b = searching(compile("src/b.cpp"), root, &files, &["inc"]);
        let records = fresh();
        let a_read = [
            root.join("src/a.cpp"),
            root.join("inc/x.h"),
            root.join("inc/y.h"),
        ];
        // The same directories, met in another order.
        let b_read = [
            root.join("inc/x.h"),
            root.join("src/b.cpp"),
            root.join("inc/y.h"),
        ];
        records.found_elsewhere(&a, &a_read);
        records.found_elsewhere(&b, &b_read);
        // a.cpp, b.cpp, x.h and y.h, each once.
        assert_eq!(records.worked_out_count(), 4);
    }

    /// A header placed from its directory's listing is where resolving its
    /// whole path leads. A name its directory holds only under another
    /// spelling, which cuno's folding may wrongly match (`ς` and `σ` are two
    /// files on NTFS), is resolved whole (#1017).
    ///
    /// Mutation: take a listed name that matches only once folded; this
    /// test fails.
    #[cfg(windows)]
    #[test]
    fn a_header_placed_from_its_listing_is_where_its_path_leads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("inc")).unwrap();
        fs::write(root.join("inc").join("σ.h"), "").unwrap();
        let records = fresh();
        for name in ["σ.h", "ς.h"] {
            let path = root.join("inc").join(name);
            let placed = records.file_place(&path);
            assert!(
                placed.same(&Place::of(&path, NameCase::Insensitive)),
                "{name}"
            );
        }
    }

    /// A header that is a link is placed where it leads, not from its
    /// directory's listing (#1017).
    ///
    /// Mutation: place a listed link as a file; this test fails.
    #[cfg(unix)]
    #[test]
    fn a_linked_header_is_placed_where_it_leads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("inc")).unwrap();
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("real").join("x.h"), "").unwrap();
        std::os::unix::fs::symlink(root.join("real").join("x.h"), root.join("inc").join("x.h"))
            .unwrap();
        let records = fresh();
        let placed = records.file_place(&root.join("inc").join("x.h"));
        assert!(placed.same(&Place::of(
            &root.join("real").join("x.h"),
            NameCase::Sensitive
        )));
    }

    /// A step over `files`, written and dated long ago, that searches
    /// `searched`.
    fn searching(kind: StepKind, root: &Path, files: &[&str], searched: &[&str]) -> Step {
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, file).unwrap();
            set_time(&path, 1_000);
        }
        for dir in searched {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let output = root.join("out");
        fs::write(&output, "out").unwrap();
        Step {
            package: "app".to_owned(),
            kind,
            program: "cl.exe".into(),
            args: Vec::new(),
            output,
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: searched.iter().map(|dir| root.join(dir)).collect(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        }
    }

    /// Each way a step's record no longer holds is named for what it is:
    /// the reason `-v` shows (`docs/en/specs/build.md`, "Deciding what
    /// changed").
    ///
    /// Mutation: return another reason from any branch of `check`, or call
    /// a file that is there but changed during the build unreadable; this
    /// test fails.
    #[test]
    fn each_reason_a_step_runs_is_named() {
        let (case, records) = recorded();
        records.forget(&case.step);
        assert_eq!(fresh().check(&case.step), Err(Stale::NoRecord));

        let (case, _) = recorded();
        let mut other = case.step.clone();
        other.args.push("/O2".into());
        assert_eq!(fresh().check(&other), Err(Stale::CommandChanged));

        let (case, _) = recorded();
        fs::remove_file(&case.step.output).unwrap();
        assert_eq!(
            fresh().check(&case.step),
            Err(Stale::Missing(case.step.output.clone()))
        );

        let (case, _) = recorded();
        fs::write(&case.input, "int b;").unwrap();
        assert_eq!(
            fresh().check(&case.step),
            Err(Stale::Changed(case.input.clone()))
        );

        let (case, _) = recorded();
        fs::remove_file(&case.input).unwrap();
        assert_eq!(
            fresh().check(&case.step),
            Err(Stale::Unreadable(case.input.clone()))
        );

        // A file that changed after this build first saw it is there to be
        // read: a change, not a file that cannot be read.
        let (case, _) = recorded();
        let records = fresh();
        set_time(&case.input, 2_000);
        records.meta(&case.input).unwrap();
        fs::write(&case.input, "int b; // longer").unwrap();
        assert_eq!(
            records.check(&case.step),
            Err(Stale::Changed(case.input.clone()))
        );

        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut step = searching(
            StepKind::Link { bin: "app".into() },
            root,
            &["second/x.lib"],
            &["first", "second"],
        );
        step.reads = vec![root.join("second/x.lib")];
        step.looked_for = vec!["x.lib".into()];
        fresh()
            .record(&step, &[root.join("second/x.lib")], &[], later())
            .unwrap();
        fs::write(root.join("first/x.lib"), "new").unwrap();
        assert_eq!(
            fresh().check(&step),
            Err(Stale::Appeared(root.join("first/x.lib")))
        );
    }

    /// A library the link read is the one its `lib-dirs` hold however each
    /// is spelled (a `..` part, and on Windows another case or separator),
    /// so it is not taken for a same-named file found elsewhere: identity
    /// is the records' numbering alone (#1085).
    ///
    /// Mutation: compare the link's `reads` with what is found by raw path
    /// again; this test fails.
    #[test]
    fn one_library_spelled_two_ways_is_one_file() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut step = searching(
            StepKind::Link { bin: "app".into() },
            root,
            &["second/x.lib"],
            &["second"],
        );
        step.looked_for = vec!["x.lib".into()];
        fs::create_dir_all(root.join("first")).unwrap();
        let mut spellings = vec![root.join("first/../second/x.lib")];
        if cfg!(windows) {
            spellings.push(root.join("SECOND\\X.LIB"));
        }
        for read in spellings {
            step.reads = vec![read.clone()];
            let found = fresh().found_elsewhere(&step, std::slice::from_ref(&read));
            assert!(found.is_empty(), "{}: {found:?}", read.display());
        }
    }

    /// A same-named file a record names as present, in a spelling other
    /// than the one the search finds it by now (a `..` part), is still
    /// present: the step is up to date (#1085).
    ///
    /// Mutation: compare present places by their raw spelling; this test
    /// fails.
    #[test]
    fn a_present_file_spelled_another_way_is_still_present() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut step = searching(
            StepKind::Link { bin: "app".into() },
            root,
            &["first/x.lib", "second/x.lib"],
            &["first", "second"],
        );
        step.reads = vec![root.join("second/x.lib")];
        step.looked_for = vec!["x.lib".into()];
        let read = [root.join("second/x.lib")];
        fresh().record(&step, &read, &[], later()).unwrap();
        assert!(fresh().up_to_date(&step));
        let path = state_path(&step.output);
        let text = fs::read_to_string(&path).unwrap();
        let written = format!("present {}", root.join("first").join("x.lib").display());
        let respelled = format!(
            "present {}",
            root.join("second")
                .join("..")
                .join("first")
                .join("x.lib")
                .display()
        );
        assert!(text.contains(&written), "{text}");
        fs::write(&path, text.replace(&written, &respelled)).unwrap();
        assert_eq!(fresh().check(&step).map(|_| ()), Ok(()));
    }

    /// A junction made earlier in the search to a directory whose same-named
    /// file is present is a new place, seen though it leads to that file:
    /// places are compared without following links (#1085).
    ///
    /// Mutation: compare `present` by the file a path resolves to; this
    /// test fails on Windows.
    #[cfg(windows)]
    #[test]
    fn a_junction_to_a_present_file_earlier_in_the_search_is_seen() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let source = root.join("src/a.cpp");
        let step = searching(
            StepKind::Compile { source },
            root,
            &["src/a.cpp", "second/cfg.h", "third/cfg.h"],
            &["first", "second", "third"],
        );
        let read = [root.join("src/a.cpp"), root.join("second/cfg.h")];
        fresh().record(&step, &read, &[], later()).unwrap();
        assert!(fresh().up_to_date(&step));
        fs::remove_dir(root.join("first")).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(root.join("first"))
            .arg(root.join("third"))
            .output()
            .unwrap();
        assert!(made.status.success());
        assert_eq!(
            fresh().check(&step).map(|_| ()),
            Err(Stale::Appeared(root.join("first").join("cfg.h")))
        );
    }

    /// A library created in an earlier `lib-dirs` directory than the one
    /// the link read makes the link run again, and so does one created in
    /// `lib-dirs` for a library the link took from the system; an object
    /// it waited for is not looked for there.
    ///
    /// Mutation: leave links out of the search for same-named files, look
    /// only for the libraries found in `lib-dirs`, or look for what the
    /// link read rather than for its libraries; this test fails.
    #[test]
    fn a_library_created_ahead_in_lib_dirs_relinks() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let link = StepKind::Link { bin: "app".into() };
        let mut step = searching(
            link,
            root,
            &["second/x.lib", "obj/a.obj"],
            &["first", "second"],
        );
        step.reads = vec![root.join("second/x.lib")];
        step.looked_for = vec!["x.lib".into(), "version.lib".into()];
        let read = [root.join("second/x.lib"), root.join("obj/a.obj")];
        fresh().record(&step, &read, &[], later()).unwrap();
        fs::write(root.join("first/a.obj"), "unrelated").unwrap();
        assert!(fresh().up_to_date(&step));
        fs::write(root.join("first/x.lib"), "new").unwrap();
        assert!(!fresh().up_to_date(&step));
        fs::remove_file(root.join("first/x.lib")).unwrap();
        assert!(fresh().up_to_date(&step));
        fs::write(root.join("second/version.lib"), "shadow").unwrap();
        assert!(!fresh().up_to_date(&step));
    }

    /// A header created beside a file the compile read, in a directory it
    /// does not search by name, can be found first by an `#include "..."`
    /// there, so the step runs again; nothing is looked for in the
    /// compiler's own directories, which the planner gives, and a header
    /// that ships with the compiler is looked for by its path from them. A
    /// check is judged the same way as a compile.
    ///
    /// Mutations:
    /// - leave the directories of the files read out of the places looked in
    /// - look in the compiler's own directories
    /// - name no header from the compiler's own directories
    /// - judge a check without looking
    ///
    /// Each makes this test fail.
    #[test]
    fn a_header_is_looked_for_beside_what_read_it_but_not_in_the_compiler() {
        for kind in ["compile", "check"] {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let source = root.join("src/a.cpp");
            let step_kind = match kind {
                "compile" => StepKind::Compile { source },
                _ => StepKind::Check { source },
            };
            let mut step = searching(
                step_kind,
                root,
                &["src/a.cpp", "inc/x.h", "lib/y.h", "llvm/lib/clang/stddef.h"],
                &["inc"],
            );
            step.program = root.join("llvm/bin/clang.exe");
            let read = [
                root.join("src/a.cpp"),
                root.join("inc/x.h"),
                root.join("lib/y.h"),
                root.join("llvm/lib/clang/stddef.h"),
            ];
            // The headers Clang ships with, as the planner gives them.
            let records = || {
                Records::new(
                    [OsStr::new("22.1.8")],
                    &[root.join("llvm/lib/clang")],
                    NameCase::Insensitive,
                )
            };
            records().record(&step, &read, &[], later()).unwrap();
            assert!(records().up_to_date(&step), "{kind}");
            fs::write(root.join("llvm/lib/clang/x.h"), "own").unwrap();
            assert!(records().up_to_date(&step), "{kind}");
            fs::write(root.join("lib/x.h"), "beside").unwrap();
            assert!(!records().up_to_date(&step), "{kind}");
            fs::remove_file(root.join("lib/x.h")).unwrap();
            fs::write(root.join("inc/stddef.h"), "shadow").unwrap();
            assert!(!records().up_to_date(&step), "{kind}");
        }
    }

    /// What was present when a step was recorded is kept in its record as
    /// `present` lines before the end line, which counts only the inputs,
    /// and read back as present.
    ///
    /// Mutation: write no `present` line, read none back, or count them in
    /// the end line; this test fails.
    #[test]
    fn a_record_keeps_what_was_present() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let source = root.join("src/a.cpp");
        let step = searching(
            StepKind::Compile { source },
            root,
            &["src/a.cpp", "a/cfg.h", "b/cfg.h"],
            &["a", "b"],
        );
        let read = [root.join("src/a.cpp"), root.join("a/cfg.h")];
        fresh().record(&step, &read, &[], later()).unwrap();
        let text = fs::read_to_string(state_path(&step.output)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[lines.len() - 3],
            format!("present {}", root.join("b").join("cfg.h").display())
        );
        // The step printed nothing (`a_record_says_whether_its_step_printed`).
        assert_eq!(lines[lines.len() - 2], "no-output");
        assert_eq!(lines[lines.len() - 1], "end 2");
        let record = super::read(&state_path(&step.output)).unwrap();
        assert_eq!(
            record.present,
            BTreeSet::from([root.join("b").join("cfg.h")])
        );
    }

    /// A same-named file saved after the step started is not taken as one
    /// that was there before: the step is left unrecorded, as for an input.
    ///
    /// Mutation: record whatever is found when the step ends; this test
    /// fails.
    #[test]
    fn a_header_created_while_the_step_ran_is_not_taken_as_there_before() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let source = root.join("src/a.cpp");
        let step = searching(
            StepKind::Compile { source },
            root,
            &["src/a.cpp", "second/x.h"],
            &["first", "second"],
        );
        let read = [root.join("src/a.cpp"), root.join("second/x.h")];
        let started = SystemTime::now();
        fs::write(root.join("first/x.h"), "new").unwrap();
        assert!(fresh().record(&step, &read, &[], started).is_err());
    }

    /// A same-named file is judged against the start probe as an input is:
    /// one with a whole-second time within two seconds before the probe may
    /// have appeared after the start under a coarse clock, so the step is
    /// left unrecorded; the same file two seconds earlier is recorded
    /// (`docs/en/specs/build.md`, "Deciding what changed").
    ///
    /// Mutation: judge a same-named file by cuno's clock with no margin, as
    /// the outputs of earlier steps are; this test fails.
    #[test]
    fn a_same_named_file_is_judged_against_the_start_probe() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let step = searching(
            StepKind::Compile {
                source: root.join("src/a.cpp"),
            },
            root,
            &["src/a.cpp", "second/x.h"],
            &["first", "second"],
        );
        let read = [root.join("src/a.cpp"), root.join("second/x.h")];
        let probe = UNIX_EPOCH + Duration::from_millis(10_000_500);
        let started = Started {
            process: probe - Duration::from_millis(1),
            probe: Some(probe.duration_since(UNIX_EPOCH).unwrap().as_nanos()),
        };
        let date = |path: &Path, time: SystemTime| {
            (fs::File::options().write(true).open(path).unwrap())
                .set_modified(time)
                .unwrap();
        };
        for path in &read {
            date(path, UNIX_EPOCH + Duration::from_millis(5_000_250));
        }
        let appeared = root.join("first/x.h");
        fs::write(&appeared, "new").unwrap();
        date(&appeared, UNIX_EPOCH + Duration::from_secs(9_999));
        assert!(fresh().record(&step, &read, &[], started).is_err());
        date(&appeared, UNIX_EPOCH + Duration::from_secs(9_998));
        assert!(fresh().record(&step, &read, &[], started).is_ok());
    }

    /// The start probe is made new each time its step runs, so the second
    /// run of a step is judged by its own start, not by cuno's clock.
    ///
    /// Mutation: make the probe without removing the last one first; the
    /// second probe cannot be created and this test fails.
    #[test]
    fn a_start_probe_is_made_each_time_its_step_runs() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("obj").join("a.obj");
        let first = start_probe(&output).expect("the first probe");
        let second = start_probe(&output).expect("the second probe");
        assert!(second >= first);
    }

    /// A header found in the compiler's own directory is looked for by its
    /// path from that directory (`sys/types.h`), not its file name alone.
    ///
    /// Mutation: name a header found in a system directory by its file
    /// name only; this test fails.
    #[test]
    fn a_system_header_is_named_from_its_directory() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let compile = StepKind::Compile {
            source: root.join("src/a.cpp"),
        };
        let step = searching(compile, root, &["src/a.cpp", "sys/sys/types.h"], &["inc"]);
        let records = || {
            Records::new(
                [OsStr::new("19.52")],
                &[root.join("sys")],
                cuno_core::HostOs::current().name_case(),
            )
        };
        let read = [root.join("src/a.cpp"), root.join("sys/sys/types.h")];
        records().record(&step, &read, &[], later()).unwrap();
        assert!(records().up_to_date(&step));
        fs::write(root.join("inc/types.h"), "other").unwrap();
        assert!(records().up_to_date(&step));
        fs::create_dir_all(root.join("inc/sys")).unwrap();
        fs::write(root.join("inc/sys/types.h"), "shadow").unwrap();
        assert!(!records().up_to_date(&step));
    }

    /// A link's objects, written by steps of the same build.
    fn linking(root: &Path) -> (Step, Vec<PathBuf>) {
        let step = searching(
            StepKind::Link {
                bin: "app".to_owned(),
            },
            root,
            &["a.obj", "b.obj"],
            &[],
        );
        let objects = vec![root.join("a.obj"), root.join("b.obj")];
        (step, objects)
    }

    /// Each object is read once, by the step that wrote it: the link's
    /// record finds every hash known and reads none of them (#869).
    ///
    /// Mutation: skip the insert into `known` in `produced`; the link
    /// reads both objects and this test fails.
    #[test]
    fn a_link_reads_no_object_the_build_wrote() {
        let root = tempfile::tempdir().unwrap();
        let (step, objects) = linking(root.path());
        let records = fresh();
        for object in &objects {
            records.produced(object);
        }
        assert_eq!(records.read_count(), 2);
        records.record(&step, &[], &objects, later()).unwrap();
        assert_eq!(records.read_count(), 2);
    }

    /// An object compiled again into the same bytes leaves the link up to
    /// date; one compiled into other bytes of the same size relinks.
    ///
    /// Mutation: hash the time and size in `hashed` instead of the bytes;
    /// this test fails.
    #[test]
    fn a_link_runs_again_only_when_an_object_s_bytes_changed() {
        let root = tempfile::tempdir().unwrap();
        let (step, objects) = linking(root.path());
        fresh().record(&step, &[], &objects, later()).unwrap();

        let same = fresh();
        fs::write(&objects[0], "a.obj").unwrap();
        set_time(&objects[0], 2_000);
        same.produced(&objects[0]);
        assert!(same.up_to_date(&step), "the same bytes relinked");

        let other = fresh();
        fs::write(&objects[0], "x.obj").unwrap();
        set_time(&objects[0], 3_000);
        other.produced(&objects[0]);
        assert!(!other.up_to_date(&step), "other bytes did not relink");
    }

    /// An input stat'ed earlier in the build at another time than its record
    /// holds is hashed again, not taken from the record, though its stamp
    /// is known from the record (#1017).
    ///
    /// Mutation: judge an input both seen and known by the known stamp,
    /// whatever its time; this test fails.
    #[test]
    fn an_input_seen_at_another_time_than_recorded_is_hashed_again() {
        let (case, _) = recorded();
        // Other bytes of the same size, at another time.
        fs::write(&case.input, "int b;").unwrap();
        set_time(&case.input, 2_000);
        let records = fresh();
        records.meta(&case.input).unwrap();
        assert!(!records.up_to_date(&case.step));
    }

    /// A second step reading an input whose time moved, with its bytes the
    /// same, has its record brought up to date too, when the input is
    /// already known from the first step's check (#1017).
    ///
    /// Mutation: leave `moved` unset for an input already seen and known;
    /// this test fails.
    #[test]
    fn a_moved_input_is_brought_up_to_date_in_every_record_that_reads_it() {
        let (case, _) = recorded();
        let second = Step {
            output: case.input.with_file_name("b.obj"),
            ..case.step.clone()
        };
        fs::write(&second.output, "obj").unwrap();
        fresh()
            .record(&second, std::slice::from_ref(&case.input), &[], later())
            .unwrap();
        set_time(&case.input, 2_000);
        let records = fresh();
        assert!(records.up_to_date(&case.step));
        assert!(records.up_to_date(&second));
        let record = read(&state_path(&second.output)).unwrap();
        assert_eq!(record.inputs[0].1.modified, 2_000 * 1_000_000_000);
    }

    /// A header that is a junction, which a Windows listing marks as a link,
    /// is placed where it leads, not from its directory's listing (#1017).
    ///
    /// Mutation: place a listed link as a file; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_header_that_is_a_junction_is_placed_where_it_leads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("inc")).unwrap();
        fs::create_dir_all(root.join("real")).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("inc").join("x.h"))
            .arg(root.join("real"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let placed = fresh().file_place(&root.join("inc").join("x.h"));
        assert!(placed.same(&Place::of(&root.join("real"), NameCase::Insensitive)));
    }

    /// Two spellings that fold alike as the host compares names are one path
    /// only when the file system resolves them to one file: `Gen/Data.H`
    /// and `gen/data.h` on Windows, as MSVC reports a header it read. `i.h`
    /// and `ı.h`, which `char::to_uppercase` folds alike, are two files on
    /// every file system and stay two paths, as does a spelling of a file
    /// that is not there. The first spelling is the one kept.
    ///
    /// Mutations:
    /// - join every spelling that folds alike without asking the file system
    /// - never join spellings that differ in their bytes
    ///
    /// Each makes this test fail (the second on Windows).
    #[test]
    fn spellings_are_one_path_when_the_file_system_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Gen")).unwrap();
        for name in ["Gen/Data.H", "i.h", "\u{131}.h"] {
            std::fs::write(root.join(name), name).unwrap();
        }
        let mut paths = Interner::new(NameCase::Insensitive);
        let first = paths.id(&root.join("Gen").join("Data.H"));
        assert_eq!(paths.path(first).as_ref(), root.join("Gen").join("Data.H"));
        #[cfg(windows)]
        assert_eq!(paths.id(&root.join("gen").join("data.h")), first);
        let dotted = paths.id(&root.join("i.h"));
        assert_ne!(paths.id(&root.join("\u{131}.h")), dotted);
        let missing = paths.id(&root.join("Gen").join("Gone.H"));
        assert_ne!(paths.id(&root.join("gen").join("gone.h")), missing);
    }

    /// A build's records number paths as its host compares names: on a host
    /// that ignores case a compile's lowercase spelling is the file cuno
    /// wrote, and on one that does not it is another path.
    ///
    /// Mutation: give the records' interner a fixed `NameCase` rather than
    /// the one the build was given; this test fails.
    #[cfg(windows)]
    #[test]
    fn records_number_paths_as_their_host_compares_names() {
        let dir = tempfile::tempdir().unwrap();
        let header = dir.path().join("Data.H");
        std::fs::write(&header, "").unwrap();
        let lower = dir.path().join("data.h");
        let insensitive = fresh();
        assert_eq!(insensitive.id(&header), insensitive.id(&lower));
        let sensitive = Records::new([OsStr::new("19.52")], &[], NameCase::Sensitive);
        assert_ne!(sensitive.id(&header), sensitive.id(&lower));
    }

    /// A file written by a step of this build and read by a later step under
    /// another spelling that `Path` takes as the same (`a/./b` for `a/b`, or
    /// `/` for `\` on Windows) is judged as written: both spellings are one
    /// path, so the later step sees the new bytes though its time and size
    /// did not move.
    ///
    /// Mutation: number paths by their bytes as written; this test fails.
    #[test]
    fn a_file_written_under_another_spelling_is_judged_as_written() {
        let root = tempfile::tempdir().unwrap();
        let (step, objects) = linking(root.path());
        fresh().record(&step, &[], &objects, later()).unwrap();
        // Other bytes of the same size, at the same time.
        fs::write(&objects[0], "x.obj").unwrap();
        set_time(&objects[0], 1_000);
        let records = fresh();
        records.produced(&root.path().join(".").join("a.obj"));
        assert!(!records.up_to_date(&step), "the old object was trusted");
    }

    /// A file the build stat'ed before a step of the build wrote it is
    /// judged as written: the step's own stat replaces the first.
    ///
    /// Mutation: keep the first stat in `produced` (`or_insert`); the
    /// record refuses the object as changed and this test fails.
    #[test]
    fn a_file_the_build_writes_is_judged_as_written() {
        let root = tempfile::tempdir().unwrap();
        let (step, objects) = linking(root.path());
        let records = fresh();
        records.stamp(&objects[0]).unwrap();
        fs::write(&objects[0], "a longer object").unwrap();
        records.produced(&objects[0]);
        records.record(&step, &[], &objects, later()).unwrap();
    }

    /// An output that cannot be read leaves nothing known: a step that
    /// reads it later hashes it itself, rather than being judged on a
    /// stamp nobody took.
    ///
    /// Mutation: keep a stamp of zeroes in `produced` when `hashed` fails;
    /// this test fails.
    #[test]
    fn an_output_that_cannot_be_read_leaves_nothing_known() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("out");
        fs::create_dir(&dir).unwrap();
        let records = fresh();
        records.produced(&dir);
        records.produced(&root.path().join("missing.obj"));
        assert!(!records.knows(&dir));
        assert!(!records.knows(&root.path().join("missing.obj")));
    }

    /// The content of a recorded input is hashed with XXH3, fixed here by a
    /// known answer: `fnv` is kept for names on disk, and the record hash
    /// is the one that reads a link's objects fast (#869).
    ///
    /// Mutation: hash with `fnv` in `hashed`; this test fails.
    #[test]
    fn a_recorded_input_is_hashed_with_xxh3() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("a.obj");
        fs::write(&file, "").unwrap();
        let stamp = fresh().hashed(&file, read_meta(&file).unwrap()).unwrap();
        // XXH3-64 of no bytes, as its reference implementation gives it.
        assert_eq!(stamp.hash, 0x2d06_8005_38d3_94c2);
    }
}
