//! Filesystem store: rooms from `originals/`, annotations in `rooms/<id>.json`, atomic save with backups.
use crate::domain::{FOLDERS, Room, default_name, valid_name, valid_surface};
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

/// Axes of the building plan: vertical ones are 1..=numbers, horizontal ones A.. (`letters` many).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Config {
    pub numbers: u32,
    pub letters: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            numbers: 10,
            letters: 6,
        }
    }
}

/// Text and optional uploaded PDF that open the report (`intro.json`, `intro.pdf`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Intro {
    #[serde(default)]
    pub text: String,
    /// Page count of `intro.pdf`, 0 = none.
    #[serde(default)]
    pub pages: u32,
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), Error> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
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

    /// Building-wide settings (how many axes the plan has); defaults until first saved.
    pub fn config(&self) -> Result<Config, Error> {
        match fs::read(self.dir.join("config.json")) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_config(&self, c: Config) -> Result<Config, Error> {
        if !(1..=99).contains(&c.numbers) || !(1..=26).contains(&c.letters) {
            return Err(Error::BadName);
        }
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join("config.json");
        let tmp = path.with_extension("json.tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&c)?)?;
        f.sync_all()?;
        fs::rename(&tmp, &path)?;
        Ok(c)
    }

    pub fn intro(&self) -> Result<Intro, Error> {
        match fs::read(self.dir.join("intro.json")) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Intro::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn put_intro(&self, i: &Intro) -> Result<Intro, Error> {
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.dir.join("intro.json"), &serde_json::to_vec_pretty(i)?)?;
        Ok(i.clone())
    }

    pub fn set_intro_text(&self, text: String) -> Result<Intro, Error> {
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let pages = self.intro()?.pages;
        self.put_intro(&Intro { text, pages })
    }

    pub fn set_intro_pdf(&self, pdf: &[u8], pages: u32) -> Result<Intro, Error> {
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.dir.join("intro.pdf"), pdf)?;
        let text = self.intro()?.text;
        self.put_intro(&Intro { text, pages })
    }

    pub fn clear_intro_pdf(&self) -> Result<Intro, Error> {
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let _ = fs::remove_file(self.dir.join("intro.pdf"));
        let text = self.intro()?.text;
        self.put_intro(&Intro { text, pages: 0 })
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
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
        for s in FOLDERS {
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

    /// Create an empty room (folder in `originals/`); fails if it already exists.
    /// Move an original to another surface of the same room and fix the annotations.
    pub fn move_photo(
        &self,
        id: &str,
        expected: u64,
        from: &str,
        to: &str,
        file: &str,
    ) -> Result<Room, Error> {
        if !valid_surface(from) || !valid_surface(to) || from == to || !valid_name(file) {
            return Err(Error::BadName);
        }
        self.update(id, expected, |room| {
            let base = self.dir.join("originals").join(id);
            let src = base.join(from).join(file);
            if !src.is_file() {
                return Err(Error::NotFound);
            }
            move_file(&src, &base.join(to).join(file))?;
            if room.take_poor(from, file) {
                room.surfaces
                    .entry(to.into())
                    .or_default()
                    .poor
                    .insert(file.into());
            }
            if let Some(d) = room.detach_photo(from, file) {
                room.surfaces
                    .entry(to.into())
                    .or_default()
                    .details
                    .entry(file.into())
                    .or_insert(d);
            }
            Ok(())
        })
    }

    /// Replace a photo by the uploaded file `tmp` (named `new_name`). The old original goes to the
    /// trash, annotations stay and follow the new name, the poor mark ends. Never loses a file:
    /// the old content is in the trash before anything gets replaced.
    pub fn replace_photo(
        &self,
        id: &str,
        expected: u64,
        surface: &str,
        old: &str,
        tmp: &std::path::Path,
        new_name: &str,
    ) -> Result<Room, Error> {
        if !valid_surface(surface) || !valid_name(old) || !valid_name(new_name) {
            return Err(Error::BadName);
        }
        self.update(id, expected, |room| {
            let dir = self.dir.join("originals").join(id).join(surface);
            let old_path = dir.join(old);
            if !old_path.is_file() {
                return Err(Error::NotFound);
            }
            let trashed = self.trash().join(id).join(surface).join(old);
            let dst = dir.join(new_name);
            if new_name == old {
                // keep the old inode in the trash via a hard link, then swap the directory entry
                fs::create_dir_all(trashed.parent().unwrap())?;
                fs::hard_link(&old_path, &trashed)?;
                fs::rename(tmp, &dst)?;
            } else {
                match fs::hard_link(tmp, &dst) {
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err(Error::Exists);
                    }
                    r => r?,
                }
                move_file(&old_path, &trashed)?;
            }
            room.rename_photo(surface, old, new_name);
            Ok(())
        })
    }

    /// Originals are never unlinked: a deleted photo goes to `trash/<time>/<room>/<surface>/`.
    pub fn delete_photo(
        &self,
        id: &str,
        expected: u64,
        surface: &str,
        file: &str,
    ) -> Result<Room, Error> {
        if !valid_surface(surface) || !valid_name(file) {
            return Err(Error::BadName);
        }
        self.update(id, expected, |room| {
            let src = self.dir.join("originals").join(id).join(surface).join(file);
            if !src.is_file() {
                return Err(Error::NotFound);
            }
            move_file(&src, &self.trash().join(id).join(surface).join(file))?;
            room.take_poor(surface, file);
            room.detach_photo(surface, file);
            Ok(())
        })
    }

    /// Room folder and annotations go to `trash/<time>/`; backups of the JSON stay where they are.
    pub fn delete_room(&self, id: &str) -> Result<(), Error> {
        self.check_room(id)?;
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let t = self.trash();
        fs::create_dir_all(&t)?;
        fs::rename(self.dir.join("originals").join(id), t.join(id))?;
        let json = self.dir.join("rooms").join(format!("{id}.json"));
        if json.exists() {
            fs::rename(json, t.join(format!("{id}.json")))?;
        }
        Ok(())
    }

    /// Rename the room folder, its annotations and its backups. Nothing is overwritten:
    /// if any target exists, nothing is touched.
    pub fn rename_room(&self, id: &str, new: &str) -> Result<(), Error> {
        self.check_room(id)?;
        if !valid_name(new) {
            return Err(Error::BadName);
        }
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let json = |n: &str| self.dir.join("rooms").join(format!("{n}.json"));
        let pairs = [
            (self.dir.join("originals").join(id), self.dir.join("originals").join(new)),
            (json(id), json(new)),
            (self.dir.join("backups").join(id), self.dir.join("backups").join(new)),
        ];
        if pairs.iter().any(|(_, to)| to.exists()) {
            return Err(Error::Exists);
        }
        let mut done = vec![];
        for (from, to) in pairs.iter().filter(|(from, _)| from.exists()) {
            if let Err(e) = fs::rename(from, to) {
                for (f, t) in done.into_iter().rev() {
                    let _ = fs::rename(t, f);
                }
                return Err(e.into());
            }
            done.push((from, to));
        }
        // a name that was just the default of the old id follows the new id
        if json(new).exists() {
            let room = self.load(new)?;
            if room.name == default_name(id) {
                let rev = room.revision;
                let mut room = room;
                room.name = default_name(new);
                self.write_room(new, rev, room)?;
            }
        }
        Ok(())
    }

    /// Fresh folder per operation: `trash/<epoch secs>_<nanos>` (unique, readable, sorts by time).
    fn trash(&self) -> PathBuf {
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!("{}_{:09}", d.as_secs(), d.subsec_nanos());
        self.dir.join("trash").join(name)
    }

    pub fn create_room(&self, id: &str) -> Result<(), Error> {
        if !valid_name(id) {
            return Err(Error::BadName);
        }
        let root = self.dir.join("originals");
        fs::create_dir_all(&root)?;
        match fs::create_dir(root.join(id)) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Exists),
            r => Ok(r?),
        }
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
        // the cellar is the one room without surfaces; decided by its name, never by the stored flag
        .map(|mut r| {
            r.photos_only = default_name(id).eq_ignore_ascii_case("keller");
            r
        })
    }

    /// Save if `expected` matches the stored revision; returns the saved room with the bumped revision.
    pub fn save(&self, id: &str, expected: u64, room: Room) -> Result<Room, Error> {
        self.update(id, expected, |r| {
            *r = room;
            Ok(())
        })
    }

    /// Load, check the revision, let `f` change the room (and the files that go with it), save.
    /// Files are changed first: if the JSON write then fails, validation reports the stale
    /// references, but no photo is lost.
    fn update(
        &self,
        id: &str,
        expected: u64,
        f: impl FnOnce(&mut Room) -> Result<(), Error>,
    ) -> Result<Room, Error> {
        self.check_room(id)?;
        let _g = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let mut room = self.load(id)?;
        if room.revision != expected {
            return Err(Error::Conflict(room.revision));
        }
        f(&mut room)?;
        self.write_room(id, expected, room)
    }

    /// `expected` is the revision currently on disk; the backup is named after it.
    fn write_room(&self, id: &str, expected: u64, mut room: Room) -> Result<Room, Error> {
        let path = self.dir.join("rooms").join(format!("{id}.json"));
        fs::create_dir_all(path.parent().unwrap())?;
        if path.exists() {
            let bdir = self.dir.join("backups").join(id);
            fs::create_dir_all(&bdir)?;
            fs::copy(&path, bdir.join(format!("{expected:010}.json")))?;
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

/// Move without ever overwriting the destination.
fn move_file(src: &std::path::Path, dst: &std::path::Path) -> Result<(), Error> {
    fs::create_dir_all(dst.parent().unwrap())?;
    match fs::hard_link(src, dst) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Error::Exists),
        r => r?,
    }
    Ok(fs::remove_file(src)?)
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
    fn config_has_defaults_validates_and_persists() {
        let (_t, s) = setup();
        assert_eq!(s.config().unwrap(), Config::default());
        let c = s
            .set_config(Config {
                numbers: 12,
                letters: 8,
            })
            .unwrap();
        assert_eq!(s.config().unwrap(), c);
        assert!(matches!(
            s.set_config(Config {
                numbers: 0,
                letters: 8
            }),
            Err(Error::BadName)
        ));
        assert!(matches!(
            s.set_config(Config {
                numbers: 5,
                letters: 27
            }),
            Err(Error::BadName)
        ));
        assert_eq!(s.config().unwrap().numbers, 12);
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
    fn create_room_rejects_duplicates_and_bad_names() {
        let (_t, s) = setup();
        s.create_room("R02_Bad").unwrap();
        assert_eq!(s.list_rooms().unwrap(), ["R01_Flur", "R02_Bad"]);
        assert!(matches!(s.create_room("R02_Bad"), Err(Error::Exists)));
        assert!(matches!(s.create_room("../x"), Err(Error::BadName)));
        assert!(matches!(s.create_room(""), Err(Error::BadName)));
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
    fn rename_room_moves_everything_and_never_overwrites() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(t.path().to_path_buf());
        fs::create_dir_all(t.path().join("originals/R01_Flur/W1")).unwrap();
        fs::create_dir_all(t.path().join("originals/R02_Bad")).unwrap();
        let r = s.load("R01_Flur").unwrap();
        s.save("R01_Flur", 0, r).unwrap();
        s.save("R01_Flur", 1, s.load("R01_Flur").unwrap()).unwrap(); // makes a backup
        assert!(matches!(s.rename_room("R01_Flur", "R02_Bad"), Err(Error::Exists)));
        assert!(matches!(s.rename_room("R01_Flur", "../x"), Err(Error::BadName)));
        s.rename_room("R01_Flur", "R05_Diele").unwrap();
        assert!(matches!(s.load("R01_Flur"), Err(Error::NotFound)));
        assert!(t.path().join("originals/R05_Diele/W1").is_dir());
        assert!(t.path().join("backups/R05_Diele").is_dir());
        let r = s.load("R05_Diele").unwrap();
        assert_eq!((r.name.as_str(), r.revision), ("Diele", 3));
    }

    fn room_with_photo(s: &Store) -> Room {
        use crate::domain::{Detail, DetailArrow};
        let mut r = s.load("R01_Flur").unwrap();
        let sf = r.surfaces.entry("W1".into()).or_default();
        let arrow = DetailArrow {
            stale: false,
            area: false,
            id: "x".into(),
            from: [0., 0.],
            to: [1., 1.],
            label: "Riss".into(),
        };
        sf.details.insert(
            "a.jpg".into(),
            Detail {
                arrows: vec![arrow],
                note: String::new(),
            },
        );
        s.save("R01_Flur", 0, r).unwrap()
    }

    #[test]
    fn move_photo_moves_file_and_annotations() {
        let (t, s) = setup();
        let r = room_with_photo(&s);
        let moved = s
            .move_photo("R01_Flur", r.revision, "W1", "W3", "a.jpg")
            .unwrap();
        assert!(!t.path().join("originals/R01_Flur/W1/a.jpg").exists());
        assert!(t.path().join("originals/R01_Flur/W3/a.jpg").exists());
        assert!(moved.surfaces["W3"].details["a.jpg"].arrows[0].label == "Riss");
        assert!(!moved.surfaces["W1"].details.contains_key("a.jpg"));
        assert_eq!(moved.revision, r.revision + 1);
        // stale revision, unknown file, same surface
        assert!(matches!(
            s.move_photo("R01_Flur", r.revision, "W3", "W1", "a.jpg"),
            Err(Error::Conflict(_))
        ));
        assert!(matches!(
            s.move_photo("R01_Flur", moved.revision, "W1", "W2", "a.jpg"),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            s.move_photo("R01_Flur", moved.revision, "W3", "W3", "a.jpg"),
            Err(Error::BadName)
        ));
    }

    #[test]
    fn only_the_cellar_is_photos_only() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(t.path().to_path_buf());
        for id in ["R07_Keller", "R08_Kellerflur"] {
            fs::create_dir_all(t.path().join("originals").join(id)).unwrap();
        }
        assert!(s.load("R07_Keller").unwrap().photos_only);
        assert!(!s.load("R08_Kellerflur").unwrap().photos_only);
    }

    #[test]
    fn move_never_overwrites() {
        let (t, s) = setup();
        fs::create_dir_all(t.path().join("originals/R01_Flur/W2")).unwrap();
        fs::write(t.path().join("originals/R01_Flur/W2/a.jpg"), b"other").unwrap();
        assert!(matches!(
            s.move_photo("R01_Flur", 0, "W1", "W2", "a.jpg"),
            Err(Error::Exists)
        ));
        assert_eq!(
            fs::read(t.path().join("originals/R01_Flur/W2/a.jpg")).unwrap(),
            b"other"
        );
        assert!(t.path().join("originals/R01_Flur/W1/a.jpg").exists());
    }

    #[test]
    fn replace_photo_swaps_file_and_keeps_annotations() {
        let (t, s) = setup();
        let mut r = room_with_photo(&s);
        r.surfaces
            .get_mut("W1")
            .unwrap()
            .poor
            .insert("a.jpg".into());
        let r = s.save("R01_Flur", r.revision, r).unwrap();
        let dir = t.path().join("originals/R01_Flur/W1");

        // different name
        let up = dir.join(".new.jpg.part");
        fs::write(&up, b"fresh").unwrap();
        let r2 = s
            .replace_photo("R01_Flur", r.revision, "W1", "a.jpg", &up, "new.jpg")
            .unwrap();
        assert!(!dir.join("a.jpg").exists());
        assert_eq!(fs::read(dir.join("new.jpg")).unwrap(), b"fresh");
        assert_eq!(r2.surfaces["W1"].details["new.jpg"].arrows[0].label, "Riss");
        assert!(r2.surfaces["W1"].poor.is_empty());
        assert_eq!(
            glob_files(&t.path().join("trash"))[0].file_name().unwrap(),
            "a.jpg"
        );

        // same name: new content in place, the old content stays in the trash
        let up2 = dir.join(".new.jpg.part2");
        fs::write(&up2, b"third").unwrap();
        s.replace_photo("R01_Flur", r2.revision, "W1", "new.jpg", &up2, "new.jpg")
            .unwrap();
        assert_eq!(fs::read(dir.join("new.jpg")).unwrap(), b"third");
        let trashed: Vec<_> = glob_files(&t.path().join("trash"))
            .iter()
            .map(|p| fs::read(p).unwrap())
            .collect();
        assert!(trashed.contains(&b"x".to_vec()) && trashed.contains(&b"fresh".to_vec()));
    }

    #[test]
    fn replace_photo_never_overwrites_another_photo() {
        let (t, s) = setup();
        let dir = t.path().join("originals/R01_Flur/W1");
        fs::write(dir.join("other.jpg"), b"keep me").unwrap();
        let up = dir.join(".other.jpg.part");
        fs::write(&up, b"new").unwrap();
        let err = s.replace_photo("R01_Flur", 0, "W1", "a.jpg", &up, "other.jpg");
        assert!(matches!(err, Err(Error::Exists)));
        assert_eq!(fs::read(dir.join("other.jpg")).unwrap(), b"keep me");
        assert!(dir.join("a.jpg").exists());
        assert!(matches!(
            s.replace_photo("R01_Flur", 5, "W1", "a.jpg", &up, "n.jpg"),
            Err(Error::Conflict(_))
        ));
    }

    #[test]
    fn delete_goes_to_trash() {
        let (t, s) = setup();
        let r = room_with_photo(&s);
        let after = s
            .delete_photo("R01_Flur", r.revision, "W1", "a.jpg")
            .unwrap();
        assert!(!t.path().join("originals/R01_Flur/W1/a.jpg").exists());
        assert!(!after.surfaces["W1"].details.contains_key("a.jpg"));
        let trashed: Vec<_> = glob_files(&t.path().join("trash"));
        assert_eq!(trashed.len(), 1);
        assert!(trashed[0].ends_with("R01_Flur/W1/a.jpg"));

        s.delete_room("R01_Flur").unwrap();
        assert!(s.list_rooms().unwrap().is_empty());
        assert!(!t.path().join("rooms/R01_Flur.json").exists());
        assert!(
            glob_files(&t.path().join("trash"))
                .iter()
                .any(|p| p.ends_with("R01_Flur.json"))
        );
    }

    fn glob_files(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                out.extend(glob_files(&e.path()));
            } else {
                out.push(e.path());
            }
        }
        out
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
