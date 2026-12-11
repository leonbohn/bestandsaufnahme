//! Filesystem store: rooms from `originals/`, annotations in `rooms/<id>.json`, atomic save with backups.
use crate::domain::{Room, SURFACES, default_name, valid_name, valid_surface};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf, sync::Mutex};

const KEEP_BACKUPS: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not found")]
    NotFound,
    #[error("invalid name")]
    BadName,
    #[error("already exists")]
    Exists,
    #[error("revision conflict (current {0})")]
    Conflict(u64),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub struct Store {
    dir: PathBuf,
    // shortcut: one global write lock instead of per room, fine for a single user; split if it ever contends.
    write: Mutex<()>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store {
            dir,
            write: Mutex::new(()),
        }
    }

    pub fn list_rooms(&self) -> Result<Vec<String>, Error> {
        let mut v: Vec<String> = match fs::read_dir(self.dir.join("originals")) {
            Ok(rd) => rd
                .filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| valid_name(n))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        v.sort();
        Ok(v)
    }

    fn check_room(&self, id: &str) -> Result<(), Error> {
        if !valid_name(id) {
            return Err(Error::BadName);
        }
        if !self.dir.join("originals").join(id).is_dir() {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Image file names per surface folder.
    pub fn files(&self, id: &str) -> Result<BTreeMap<String, Vec<String>>, Error> {
        self.check_room(id)?;
        let mut out = BTreeMap::new();
        for s in SURFACES {
            let Ok(rd) = fs::read_dir(self.dir.join("originals").join(id).join(s)) else {
                continue;
            };
            let mut v: Vec<String> = rd
                .filter_map(Result::ok)
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| valid_name(n))
                .collect();
            v.sort();
            out.insert(s.to_string(), v);
        }
        Ok(out)
    }

    /// Surface folder of a room for new originals; creates the room on first upload.
    pub fn upload_dir(&self, room: &str, surface: &str) -> Result<PathBuf, Error> {
        if !valid_name(room) || !valid_surface(surface) {
            return Err(Error::BadName);
        }
        let d = self.dir.join("originals").join(room).join(surface);
        fs::create_dir_all(&d)?;
        Ok(d)
    }

    pub fn load(&self, id: &str) -> Result<Room, Error> {
        self.check_room(id)?;
        match fs::read(self.dir.join("rooms").join(format!("{id}.json"))) {
            Ok(b) => {
                let mut r: Room = serde_json::from_slice(&b)?;
                r.normalize();
                Ok(r)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Room::new(&default_name(id))),
            Err(e) => Err(e.into()),
        }
    }

    /// Save if `expected` matches the stored revision; returns the saved room with the bumped revision.
    pub fn save(&self, id: &str, expected: u64, mut room: Room) -> Result<Room, Error> {
        self.check_room(id)?;
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let current = self.load(id)?;
        if current.revision != expected {
            return Err(Error::Conflict(current.revision));
        }
        let path = self.dir.join("rooms").join(format!("{id}.json"));
        fs::create_dir_all(path.parent().unwrap())?;
        if path.exists() {
            let bdir = self.dir.join("backups").join(id);
            fs::create_dir_all(&bdir)?;
            fs::copy(&path, bdir.join(format!("{:010}.json", current.revision)))?;
            prune(&bdir)?;
        }
        room.normalize();
        room.revision = expected + 1;
        let tmp = path.with_extension("json.tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&room)?)?;
        f.sync_all()?;
        fs::rename(&tmp, &path)?;
        Ok(room)
    }
}

fn prune(dir: &std::path::Path) -> Result<(), Error> {
    let mut names: Vec<_> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    names.sort(); // zero-padded revision => lexical = chronological
    for p in names.iter().take(names.len().saturating_sub(KEEP_BACKUPS)) {
        fs::remove_file(p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Store) {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("originals/R01_Flur/W1")).unwrap();
        fs::write(t.path().join("originals/R01_Flur/W1/a.jpg"), b"x").unwrap();
        let s = Store::new(t.path().to_path_buf());
        (t, s)
    }

    #[test]
    fn lists_and_loads_default() {
        let (_t, s) = setup();
        assert_eq!(s.list_rooms().unwrap(), ["R01_Flur"]);
        let r = s.load("R01_Flur").unwrap();
        assert_eq!((r.revision, r.name.as_str()), (0, "Flur"));
        assert_eq!(s.files("R01_Flur").unwrap()["W1"], ["a.jpg"]);
        assert!(matches!(s.load("../x"), Err(Error::BadName)));
        assert!(matches!(s.load("R99"), Err(Error::NotFound)));
    }

    #[test]
    fn save_bumps_revision_backs_up_and_detects_conflict() {
        let (t, s) = setup();
        let r = s.load("R01_Flur").unwrap();
        let r1 = s.save("R01_Flur", 0, r.clone()).unwrap();
        assert_eq!(r1.revision, 1);
        assert!(matches!(
            s.save("R01_Flur", 0, r.clone()),
            Err(Error::Conflict(1))
        ));
        let mut r2 = r1.clone();
        r2.floor = "EG".into();
        assert_eq!(s.save("R01_Flur", 1, r2).unwrap().revision, 2);
        assert_eq!(s.load("R01_Flur").unwrap().floor, "EG");
        assert!(t.path().join("backups/R01_Flur/0000000001.json").exists());
        assert!(!t.path().join("rooms/R01_Flur.json.tmp").exists());
    }

    #[test]
    fn backups_are_pruned() {
        let (t, s) = setup();
        let mut rev = 0;
        for _ in 0..KEEP_BACKUPS + 5 {
            rev = s
                .save("R01_Flur", rev, s.load("R01_Flur").unwrap())
                .unwrap()
                .revision;
        }
        assert_eq!(
            fs::read_dir(t.path().join("backups/R01_Flur"))
                .unwrap()
                .count(),
            KEEP_BACKUPS
        );
    }
}
