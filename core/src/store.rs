//! Plain JSON files in one folder, so they can be read, copied or deleted by hand.

use crate::changes::{carry, diff, without, Entry, Ignored, Snapshot};
use crate::watch::Flight;
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};
use std::{fs, io};

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(dir.join("flights"))?;
        Ok(Store { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn save_flight(&self, f: &Flight) -> io::Result<()> {
        write(&self.dir.join("flights").join(format!("{}.json", f.id)), f)
    }

    /// Oldest first. A damaged file is skipped, not fatal.
    pub fn flights(&self) -> Vec<Flight> {
        let mut all: Vec<Flight> = fs::read_dir(self.dir.join("flights")).into_iter().flatten().flatten().filter_map(|e| read(&e.path())).collect();
        all.sort_by_key(|f| f.id);
        all
    }

    /// Everything ever recorded, ignored settings and all.
    fn all_entries(&self) -> Vec<Entry> {
        read(&self.dir.join("changes.json")).unwrap_or_default()
    }

    /// The history without what the pilot has asked to ignore.
    pub fn entries(&self) -> Vec<Entry> {
        without(self.all_entries(), &self.ignored())
    }

    pub fn ignored(&self) -> Ignored {
        read(&self.dir.join("ignored.json")).unwrap_or_default()
    }

    /// Only hides it: the history keeps recording, so stopping ignoring brings everything back.
    pub fn ignore(&self, group: &str, key: &str) -> io::Result<()> {
        let mut all = self.ignored();
        all.insert((group.to_string(), key.to_string()));
        write(&self.dir.join("ignored.json"), &all)
    }

    pub fn ignore_nothing(&self) -> io::Result<()> {
        write(&self.dir.join("ignored.json"), &Ignored::new())
    }

    pub fn snapshot(&self) -> Snapshot {
        read(&self.dir.join("settings-now.json")).unwrap_or_default()
    }

    fn add(&self, entry: Entry) -> io::Result<()> {
        let path = self.dir.join("changes.json");
        let mut all = self.all_entries();
        // The history can't be read again from anywhere, so a damaged one is set aside, not replaced.
        if all.is_empty() && fs::metadata(&path).is_ok_and(|m| m.len() > 2) {
            fs::rename(&path, self.dir.join(format!("changes-damaged-{}.json", entry.at)))?;
        }
        all.push(entry);
        all.sort_by_key(|e| e.at);
        write(&path, &all)
    }

    pub fn note(&self, at: i64, text: &str) -> io::Result<()> {
        self.add(Entry { at, note: Some(text.trim().to_string()), ..Default::default() })
    }

    pub fn delete_note(&self, at: i64) -> io::Result<()> {
        let mut all = self.all_entries();
        all.retain(|e| e.at != at || e.note.is_none());
        write(&self.dir.join("changes.json"), &all)
    }

    /// Compares with last time and records what's different. Returns how many changes it found.
    pub fn record(&self, new: Snapshot) -> io::Result<usize> {
        let old = self.snapshot();
        let changes = diff(&old, &new);
        let found = changes.len();
        if found > 0 {
            self.add(Entry { at: new.at, changes, note: None })?;
        }
        write(&self.dir.join("settings-now.json"), &carry(&old, new))?;
        Ok(found)
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Written beside the real file then swapped in, so a crash can't leave half a file.
fn write<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let new = path.with_extension("tmp");
    fs::write(&new, serde_json::to_vec(value)?)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("watchdog-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::open(dir).unwrap()
    }

    fn snap(at: i64, value: &str) -> Snapshot {
        Snapshot { at, groups: [("msfs".to_string(), [("TLOD".to_string(), value.to_string())].into())].into() }
    }

    #[test]
    fn records_only_real_changes() {
        let s = store("changes");
        assert_eq!(s.record(snap(1, "2")).unwrap(), 0);
        assert_eq!(s.record(snap(2, "2")).unwrap(), 0);
        assert_eq!(s.record(snap(3, "3")).unwrap(), 1);
        s.note(4, " BIOS update ").unwrap();
        let e = s.entries();
        assert_eq!((e.len(), e[0].at, e[1].note.as_deref()), (2, 3, Some("BIOS update")));
    }

    #[test]
    fn ignoring_hides_and_keeps() {
        let s = store("ignore");
        s.record(snap(1, "2")).unwrap();
        s.record(snap(2, "3")).unwrap();
        s.note(3, "typo").unwrap();
        s.ignore("msfs", "TLOD").unwrap();
        s.record(snap(4, "4")).unwrap();
        assert_eq!(s.entries().len(), 1);
        s.ignore_nothing().unwrap();
        s.delete_note(3).unwrap();
        assert_eq!(s.entries().iter().map(|e| e.at).collect::<Vec<_>>(), [2, 4]);
    }

    #[test]
    fn keeps_flights_in_order_and_survives_damage() {
        let s = store("flights");
        for id in [30, 10, 20] {
            s.save_flight(&Flight { id, ..Default::default() }).unwrap();
        }
        fs::write(s.dir().join("flights/40.json"), "{half").unwrap();
        assert_eq!(s.flights().iter().map(|f| f.id).collect::<Vec<_>>(), [10, 20, 30]);
        fs::write(s.dir().join("changes.json"), "[{half").unwrap();
        s.note(5, "x").unwrap();
        assert_eq!(s.entries().len(), 1);
        assert!(s.dir().join("changes-damaged-5.json").exists());
    }
}
