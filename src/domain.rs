//! Pure domain logic: data model, derived numbering, path whitelist. No axum, no I/O.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA: u32 = 3;

pub const SURFACES: [&str; 6] = ["W1", "W2", "W3", "W4", "D", "B"];

/// The one unsorted photo folder of a `photos_only` room (e.g. a cellar).
pub const PHOTOS: &str = "F";
/// Every folder a room can have photos in.
pub const FOLDERS: [&str; 7] = ["W1", "W2", "W3", "W4", "D", "B", PHOTOS];

pub type Point = [f64; 2];

/// The room is bounded by building axes: vertical ones numbered 1, 2, 3 …, horizontal ones lettered
/// A, B, C …. Either range may be missing. Written as "1-2 x A-C".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Axes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<[char; 2]>,
}

impl Axes {
    pub fn label(&self) -> String {
        fn range<T: PartialEq + std::fmt::Display>(r: [T; 2]) -> String {
            if r[0] == r[1] {
                r[0].to_string()
            } else {
                format!("{}-{}", r[0], r[1])
            }
        }
        [self.num.map(range), self.letter.map(range)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" x ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Room {
    pub schema: u32,
    pub revision: u64,
    pub name: String,
    #[serde(default)]
    pub floor: String,
    #[serde(default)]
    pub axes: Option<Axes>,
    #[serde(default)]
    pub note: String,
    /// No walls, ceiling or floor, only the `PHOTOS` folder; every photo goes into the PDF.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub photos_only: bool,
    #[serde(default)]
    pub surfaces: BTreeMap<String, Surface>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Surface {
    /// A surface can have several overview photos; numbering continues across them in this order.
    #[serde(default)]
    pub overviews: Vec<Overview>,
    /// The wall does not exist (open room zone without a partition): nothing to document.
    #[serde(default)]
    pub missing: bool,
    /// What to say in the PDF about a missing surface; empty = the default for that surface.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub missing_text: String,
    /// Not part of the documentation at all (e.g. irrelevant floor): not validated, not exported.
    #[serde(default)]
    pub disabled: bool,
    /// No overview photo needed (e.g. a beam on the border to another room): detail photos
    /// without an overview arrow are numbered after the referenced ones, in file name order.
    #[serde(default)]
    pub no_overview: bool,
    /// Wanted order of the photos (file names); overviews always come first, files not listed
    /// follow in name order. Also decides the numbering of details on `no_overview` surfaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// Photos marked as poor quality ("minderwertig"): listed as open until replaced.
    #[serde(default)]
    pub poor: BTreeSet<String>,
    /// Free text for the PDF, shown under the surface heading.
    #[serde(default)]
    pub note: String,
    /// Schema 1 had a single overview; read only, folded into `overviews` by `Room::normalize`.
    #[serde(default, skip_serializing)]
    pub(crate) overview: Option<Overview>,
    #[serde(default)]
    pub details: BTreeMap<String, Detail>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Overview {
    pub file: String,
    #[serde(default)]
    pub arrows: Vec<OverviewArrow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OverviewArrow {
    pub id: String,
    pub from: Point,
    pub to: Point,
    /// Detail photos of this arrow, any number; their order decides the letters (3a, 3b, …).
    #[serde(default)]
    pub details: Vec<String>,
    /// Schema 2 allowed one detail; read only, folded into `details` by `Room::normalize`.
    #[serde(default, skip_serializing)]
    pub(crate) detail: Option<String>,
    #[serde(default)]
    pub label: String,
    /// The photo was replaced: the position belongs to the old picture and has to be set again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// A cracked region instead of one crack: `from`/`to` are opposite corners of a rectangle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub area: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Detail {
    #[serde(default)]
    pub arrows: Vec<DetailArrow>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetailArrow {
    pub id: String,
    pub from: Point,
    pub to: Point,
    #[serde(default)]
    pub label: String,
    /// See `OverviewArrow::stale`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// A cracked region instead of one crack: `from`/`to` are opposite corners of a rectangle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub area: bool,
}

impl Room {
    pub fn new(name: &str) -> Self {
        Room {
            schema: SCHEMA,
            revision: 0,
            name: name.into(),
            floor: String::new(),
            axes: None,
            note: String::new(),
            photos_only: false,
            surfaces: BTreeMap::new(),
        }
    }
}

impl Room {
    /// Upgrade data written by older schemas.
    pub fn normalize(&mut self) {
        for s in self.surfaces.values_mut() {
            if let Some(o) = s.overview.take() {
                s.overviews.insert(0, o);
            }
            for a in s.overviews.iter_mut().flat_map(|o| o.arrows.iter_mut()) {
                if let Some(d) = a.detail.take()
                    && !a.details.contains(&d)
                {
                    a.details.push(d);
                }
            }
        }
        self.schema = SCHEMA;
    }
}

impl Room {
    /// The `PHOTOS` folder as a surface in which every file is a numbered photo, annotated or not.
    pub fn photo_surface(&self, files: &[String]) -> Surface {
        let mut s = self.surfaces.get(PHOTOS).cloned().unwrap_or_default();
        s.overviews.clear();
        s.no_overview = true;
        for f in files {
            s.details.entry(f.clone()).or_default();
        }
        s
    }

    /// Take a photo out of a surface's annotations: drops its overview (with the arrows on it),
    /// unlinks overview arrows pointing at it and returns its detail data.
    pub fn detach_photo(&mut self, surface: &str, file: &str) -> Option<Detail> {
        let s = self.surfaces.get_mut(surface)?;
        s.overviews.retain(|o| o.file != file);
        s.order.retain(|f| f != file);
        for a in s.overviews.iter_mut().flat_map(|o| o.arrows.iter_mut()) {
            a.details.retain(|d| d != file);
        }
        s.details.remove(file)
    }

    /// All non-empty arrow texts of the room (source for the autocomplete).
    pub fn arrow_labels(&self) -> Vec<&str> {
        self.surfaces
            .values()
            .flat_map(|s| {
                let ov = s
                    .overviews
                    .iter()
                    .flat_map(|o| o.arrows.iter().map(|a| a.label.as_str()));
                let det = s
                    .details
                    .values()
                    .flat_map(|d| d.arrows.iter().map(|a| a.label.as_str()));
                ov.chain(det)
            })
            .filter(|l| !l.trim().is_empty())
            .collect()
    }

    /// Remove the "poor quality" mark of a photo; tells whether it was set.
    pub fn take_poor(&mut self, surface: &str, file: &str) -> bool {
        self.surfaces
            .get_mut(surface)
            .is_some_and(|s| s.poor.remove(file))
    }

    /// A photo got replaced by another file: annotations follow the new name, the poor mark ends.
    /// The arrows on that photo keep number and text but their positions are stale: they were
    /// set on the old picture and have to be placed again.
    pub fn rename_photo(&mut self, surface: &str, old: &str, new: &str) {
        let Some(s) = self.surfaces.get_mut(surface) else {
            return;
        };
        s.poor.remove(old);
        if old != new {
            s.order
                .iter_mut()
                .filter(|f| *f == old)
                .for_each(|f| *f = new.into());
            for o in s.overviews.iter_mut().filter(|o| o.file == old) {
                o.file = new.into();
            }
            for a in s.overviews.iter_mut().flat_map(|o| o.arrows.iter_mut()) {
                a.details
                    .iter_mut()
                    .filter(|d| *d == old)
                    .for_each(|d| *d = new.into());
            }
            if let Some(d) = s.details.remove(old) {
                s.details.insert(new.into(), d);
            }
        }
        for o in s.overviews.iter_mut().filter(|o| o.file == new) {
            o.arrows.iter_mut().for_each(|a| a.stale = true);
        }
        if let Some(d) = s.details.get_mut(new) {
            d.arrows.iter_mut().for_each(|a| a.stale = true);
        }
    }
}

/// Keep in sync with `defaultMissing` in web/app.js (it prefills the text field).
pub fn default_missing_text(key: &str) -> &'static str {
    match key {
        "D" => "Keine Decke vorhanden",
        "B" => "Kein Boden vorhanden",
        _ => "Keine Wand vorhanden (offene Raumzone)",
    }
}

impl Surface {
    /// The text for a missing surface: the user's own, or the default.
    pub fn missing_note(&self, key: &str) -> String {
        let t = self.missing_text.trim();
        if t.is_empty() {
            default_missing_text(key).into()
        } else {
            t.into()
        }
    }

    /// Where a detail image sits: (number of the first overview arrow pointing at it, counted
    /// across all overviews in order; its index among that arrow's photos if it has several).
    /// On `no_overview` surfaces, details without such an arrow follow after the last arrow
    /// number, in file name order.
    pub fn detail_pos(&self, file: &str) -> Option<(usize, Option<usize>)> {
        let arrows: Vec<_> = self.overviews.iter().flat_map(|o| &o.arrows).collect();
        let pointed_at =
            |upto: usize, f: &str| arrows[..upto].iter().any(|a| a.details.iter().any(|d| d == f));
        if let Some(i) = arrows
            .iter()
            .position(|a| a.details.iter().any(|d| d == file))
        {
            // photos an earlier arrow already numbered don't count here
            let own: Vec<_> = arrows[i]
                .details
                .iter()
                .filter(|d| !pointed_at(i, d))
                .collect();
            let k = own.iter().position(|d| *d == file)?;
            return Some((i + 1, (own.len() > 1).then_some(k)));
        }
        if !self.no_overview || !self.details.contains_key(file) {
            return None;
        }
        let mut free: Vec<&String> = self
            .details
            .keys()
            .filter(|f| !pointed_at(arrows.len(), f))
            .collect();
        free.sort_by_key(|f| {
            (
                self.order
                    .iter()
                    .position(|o| o == *f)
                    .unwrap_or(usize::MAX),
                f.as_str(),
            )
        });
        let k = free.iter().position(|f| *f == file)?;
        Some((arrows.len() + k + 1, None))
    }

    /// Display number of a detail image: "3", or "3a", "3b" when arrow 3 has several.
    /// Keep in sync with `detailNo` in web/app.js.
    pub fn detail_label(&self, file: &str) -> Option<String> {
        self.detail_pos(file).map(|(n, k)| match k {
            None => n.to_string(),
            Some(k) if k < 26 => format!("{n}{}", (b'a' + k as u8) as char),
            Some(k) => format!("{n}z{k}"),
        })
    }
}

/// Whitelist for room, file and path-segment names: no separators, `..`, hidden or control chars.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && !s.contains("..")
        && !s.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

pub fn valid_surface(s: &str) -> bool {
    FOLDERS.contains(&s)
}

/// Human name from a folder id: `R01_Flur` -> `Flur`.
pub fn default_name(id: &str) -> String {
    id.split_once('_').map_or(id, |(_, n)| n).replace('_', " ")
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Issue {
    pub surface: String,
    pub file: Option<String>,
    pub problem: String,
}

fn stale_issue(add: &mut impl FnMut(&str, Option<&str>, &str), key: &str, file: &str, n: usize) {
    if n > 0 {
        let what = if n == 1 { "Pfeil" } else { "Pfeile" };
        add(
            key,
            Some(file),
            &format!("Foto ersetzt: {n} {what} neu setzen"),
        );
    }
}

/// What is still open in a room, given the files that exist per surface (`files`: surface -> names).
/// Every surface must be documented, marked as missing, or switched off.
pub fn validate(room: &Room, files: &BTreeMap<String, Vec<String>>) -> Vec<Issue> {
    let mut out = vec![];
    let mut add = |s: &str, f: Option<&str>, p: &str| {
        out.push(Issue {
            surface: s.into(),
            file: f.map(Into::into),
            problem: p.into(),
        })
    };
    let has = |s: &str, f: &str| files.get(s).is_some_and(|v| v.iter().any(|x| x == f));
    for s in room.surfaces.keys().filter(|s| !valid_surface(s)) {
        add(s, None, "unbekannte Fläche");
    }
    let empty = Surface::default();
    // photos in a folder the room doesn't use would silently miss in the PDF
    for key in FOLDERS {
        if (key == PHOTOS) != room.photos_only {
            let hint = if room.photos_only {
                "Foto nach „Fotos“ verschieben (Raum hat nur Fotos)"
            } else {
                "Foto in eine Fläche verschieben"
            };
            for p in files.get(key).into_iter().flatten() {
                add(key, Some(p), hint);
            }
        }
    }
    if room.photos_only {
        let surf = room.surfaces.get(PHOTOS).unwrap_or(&empty);
        let photos: &[String] = files.get(PHOTOS).map_or(&[], |v| v);
        if photos.is_empty() {
            add(PHOTOS, None, "Noch keine Fotos");
        }
        for p in photos {
            if surf.poor.contains(p) {
                add(PHOTOS, Some(p), "Foto minderwertig – neu aufnehmen und ersetzen");
            }
            let stale = surf
                .details
                .get(p)
                .map_or(0, |d| d.arrows.iter().filter(|a| a.stale).count());
            stale_issue(&mut add, PHOTOS, p, stale);
        }
        return out;
    }
    for key in SURFACES {
        let surf = room.surfaces.get(key).unwrap_or(&empty);
        if surf.disabled || surf.missing {
            continue;
        }
        let photos: &[String] = files.get(key).map_or(&[], |v| v);
        for p in photos.iter().filter(|p| surf.poor.contains(*p)) {
            add(
                key,
                Some(p),
                "Foto minderwertig – neu aufnehmen und ersetzen",
            );
        }
        if surf.overviews.is_empty() && surf.details.is_empty() {
            add(
                key,
                None,
                if photos.is_empty() {
                    "Noch keine Fotos (hochladen oder als „fehlt“ / „nicht im PDF“ markieren)"
                } else {
                    "Fotos vorhanden, aber noch nichts annotiert"
                },
            );
            continue;
        }
        if surf.overviews.is_empty() && !surf.no_overview {
            add(
                key,
                None,
                "Fläche ohne Übersicht (oder „Übersicht nicht nötig“ wählen)",
            );
        }
        for ov in &surf.overviews {
            if !has(key, &ov.file) {
                add(key, Some(&ov.file), "Datei fehlt");
            }
            stale_issue(
                &mut add,
                key,
                &ov.file,
                ov.arrows.iter().filter(|a| a.stale).count(),
            );
        }
        for a in surf.overviews.iter().flat_map(|o| &o.arrows) {
            if a.details.is_empty() && a.label.trim().is_empty() {
                add(key, None, "Übersichtspfeil ohne Detail und Text");
            }
            for d in &a.details {
                if !has(key, d) {
                    add(key, Some(d), "Datei fehlt");
                } else if !surf.details.contains_key(d) {
                    add(key, Some(d), "Detail ohne Annotation");
                }
            }
        }
        for (f, d) in &surf.details {
            if surf.detail_pos(f).is_none() {
                add(key, Some(f), "Detail ohne Übersichtspfeil");
            }
            stale_issue(
                &mut add,
                key,
                f,
                d.arrows.iter().filter(|a| a.stale).count(),
            );
        }
        for p in photos {
            let used = surf.overviews.iter().any(|o| &o.file == p) || surf.details.contains_key(p);
            if !used && !surf.poor.contains(p) {
                add(key, Some(p), "Foto noch nicht verwendet");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oa(id: &str, detail: Option<&str>) -> OverviewArrow {
        OverviewArrow {
            stale: false,
            area: false,
            id: id.into(),
            from: [0., 0.],
            to: [1., 1.],
            details: detail.map(Into::into).into_iter().collect(),
            detail: None,
            label: String::new(),
        }
    }
    fn da(id: &str, label: &str) -> DetailArrow {
        DetailArrow {
            stale: false,
            area: false,
            id: id.into(),
            from: [0., 0.],
            to: [1., 1.],
            label: label.into(),
        }
    }
    fn surface() -> Surface {
        let mut details = BTreeMap::new();
        details.insert(
            "b.jpg".into(),
            Detail {
                arrows: vec![da("x", "Riss"), da("y", "Fleck")],
                note: String::new(),
            },
        );
        details.insert("a.jpg".into(), Detail::default());
        Surface {
            overviews: vec![Overview {
                file: "o.jpg".into(),
                arrows: vec![oa("1", Some("a.jpg")), oa("2", Some("b.jpg"))],
            }],
            details,
            ..Default::default()
        }
    }

    #[test]
    fn numbering_derives_from_arrow_order() {
        let mut s = surface();
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("2"));
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("2"));
        s.overviews[0].arrows.remove(0); // delete arrow 1 -> renumber
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("1"));
        assert_eq!(s.detail_pos("a.jpg"), None);
    }

    #[test]
    fn several_details_per_arrow_get_letters() {
        let mut s = surface(); // arrow 1 -> a.jpg, arrow 2 -> b.jpg
        s.overviews[0].arrows[1].details =
            vec!["a.jpg".into(), "b.jpg".into(), "c.jpg".into()];
        assert_eq!(s.detail_label("a.jpg").as_deref(), Some("1"), "first arrow wins");
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("2a"));
        assert_eq!(s.detail_label("c.jpg").as_deref(), Some("2b"));
    }

    #[test]
    fn schema_2_single_detail_is_migrated() {
        let old = r#"{"schema":2,"revision":1,"name":"X","surfaces":{"W1":{"overviews":[
            {"file":"o.jpg","arrows":[{"id":"a","from":[0,0],"to":[1,1],"detail":"d.jpg"},
            {"id":"b","from":[0,0],"to":[1,1],"detail":null}]}],"details":{}}}}"#;
        let mut r: Room = serde_json::from_str(old).unwrap();
        r.normalize();
        let arrows = &r.surfaces["W1"].overviews[0].arrows;
        assert_eq!(arrows[0].details, ["d.jpg"]);
        assert!(arrows[1].details.is_empty());
        assert!(!serde_json::to_string(&r).unwrap().contains("\"detail\""));
    }

    #[test]
    fn numbering_continues_across_overviews() {
        let mut s = surface();
        s.overviews.push(Overview {
            file: "o2.jpg".into(),
            arrows: vec![oa("3", Some("c.jpg")), oa("4", None)],
        });
        s.details.insert("c.jpg".into(), Detail::default());
        assert_eq!(s.detail_label("c.jpg").as_deref(), Some("3"));
        s.overviews.swap(0, 1); // second photo first: its arrows come first now
        assert_eq!(s.detail_label("c.jpg").as_deref(), Some("1"));
        assert_eq!(s.detail_label("a.jpg").as_deref(), Some("3"));
    }

    #[test]
    fn details_without_overview_are_numbered_when_allowed() {
        let mut s = surface(); // arrows 1 -> a.jpg, 2 -> b.jpg
        s.details.insert("c.jpg".into(), Detail::default());
        s.details.insert("d.jpg".into(), Detail::default());
        assert_eq!(
            s.detail_pos("c.jpg"),
            None,
            "needs an overview arrow by default"
        );
        s.no_overview = true;
        assert_eq!(
            s.detail_label("b.jpg").as_deref(),
            Some("2"),
            "arrows keep their numbers"
        );
        assert_eq!(s.detail_label("c.jpg").as_deref(), Some("3"));
        assert_eq!(s.detail_label("d.jpg").as_deref(), Some("4"));
        assert_eq!(s.detail_pos("nope.jpg"), None);
        s.overviews.clear(); // a surface with only detail photos
        assert_eq!(s.detail_label("a.jpg").as_deref(), Some("1"));
        assert_eq!(s.detail_label("d.jpg").as_deref(), Some("4"));
    }

    #[test]
    fn photo_order_decides_numbers_of_free_details() {
        let mut s = Surface {
            no_overview: true,
            ..Default::default()
        };
        for f in ["a.jpg", "b.jpg", "c.jpg"] {
            s.details.insert(f.into(), Detail::default());
        }
        assert_eq!(s.detail_label("a.jpg").as_deref(), Some("1")); // name order without a wish
        s.order = vec!["c.jpg".into(), "a.jpg".into()];
        assert_eq!(s.detail_label("c.jpg").as_deref(), Some("1"));
        assert_eq!(s.detail_label("a.jpg").as_deref(), Some("2"));
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("3"), "unlisted files follow");
    }

    #[test]
    fn axes_are_written_like_on_the_plan() {
        let both = Axes {
            num: Some([1, 2]),
            letter: Some(['A', 'C']),
        };
        assert_eq!(both.label(), "1-2 x A-C");
        assert_eq!(
            Axes {
                num: Some([3, 3]),
                letter: Some(['B', 'B'])
            }
            .label(),
            "3 x B"
        );
        assert_eq!(
            Axes {
                num: None,
                letter: Some(['A', 'C'])
            }
            .label(),
            "A-C"
        );
        assert_eq!(Axes::default().label(), "");
        let json = serde_json::to_string(&both).unwrap();
        assert_eq!(json, r#"{"num":[1,2],"letter":["A","C"]}"#);
        assert_eq!(serde_json::from_str::<Axes>(&json).unwrap(), both);
        assert!(serde_json::from_str::<Axes>(r#"{"letter":["AB","C"]}"#).is_err());
    }

    #[test]
    fn validation_lists_what_is_open() {
        let mut room = Room::new("X");
        let files: BTreeMap<String, Vec<String>> = [
            (
                "W1".to_string(),
                vec!["o.jpg".to_string(), "a.jpg".into(), "extra.jpg".into()],
            ),
            ("W2".to_string(), vec!["p.jpg".to_string()]),
        ]
        .into();
        let mut w1 = surface();
        w1.details.clear();
        w1.overviews[0].file = "o.jpg".into();
        w1.overviews[0].arrows = vec![];
        room.surfaces.insert("W1".into(), w1);
        let probs: Vec<(String, Option<String>, String)> = validate(&room, &files)
            .into_iter()
            .map(|i| (i.surface, i.file, i.problem))
            .collect();
        let has = |s: &str, f: Option<&str>, p: &str| {
            probs
                .iter()
                .any(|x| x.0 == s && x.1.as_deref() == f && x.2.contains(p))
        };
        assert!(has("W1", Some("a.jpg"), "noch nicht verwendet"));
        assert!(has("W1", Some("extra.jpg"), "noch nicht verwendet"));
        assert!(!has("W1", Some("o.jpg"), "noch nicht verwendet"));
        assert!(has("W2", None, "noch nichts annotiert"));
        assert!(has("W3", None, "Noch keine Fotos"));
    }

    #[test]
    fn replacing_a_photo_keeps_annotations_and_clears_the_poor_mark() {
        let mut room = Room::new("X");
        let mut s = surface();
        s.poor.insert("b.jpg".into());
        s.poor.insert("o.jpg".into());
        room.surfaces.insert("W1".into(), s);
        room.rename_photo("W1", "b.jpg", "new.jpg");
        room.rename_photo("W1", "o.jpg", "o2.jpg");
        let s = &room.surfaces["W1"];
        assert!(s.poor.is_empty());
        assert_eq!(s.overviews[0].file, "o2.jpg");
        assert_eq!(s.overviews[0].arrows[1].details, ["new.jpg"]);
        assert_eq!(s.details["new.jpg"].arrows.len(), 2);
        assert!(!s.details.contains_key("b.jpg"));
        assert_eq!(s.detail_label("new.jpg").as_deref(), Some("2"));
        // positions belong to the old picture: all arrows of the replaced photos must be set again
        assert!(s.details["new.jpg"].arrows.iter().all(|a| a.stale));
        assert!(s.overviews[0].arrows.iter().all(|a| a.stale));
    }

    #[test]
    fn stale_arrows_are_open_points_until_placed() {
        let mut room = Room::new("X");
        let mut s = surface();
        s.details.get_mut("b.jpg").unwrap().arrows[0].stale = true;
        room.surfaces.insert("W1".into(), s);
        let files: BTreeMap<String, Vec<String>> = [(
            "W1".to_string(),
            vec!["o.jpg".to_string(), "a.jpg".into(), "b.jpg".into()],
        )]
        .into();
        let hits: Vec<_> = validate(&room, &files)
            .into_iter()
            .filter(|i| i.problem.contains("neu setzen"))
            .collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file.as_deref(), Some("b.jpg"));
        assert!(hits[0].problem.contains("1 Pfeil "));
        let d = room
            .surfaces
            .get_mut("W1")
            .unwrap()
            .details
            .get_mut("b.jpg")
            .unwrap();
        d.arrows[0].stale = false;
        assert!(
            !validate(&room, &files)
                .iter()
                .any(|i| i.problem.contains("neu setzen"))
        );
    }

    #[test]
    fn poor_photos_are_open_points() {
        let mut room = Room::new("X");
        let mut s = surface();
        s.poor.insert("a.jpg".into());
        s.poor.insert("gone.jpg".into()); // no such file any more: ignored
        room.surfaces.insert("W1".into(), s);
        let files: BTreeMap<String, Vec<String>> = [(
            "W1".to_string(),
            vec!["o.jpg".to_string(), "a.jpg".into(), "b.jpg".into()],
        )]
        .into();
        let poor: Vec<_> = validate(&room, &files)
            .into_iter()
            .filter(|i| i.problem.contains("minderwertig"))
            .map(|i| i.file.unwrap())
            .collect();
        assert_eq!(poor, ["a.jpg"]);
    }

    #[test]
    fn schema_1_single_overview_is_migrated() {
        let old = r#"{"schema":1,"revision":4,"name":"X","surfaces":{"W1":{"overview":
            {"file":"o.jpg","arrows":[{"id":"a","from":[0,0],"to":[1,1],"detail":"d.jpg"}]},"details":{}}}}"#;
        let mut r: Room = serde_json::from_str(old).unwrap();
        r.normalize();
        assert_eq!(r.schema, SCHEMA);
        assert_eq!(r.surfaces["W1"].overviews[0].file, "o.jpg");
        assert!(!serde_json::to_string(&r).unwrap().contains("\"overview\""));
    }

    #[test]
    fn detach_photo_unlinks_everything() {
        let mut room = Room::new("X");
        room.surfaces.insert("W1".into(), surface());
        let d = room.detach_photo("W1", "b.jpg").unwrap();
        assert_eq!(d.arrows.len(), 2);
        let s = &room.surfaces["W1"];
        assert!(!s.details.contains_key("b.jpg") && s.detail_pos("b.jpg").is_none());
        assert!(s.overviews[0].arrows[1].details.is_empty());
        room.detach_photo("W1", "o.jpg"); // the overview itself
        assert!(room.surfaces["W1"].overviews.is_empty());
        assert!(room.detach_photo("W9", "x.jpg").is_none());
    }

    #[test]
    fn arrow_labels_collects_overview_and_detail_texts() {
        let mut room = Room::new("X");
        let mut s = surface();
        s.overviews[0].arrows[0].label = "Feuchtefleck".into();
        s.details.get_mut("b.jpg").unwrap().arrows[0].label = "Setzriss im Putz".into();
        room.surfaces.insert("W1".into(), s);
        let mut labels = room.arrow_labels();
        labels.sort();
        assert_eq!(labels, ["Feuchtefleck", "Fleck", "Setzriss im Putz"]);
    }

    #[test]
    fn missing_note_defaults_and_can_be_edited() {
        let mut s = Surface {
            missing: true,
            ..Default::default()
        };
        assert_eq!(
            s.missing_note("W2"),
            "Keine Wand vorhanden (offene Raumzone)"
        );
        assert_eq!(s.missing_note("D"), "Keine Decke vorhanden");
        assert_eq!(s.missing_note("B"), "Kein Boden vorhanden");
        s.missing_text = "  Hier war eine Trennwand,\nsie wurde abgebrochen.  ".into();
        assert_eq!(
            s.missing_note("W2"),
            "Hier war eine Trennwand,\nsie wurde abgebrochen."
        );
        s.missing_text = "   ".into();
        assert_eq!(
            s.missing_note("W2"),
            "Keine Wand vorhanden (offene Raumzone)"
        );
    }

    #[test]
    fn missing_surface_needs_no_overview() {
        let mut room = Room::new("X");
        room.surfaces.insert(
            "W2".into(),
            Surface {
                missing: true,
                ..Default::default()
            },
        );
        room.surfaces.insert("W3".into(), Surface::default());
        room.surfaces.insert(
            "B".into(),
            Surface {
                disabled: true,
                ..Default::default()
            },
        );
        let issues = validate(&room, &BTreeMap::new());
        // W2 is missing and B is switched off: only the untouched walls are open
        let open: Vec<_> = issues.iter().map(|i| i.surface.as_str()).collect();
        assert_eq!(open, ["W1", "W3", "W4", "D"]);
    }

    #[test]
    fn photos_only_room_needs_no_annotations() {
        let mut room = Room::new("Keller");
        room.photos_only = true;
        let files = |k: &str| BTreeMap::from([(k.to_string(), vec!["a.jpg".to_string()])]);
        assert!(validate(&room, &files("F")).is_empty());
        let open: Vec<_> = validate(&room, &files("W1"))
            .into_iter()
            .map(|i| i.surface)
            .collect();
        assert_eq!(open, ["W1", "F"]); // stray wall photo, and no photo
        let s = room.photo_surface(&["b.jpg".into(), "a.jpg".into()]);
        assert_eq!(s.detail_label("b.jpg").as_deref(), Some("2"));
    }

    #[test]
    fn names_are_whitelisted() {
        for bad in ["", "..", "a/b", "a\\b", ".hidden", "a..b", "a\nb"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        assert!(valid_name("R01_Flur") && valid_name("IMG_4711.jpg"));
        assert!(valid_surface("W4") && !valid_surface("W5"));
        assert_eq!(default_name("R01_Flur"), "Flur");
    }

    #[test]
    fn validation_reports_problems() {
        let mut s = surface();
        s.details
            .get_mut("b.jpg")
            .unwrap()
            .arrows
            .push(da("z", " "));
        s.details.insert("c.jpg".into(), Detail::default());
        let mut room = Room::new("Flur");
        room.surfaces.insert("W1".into(), s);
        let files = BTreeMap::from([(
            "W1".to_string(),
            vec!["o.jpg".to_string(), "a.jpg".to_string()],
        )]);
        let probs: Vec<_> = validate(&room, &files)
            .into_iter()
            .map(|i| (i.file.unwrap_or_default(), i.problem))
            .collect();
        assert!(probs.contains(&("b.jpg".into(), "Datei fehlt".into())));
        assert!(!probs.iter().any(|p| p.1 == "Pfeil ohne Text"), "optional on details");
        assert!(probs.contains(&("c.jpg".into(), "Detail ohne Übersichtspfeil".into())));
    }
}
