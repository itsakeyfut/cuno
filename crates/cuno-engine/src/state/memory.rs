//! The file a profile directory's records are gathered in, read once at the
//! start of a build and written once at its end, so that a build with
//! nothing to do need not read every step's record. The per-step records
//! stay the truth: an entry is used only while the per-step record it was
//! read from is unchanged and was already settled when it was read. See
//! `docs/en/specs/build.md`, "Deciding what changed", "The file that
//! collects the records".

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    Interner, Meta, PathId, Record, Stamp, next_partial, parse, read_meta, state_path, write_new,
};

/// The file's name in the profile directory.
pub(super) const FILE: &str = ".cuno-records";

/// The file whose modification time, set when it is made, is the build's
/// start by the file system's clock.
pub(super) const PROBE: &str = ".cuno-records-start";

/// How much older than its read time an entry's record must be for the
/// entry to be used: a file system with a 2-second clock (FAT32) gives a
/// record rewritten within one tick the time it had, so only a record
/// already a tick older when read cannot be rewritten unseen afterwards.
/// The same tick is why `SETTLE` in `state.rs` widens a step's start.
const SETTLED: u128 = super::SETTLE.as_nanos();

/// The file's first line: the format's number, raised whenever a field's
/// meaning changes, and the cuno that wrote it. A file of another format
/// or another cuno is read as empty: two builds of one cuno version with
/// different formats can share an output directory while the format is
/// worked on (#1066).
const HEADER: &str = concat!("cuno-records 1 ", env!("CARGO_PKG_VERSION"));

/// One step's record as the file holds it.
#[derive(Clone)]
pub(super) struct Entry {
    pub(super) record: Record<PathId>,
    /// The per-step record's time and size, stat'ed before its content was
    /// read.
    pub(super) witness: Meta,
    /// When its content was read: the start of the build that read it, by
    /// the file system's clock, which is never later than the read.
    pub(super) read: u128,
}

/// What a build knows of the file.
pub(super) struct Memory {
    file: PathBuf,
    /// The build's start by the file system's clock.
    start: u128,
    /// The entries loaded and not yet asked for.
    loaded: Mutex<HashMap<PathBuf, Entry>>,
    /// The entries this build used or read, to be saved.
    kept: Mutex<HashMap<PathBuf, Entry>>,
    /// Whether the file would gain an entry a later build can use, read by
    /// this build from a settled per-step record: only then is it written.
    useful: AtomicBool,
}

impl Memory {
    /// The memory kept in `dir`, the build's start taken from a probe made
    /// there now. `None` when the probe cannot be made: without the start,
    /// no entry could be judged settled, so none is used or saved.
    pub(super) fn open(dir: &Path, paths: &Mutex<Interner>) -> Option<Memory> {
        let probe = dir.join(PROBE);
        // Removed and made new, as `start_probe` makes a step's probe, so
        // that its time is this build's and nothing at its name (a link) is
        // written through. `start_probe` names its file after an output,
        // which this probe has none of.
        match fs::remove_file(&probe) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return None,
            _ => {}
        }
        fs::File::create_new(&probe).ok()?;
        let start = read_meta(&probe).ok()?.modified;
        let file = dir.join(FILE);
        let loaded = fs::read_to_string(&file)
            .ok()
            .and_then(|text| {
                let mut paths = paths.lock().unwrap_or_else(|e| e.into_inner());
                from_text(&text, &mut paths)
            })
            .unwrap_or_default();
        Some(Memory {
            file,
            start,
            loaded: Mutex::new(loaded),
            kept: Mutex::new(HashMap::new()),
            useful: AtomicBool::new(false),
        })
    }

    /// The entry for `output`, as the pair of its record and its read time,
    /// when it may stand in for reading the per-step record whose stat is
    /// `now`: the stat is the witness, and the witness is settled. The entry
    /// is taken out of the loaded ones either way, so the save does not
    /// keep one that was refused.
    pub(super) fn take(&self, output: &Path, now: Meta) -> Option<(Record<PathId>, u128)> {
        let entry = self
            .loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(output);
        let usable = entry.filter(|e| e.witness == now && e.witness.modified + SETTLED <= e.read);
        usable.map(|e| (e.record, e.read))
    }

    /// Keeps `record`, found up to date, with the stat of its per-step
    /// record taken before it was read and, for an entry the memory gave,
    /// the time it was read. A record this build read itself gets this
    /// build's start, and makes the file worth writing once it is settled.
    pub(super) fn keep(
        &self,
        output: &Path,
        record: Record<PathId>,
        witness: Meta,
        read: Option<u128>,
    ) {
        if read.is_none() && self.settled(witness) {
            self.useful.store(true, Ordering::Relaxed);
        }
        let entry = Entry {
            record,
            witness,
            read: read.unwrap_or(self.start),
        };
        (self.kept.lock().unwrap_or_else(|e| e.into_inner())).insert(output.to_owned(), entry);
    }

    /// Whether an entry whose record has `witness`, read by this build, can
    /// be used by a later one. A record written within two seconds of this
    /// build's start cannot: until then a later build reads it.
    fn settled(&self, witness: Meta) -> bool {
        witness.modified + SETTLED <= self.start
    }

    /// Writes the file: the entries this build kept; for each of `outputs`
    /// not kept whose per-step record is already settled, that record,
    /// stat'ed then read; and every loaded entry not asked for whose
    /// per-step record still has its witness. It is written only when it
    /// gains an entry a later build can use: right after steps ran, no new
    /// entry is settled, and the build costs no more than reading the
    /// records. A write that fails only costs the next build reading them.
    pub(super) fn save(&self, outputs: &[&Path], paths: &Mutex<Interner>) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let loaded = std::mem::take(&mut *self.loaded.lock().unwrap_or_else(|e| e.into_inner()));
        let mut paths = paths.lock().unwrap_or_else(|e| e.into_inner());
        let mut useful = self.useful.load(Ordering::Relaxed);
        for &output in outputs {
            if kept.contains_key(output) {
                continue;
            }
            // Stat'ed before it is read: a record rewritten in between then
            // looks newer than its witness, and the entry is refused later.
            let state = state_path(output);
            let Ok(witness) = read_meta(&state) else {
                continue;
            };
            if !self.settled(witness) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&state) else {
                continue;
            };
            let Some(record) = parse(&text, &mut |path| paths.id(Path::new(path))) else {
                continue;
            };
            useful = true;
            let entry = Entry {
                record,
                witness,
                read: self.start,
            };
            kept.insert(output.to_owned(), entry);
        }
        for (output, entry) in loaded {
            if kept.contains_key(&output) {
                continue;
            }
            if read_meta(&state_path(&output)).is_ok_and(|now| now == entry.witness) {
                kept.insert(output, entry);
            }
        }
        if !useful {
            return;
        }
        let Some(text) = to_text(&kept, &paths) else {
            return;
        };
        let _ = write_new(&next_partial(&self.file), &self.file, text.as_bytes());
    }
}

/// `entries` as the file holds them; `None` when a path cannot be written.
fn to_text(entries: &HashMap<PathBuf, Entry>, paths: &Interner) -> Option<String> {
    let mut table: HashMap<(PathId, Stamp), usize> = HashMap::new();
    let mut rows = String::new();
    let mut steps = String::new();
    let mut outputs: Vec<&PathBuf> = entries.keys().collect();
    outputs.sort();
    for output in &outputs {
        let entry = &entries[*output];
        let record = &entry.record;
        steps.push_str(&format!(
            "s {} {} {} {:016x} {} {}\n",
            entry.witness.modified,
            entry.witness.size,
            entry.read,
            record.command,
            u8::from(record.no_output),
            output.to_str()?,
        ));
        for &present in &record.present {
            steps.push_str(&format!("r {}\n", paths.path(present).to_str()?));
        }
        steps.push('i');
        for &(id, stamp) in &record.inputs {
            let at = match table.get(&(id, stamp)) {
                Some(&at) => at,
                None => {
                    let at = table.len();
                    rows.push_str(&format!(
                        "p {} {} {:016x} {}\n",
                        stamp.modified,
                        stamp.size,
                        stamp.hash,
                        paths.path(id).to_str()?,
                    ));
                    table.insert((id, stamp), at);
                    at
                }
            };
            steps.push_str(&format!(" {at}"));
        }
        steps.push('\n');
    }
    Some(format!("{HEADER}\n{rows}{steps}end {}\n", outputs.len()))
}

/// The entries in `text`, or `None` when any part of it is not what
/// [`to_text`] writes for this cuno: a file cut short has no `end` line
/// giving its count.
fn from_text(text: &str, paths: &mut Interner) -> Option<HashMap<PathBuf, Entry>> {
    let mut lines: Vec<&str> = text.lines().collect();
    let count: usize = lines.pop()?.strip_prefix("end ")?.parse().ok()?;
    let mut lines = lines.into_iter();
    if lines.next()? != HEADER {
        return None;
    }
    let mut table: Vec<(PathId, Stamp)> = Vec::new();
    let mut entries: HashMap<PathBuf, Entry> = HashMap::new();
    let mut current: Option<(PathBuf, Entry)> = None;
    for line in lines {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "p" => {
                let mut f = rest.splitn(4, ' ');
                let modified = f.next()?.parse().ok()?;
                let size = f.next()?.parse().ok()?;
                let hash = u64::from_str_radix(f.next()?, 16).ok()?;
                let id = paths.id(Path::new(f.next()?));
                table.push((
                    id,
                    Stamp {
                        modified,
                        size,
                        hash,
                    },
                ));
            }
            "s" => {
                if let Some((output, entry)) = current.take() {
                    entries.insert(output, entry);
                }
                let mut f = rest.splitn(6, ' ');
                let witness = Meta {
                    modified: f.next()?.parse().ok()?,
                    size: f.next()?.parse().ok()?,
                };
                let read = f.next()?.parse().ok()?;
                let command = u64::from_str_radix(f.next()?, 16).ok()?;
                let no_output = match f.next()? {
                    "0" => false,
                    "1" => true,
                    _ => return None,
                };
                let record = Record {
                    command,
                    inputs: Vec::new(),
                    present: Default::default(),
                    no_output,
                };
                current = Some((
                    PathBuf::from(f.next()?),
                    Entry {
                        record,
                        witness,
                        read,
                    },
                ));
            }
            "r" => current
                .as_mut()?
                .1
                .record
                .present
                .insert(paths.id(Path::new(rest)))
                .then_some(())?,
            "i" => {
                let inputs = &mut current.as_mut()?.1.record.inputs;
                for at in rest.split(' ').filter(|at| !at.is_empty()) {
                    inputs.push(*table.get(at.parse::<usize>().ok()?)?);
                }
            }
            _ => return None,
        }
    }
    if let Some((output, entry)) = current.take() {
        entries.insert(output, entry);
    }
    (entries.len() == count).then_some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file in what [`to_text`] writes, with one step reading two paths.
    fn written(paths: &mut Interner) -> String {
        let a = paths.id(Path::new("/p/a.cpp"));
        let h = paths.id(Path::new("/p/a.h"));
        let stamp = |modified| Stamp {
            modified,
            size: 3,
            hash: 7,
        };
        let entry = Entry {
            record: Record {
                command: 9,
                inputs: vec![(a, stamp(1)), (h, stamp(2))],
                present: [paths.id(Path::new("/q/a.h"))].into_iter().collect(),
                no_output: true,
            },
            witness: Meta {
                modified: 10,
                size: 20,
            },
            read: 30,
        };
        let entries = [(PathBuf::from("/p/a.obj"), entry)].into_iter().collect();
        to_text(&entries, paths).unwrap()
    }

    /// What is written is read back whole: the record, its witness, its
    /// read time and the paths it names.
    ///
    /// Mutation: write the witness or the read time in another order; this
    /// test fails.
    #[test]
    fn what_is_written_is_read_back() {
        let mut paths = Interner::new(cuno_core::NameCase::Sensitive);
        let text = written(&mut paths);
        let entries = from_text(&text, &mut paths).unwrap();
        let entry = &entries[Path::new("/p/a.obj")];
        assert_eq!(
            entry.witness,
            Meta {
                modified: 10,
                size: 20
            }
        );
        assert_eq!(entry.read, 30);
        assert_eq!(entry.record.command, 9);
        assert!(entry.record.no_output);
        let named: Vec<_> = (entry.record.inputs.iter())
            .map(|&(id, s)| (paths.path(id).to_path_buf(), s.modified))
            .collect();
        assert_eq!(
            named,
            [(PathBuf::from("/p/a.cpp"), 1), (PathBuf::from("/p/a.h"), 2)]
        );
        assert!(
            (entry.record.present.iter()).any(|&id| paths.path(id).as_ref() == Path::new("/q/a.h"))
        );
    }

    /// Paths with spaces and letters beyond ASCII, a trailing space
    /// included, come back as written, and so does a file whose line ends
    /// were turned into `\r\n` (as `core.autocrlf` would). A (path, stamp)
    /// two steps share is written once.
    ///
    /// Mutation: write a table row for every input, shared or not; this
    /// test fails.
    #[test]
    fn spellings_and_shared_rows_survive() {
        let mut paths = Interner::new(cuno_core::NameCase::Sensitive);
        let source = paths.id(Path::new("/\u{65e5}\u{672c} dir/a b.cpp"));
        let stamp = Stamp {
            modified: 1,
            size: 2,
            hash: 3,
        };
        let x = paths.id(Path::new("/inc dir/x.h"));
        let y = paths.id(Path::new("/inc dir/y.h"));
        let entry = |present: PathId| Entry {
            record: Record {
                command: 4,
                inputs: vec![(source, stamp)],
                present: [present].into_iter().collect(),
                no_output: false,
            },
            witness: Meta {
                modified: 5,
                size: 6,
            },
            read: 7,
        };
        let entries: HashMap<PathBuf, Entry> = [
            (PathBuf::from("/out dir/a b.obj "), entry(x)),
            (PathBuf::from("/out dir/c.obj"), entry(y)),
        ]
        .into_iter()
        .collect();
        let text = to_text(&entries, &paths).unwrap();
        assert_eq!(
            text.lines().filter(|l| l.starts_with("p ")).count(),
            1,
            "{text}"
        );
        for text in [text.clone(), text.replace('\n', "\r\n")] {
            let read = from_text(&text, &mut paths).unwrap();
            let back = &read[Path::new("/out dir/a b.obj ")];
            assert!(
                (back.record.present.iter())
                    .any(|&id| paths.path(id).as_ref() == Path::new("/inc dir/x.h"))
            );
            let (id, _) = back.record.inputs[0];
            assert_eq!(
                paths.path(id).as_ref(),
                Path::new("/\u{65e5}\u{672c} dir/a b.cpp")
            );
        }
    }

    /// A file from another cuno, cut short, or with any line not as written
    /// is read as nothing, so the build reads the per-step records.
    ///
    /// Mutations:
    /// - read a file whatever cuno wrote it
    /// - read a file without its `end` line
    /// - take an index past the table as the last entry
    ///
    /// Each makes this test fail.
    #[test]
    fn a_damaged_or_foreign_file_is_nothing() {
        let mut paths = Interner::new(cuno_core::NameCase::Sensitive);
        let text = written(&mut paths);
        let damaged = [
            text.replacen(HEADER, "cuno-records 0.0.0", 1),
            text.lines()
                .filter(|l| !l.starts_with("end "))
                .collect::<Vec<_>>()
                .join("\n"),
            text.replace("i 0 1", "i 0 5"),
            text.replace(" 1 /p/a.obj", " 2 /p/a.obj"),
            text.replace("end 1", "end 2"),
        ];
        for bad in damaged {
            assert!(from_text(&bad, &mut paths).is_none(), "{bad}");
        }
    }
}
