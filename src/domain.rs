//! Pure domain logic: data model, derived numbering, path whitelist. No axum, no I/O.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA: u32 = 2;

pub const SURFACES: [&str; 6] = ["W1", "W2", "W3", "W4", "D", "B"];

pub type Point = [f64; 2];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Room {
    pub schema: u32,
    pub revision: u64,
    pub name: String,
    #[serde(default)]
    pub floor: String,
    #[serde(default)]
    pub note: String,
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
    /// Not part of the documentation at all (e.g. irrelevant floor): not validated, not exported.
    #[serde(default)]
    pub disabled: bool,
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
    pub detail: Option<String>,
    #[serde(default)]
    pub label: String,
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
}

impl Room {
    pub fn new(name: &str) -> Self {
        Room {
            schema: SCHEMA,
            revision: 0,
            name: name.into(),
            floor: String::new(),
            note: String::new(),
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
        }
        self.schema = SCHEMA;
    }
}

impl Room {
    /// Take a photo out of a surface's annotations: drops its overview (with the arrows on it),
    /// unlinks overview arrows pointing at it and returns its detail data.
    pub fn detach_photo(&mut self, surface: &str, file: &str) -> Option<Detail> {
        let s = self.surfaces.get_mut(surface)?;
        s.overviews.retain(|o| o.file != file);
        for a in s.overviews.iter_mut().flat_map(|o| o.arrows.iter_mut()) {
            if a.detail.as_deref() == Some(file) {
                a.detail = None;
            }
        }
        s.details.remove(file)
    }
}

impl Surface {
    /// Number of a detail image = 1-based position of the first overview arrow pointing at it,
    /// counted across all overviews in order.
    pub fn detail_number(&self, file: &str) -> Option<usize> {
        self.overviews
            .iter()
            .flat_map(|o| &o.arrows)
            .position(|a| a.detail.as_deref() == Some(file))
            .map(|i| i + 1)
    }

    /// Display numbers of a detail image's arrows ("3.1", "3.2", ...); empty if unreferenced.
    #[allow(dead_code)] // used by the export (M7)
    pub fn detail_arrow_numbers(&self, file: &str) -> Vec<String> {
        let (Some(n), Some(d)) = (self.detail_number(file), self.details.get(file)) else {
            return vec![];
        };
        (1..=d.arrows.len()).map(|i| format!("{n}.{i}")).collect()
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
    SURFACES.contains(&s)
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

/// Validate a room against the files that exist per surface (`files`: surface -> file names).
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
    for (s, surf) in &room.surfaces {
        if !valid_surface(s) {
            add(s, None, "unbekannte Fläche");
            continue;
        }
        if surf.disabled {
            continue;
        }
        if surf.overviews.is_empty() {
            if !surf.missing {
                add(s, None, "Fläche ohne Übersicht");
            }
            continue;
        }
        for ov in &surf.overviews {
            if !has(s, &ov.file) {
                add(s, Some(&ov.file), "Datei fehlt");
            }
        }
        for a in surf.overviews.iter().flat_map(|o| &o.arrows) {
            match &a.detail {
                Some(d) if !has(s, d) => add(s, Some(d), "Datei fehlt"),
                Some(d) if !surf.details.contains_key(d) => {
                    add(s, Some(d), "Detail ohne Annotation")
                }
                None if a.label.trim().is_empty() => {
                    add(s, None, "Übersichtspfeil ohne Detail und Text")
                }
                _ => {}
            }
        }
        for (f, d) in &surf.details {
            if surf.detail_number(f).is_none() {
                add(s, Some(f), "Detail ohne Übersichtspfeil");
            }
            if d.arrows.iter().any(|a| a.label.trim().is_empty()) {
                add(s, Some(f), "Pfeil ohne Text");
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
            id: id.into(),
            from: [0., 0.],
            to: [1., 1.],
            detail: detail.map(Into::into),
            label: String::new(),
        }
    }
    fn da(id: &str, label: &str) -> DetailArrow {
        DetailArrow {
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
        assert_eq!(s.detail_number("b.jpg"), Some(2));
        assert_eq!(s.detail_arrow_numbers("b.jpg"), ["2.1", "2.2"]);
        s.overviews[0].arrows.remove(0); // delete arrow 1 -> renumber
        assert_eq!(s.detail_number("b.jpg"), Some(1));
        assert_eq!(s.detail_arrow_numbers("b.jpg"), ["1.1", "1.2"]);
        assert_eq!(s.detail_number("a.jpg"), None);
    }

    #[test]
    fn numbering_continues_across_overviews() {
        let mut s = surface();
        s.overviews.push(Overview {
            file: "o2.jpg".into(),
            arrows: vec![oa("3", Some("c.jpg")), oa("4", None)],
        });
        s.details.insert("c.jpg".into(), Detail::default());
        assert_eq!(s.detail_number("c.jpg"), Some(3));
        s.overviews.swap(0, 1); // second photo first: its arrows come first now
        assert_eq!(s.detail_number("c.jpg"), Some(1));
        assert_eq!(s.detail_number("a.jpg"), Some(3));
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
        assert!(!s.details.contains_key("b.jpg") && s.detail_number("b.jpg").is_none());
        assert_eq!(s.overviews[0].arrows[1].detail, None);
        room.detach_photo("W1", "o.jpg"); // the overview itself
        assert!(room.surfaces["W1"].overviews.is_empty());
        assert!(room.detach_photo("W9", "x.jpg").is_none());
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
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].surface, "W3");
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
        assert!(probs.contains(&("b.jpg".into(), "Pfeil ohne Text".into())));
        assert!(probs.contains(&("c.jpg".into(), "Detail ohne Übersichtspfeil".into())));
    }
}
