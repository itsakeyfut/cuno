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

/// The file whose creation time is the build's start by the file system's
/// clock.
pub(super) const PROBE: &str = ".cuno-records-start";

/// How much older than its read time an entry's record must be for the
/// entry to be used: a file system with a 2-second clock (FAT32) gives a
/// record rewritten within one tick the time it had, so only a record
/// already a tick older when read cannot be rewritten unseen afterwards.
const SETTLED: u128 = 2_000_000_000;

/// The file's first line: another cuno's file is read as empty.
const HEADER: &str = concat!("cuno-records ", env!("CARGO_PKG_VERSION"));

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
    /// Whether this build read an entry a later build can use that the
    /// file does not hold usable: only then is the file worth writing.
    useful: AtomicBool,
}

impl Memory {
    /// The memory kept in `dir`, the build's start taken from a probe made
    /// there now. `None` when the probe cannot be made: without the start,
    /// no entry could be judged settled, so none is used or saved.
    pub(super) fn open(dir: &Path, paths: &Mutex<Interner>) -> Option<Memory> {
        let probe = dir.join(PROBE);
        // Made new rather than rewritten: an empty file written over an
        // empty one keeps its time on Windows.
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

    /// The record of the step writing `output`, when the entry for it may
    /// stand in for reading its per-step record, whose stat is `now`, and
    /// the time the entry was read. An entry that may not is dropped.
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
    /// record taken before it was read and the time it was read.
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
        for present in &record.present {
            steps.push_str(&format!("r {}\n", present.to_str()?));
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
                .insert(PathBuf::from(rest))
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
                present: [PathBuf::from("/q/a.h")].into_iter().collect(),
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
        assert!(entry.record.present.contains(Path::new("/q/a.h")));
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
