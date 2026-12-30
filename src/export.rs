//! PDF export: build `report.json` (numbers derived, photos in export size), compile `typst/report.typ`.
use crate::{
    cache::Cache,
    domain::{PHOTOS, Room, SURFACES},
    store::{Error, Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

const TEMPLATE: &str = include_str!("../typst/report.typ");

#[derive(Clone, Serialize)]
pub struct Job {
    pub state: &'static str, // running | done | failed
    pub error: Option<String>,
    pub filename: Option<String>,
}

/// Written next to the PDF (`exports/<id>.json`) so past exports survive restarts.
#[derive(Serialize, Deserialize)]
struct Meta {
    created: u64,
    rooms: Vec<String>,
    filename: String,
}

#[derive(Serialize)]
pub struct Past {
    id: String,
    created: u64,
    rooms: Vec<String>,
    filename: String,
    size: u64,
}

fn is_job_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn pdf_path(store: &Store, job: &str) -> PathBuf {
    store.dir().join("exports").join(format!("{job}.pdf"))
}

fn meta_path(store: &Store, job: &str) -> PathBuf {
    store.dir().join("exports").join(format!("{job}.json"))
}

fn read_meta(store: &Store, id: &str) -> Option<Meta> {
    if !is_job_id(id) {
        return None;
    }
    serde_json::from_slice(&fs::read(meta_path(store, id)).ok()?).ok()
}

/// All finished exports, newest first.
pub fn list(store: &Store) -> Vec<Past> {
    let Ok(rd) = fs::read_dir(store.dir().join("exports")) else {
        return vec![];
    };
    let mut out: Vec<Past> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let p = e.path();
            if p.extension()? != "json" {
                return None;
            }
            let id = p.file_stem()?.to_str()?.to_string();
            let m = read_meta(store, &id)?;
            let size = fs::metadata(pdf_path(store, &id)).ok()?.len();
            Some(Past {
                id,
                created: m.created,
                rooms: m.rooms,
                filename: m.filename,
                size,
            })
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.created));
    out
}

#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, Job>>,
    counter: AtomicU64,
}

impl Jobs {
    fn get(&self, id: &str) -> Option<Job> {
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
    }

    fn set(&self, id: &str, job: Job) {
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.into(), job);
    }

    /// Running/finished job from memory, or a finished export of an earlier run of the server.
    pub fn find(&self, store: &Store, id: &str) -> Option<Job> {
        self.get(id).or_else(|| {
            let m = read_meta(store, id)?;
            pdf_path(store, id).is_file().then_some(Job {
                state: "done",
                error: None,
                filename: Some(m.filename),
            })
        })
    }

    /// Start an export in the background and return the job id.
    pub fn start(
        self: &Arc<Self>,
        store: Arc<Store>,
        cache: Arc<Cache>,
        ids: Vec<String>,
    ) -> String {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let id =
            blake3::hash(format!("{n}-{}", now.as_nanos()).as_bytes()).to_hex()[..16].to_string();
        let created = now.as_secs();
        self.set(
            &id,
            Job {
                state: "running",
                error: None,
                filename: None,
            },
        );
        let (jobs, job_id) = (self.clone(), id.clone());
        tokio::spawn(async move {
            let name = download_name(&ids, created);
            let result = run(&store, &cache, &job_id, &ids).await.and_then(|()| {
                let meta = Meta {
                    created,
                    rooms: ids.clone(),
                    filename: name.clone(),
                };
                fs::write(
                    meta_path(&store, &job_id),
                    serde_json::to_vec(&meta).unwrap(),
                )
                .map_err(|e| e.to_string())
            });
            let job = match result {
                Ok(()) => Job {
                    state: "done",
                    error: None,
                    filename: Some(name),
                },
                Err(e) => {
                    tracing::error!("export {job_id}: {e}");
                    Job {
                        state: "failed",
                        error: Some(e),
                        filename: None,
                    }
                }
            };
            jobs.set(&job_id, job);
        });
        id
    }
}

/// UTC "YYYY-MM-DD_HHMM" (days-to-civil algorithm by H. Hinnant).
fn stamp(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let t = secs % 86400;
    format!("{y:04}-{m:02}-{d:02}_{:02}{:02}", t / 3600, t % 3600 / 60)
}

fn download_name(ids: &[String], created: u64) -> String {
    let ascii = |s: &str| {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    let at = stamp(created);
    match ids {
        [one] => format!("Bestandsaufnahme_{}_{at}.pdf", ascii(one)),
        _ => format!("Bestandsaufnahme_{at}.pdf"),
    }
}

async fn run(store: &Store, cache: &Cache, job: &str, ids: &[String]) -> Result<(), String> {
    let exports = store.dir().join("exports");
    let work = exports.join(format!(".work-{job}"));
    let res = compile(store, cache, ids, &work).await;
    if res.is_ok() {
        fs::rename(work.join("report.pdf"), pdf_path(store, job)).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_dir_all(&work);
    res
}

async fn compile(store: &Store, cache: &Cache, ids: &[String], work: &Path) -> Result<(), String> {
    fs::create_dir_all(work.join("images")).map_err(|e| e.to_string())?;
    let report = build_report(store, cache, ids, work)
        .await
        .map_err(|e| e.to_string())?;
    let mut report = report;
    let intro = store.intro().map_err(|e| e.to_string())?;
    if intro.pages > 0 {
        fs::copy(store.dir().join("intro.pdf"), work.join("intro.pdf")).map_err(|e| e.to_string())?;
    }
    report["intro"] = json!({ "text": intro.text, "pages": intro.pages });
    fs::write(
        work.join("report.json"),
        serde_json::to_vec(&report).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(work.join("report.typ"), TEMPLATE).map_err(|e| e.to_string())?;
    let out = tokio::process::Command::new("typst")
        .args(["compile", "report.typ", "report.pdf"])
        .current_dir(work)
        .output()
        .await
        .map_err(|e| format!("typst konnte nicht gestartet werden: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Page count of an uploaded PDF. Typst has no page-count call, but its error for a page
/// out of range names the count; a file that is no PDF fails differently.
pub async fn pdf_pages(store: &Store, pdf: &[u8]) -> Result<u32, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = store.dir().join("exports").join(format!(".probe-{nanos}"));
    tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;
    let res = async {
        tokio::fs::write(dir.join("p.pdf"), pdf).await.map_err(|e| e.to_string())?;
        tokio::fs::write(dir.join("p.typ"), "#image(\"p.pdf\", page: 1000000)")
            .await
            .map_err(|e| e.to_string())?;
        let out = tokio::process::Command::new("typst")
            .args(["compile", "p.typ", "p-out.pdf"])
            .current_dir(&dir)
            .output()
            .await
            .map_err(|e| e.to_string())?;
        let err = String::from_utf8_lossy(&out.stderr);
        err.split("only has ")
            .nth(1)
            .and_then(|r| r.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| "keine lesbare PDF-Datei".to_string())
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    res
}

fn surface_title(key: &str) -> String {
    match key {
        "D" => "Decke".into(),
        "B" => "Boden".into(),
        PHOTOS => "Fotos".into(),
        w => format!("Wand {}", &w[1..]),
    }
}

/// Link the export-size photo into the work dir and describe it for the template.
async fn photo(
    cache: &Cache,
    work: &Path,
    n: &mut usize,
    room: &str,
    surface: &str,
    file: &str,
) -> Result<Value, Error> {
    let info = cache.info(room, surface, file)?;
    let src = cache.get("export", &info.export).await?;
    *n += 1;
    let rel = format!("images/{n}.jpg");
    let dst = work.join(&rel);
    if fs::hard_link(&src, &dst).is_err() {
        fs::copy(&src, &dst)?;
    }
    Ok(json!({ "file": file, "image": rel, "w": info.width, "h": info.height }))
}

pub async fn build_report(
    store: &Store,
    cache: &Cache,
    ids: &[String],
    work: &Path,
) -> Result<Value, Error> {
    let mut n = 0;
    let mut detail_count = 0;
    let mut rooms = vec![];
    for id in ids {
        let room: Room = store.load(id)?;
        let files = store.files(id)?;
        let has = |s: &str, f: &str| files.get(s).is_some_and(|v| v.iter().any(|x| x == f));
        let mut surfaces = vec![];
        let photo_surface = room
            .photos_only
            .then(|| room.photo_surface(files.get(PHOTOS).map_or(&[], |v| v)));
        let shown: Vec<_> = match &photo_surface {
            Some(sf) => vec![(PHOTOS, sf)],
            None => SURFACES
                .iter()
                .filter_map(|&k| Some((k, room.surfaces.get(k).filter(|s| !s.disabled)?)))
                .collect(),
        };
        for (key, sf) in shown {
            // details in number order; unreferenced ones last, marked "?"
            let mut details: Vec<_> = sf
                .details
                .iter()
                .filter(|(f, _)| has(key, f))
                .map(|(f, d)| (sf.detail_pos(f), f, d))
                .collect();
            details.sort_by_key(|(pos, f, _)| (pos.unwrap_or((usize::MAX, None)), (*f).clone()));
            // every detail page gets a unique label so legends can link to it
            let page_ids: HashMap<&String, String> = details
                .iter()
                .map(|(_, f, _)| {
                    detail_count += 1;
                    (*f, format!("d{detail_count}"))
                })
                .collect();

            let mut overviews = vec![];
            let mut no = 0;
            for o in sf.overviews.iter().filter(|o| has(key, &o.file)) {
                let mut p = photo(cache, work, &mut n, id, key, &o.file).await?;
                let mut arrows = vec![];
                for a in &o.arrows {
                    no += 1;
                    let targets: Vec<_> = a
                        .details
                        .iter()
                        .filter_map(|d| {
                            let label = sf.detail_label(d)?;
                            Some(json!({ "text": format!("Detail {label}"), "id": page_ids.get(d) }))
                        })
                        .collect();
                    arrows.push(json!({ "no": no.to_string(), "from": a.from, "to": a.to, "text": a.label, "targets": targets, "stale": a.stale, "area": a.area }));
                }
                p["arrows"] = Value::Array(arrows);
                overviews.push(p);
            }
            let mut dv = vec![];
            for (_, file, d) in details {
                let label = sf.detail_label(file).unwrap_or_else(|| "?".into());
                let mut p = photo(cache, work, &mut n, id, key, file).await?;
                let arrows: Vec<_> = d.arrows.iter().enumerate()
                    .map(|(i, a)| json!({ "no": format!("{label}.{}", i + 1), "from": a.from, "to": a.to, "text": a.label, "stale": a.stale, "area": a.area }))
                    .collect();
                p["no"] = label.into();
                p["note"] = d.note.clone().into();
                p["id"] = page_ids[file].clone().into();
                p["arrows"] = Value::Array(arrows);
                dv.push(p);
            }
            surfaces.push(json!({ "key": key, "title": surface_title(key), "item": if key == PHOTOS { "Foto" } else { "Detail" }, "missing": sf.missing, "missing_text": sf.missing_note(key), "note": sf.note, "overviews": overviews, "details": dv }));
        }
        rooms.push(json!({ "id": id, "name": room.name, "floor": room.floor, "axes": room.axes.as_ref().map(crate::domain::Axes::label).unwrap_or_default(), "note": room.note, "surfaces": surfaces }));
    }
    let subtitle = match ids {
        [one] => one.clone(),
        _ => format!("{} Räume", ids.len()),
    };
    Ok(json!({ "title": "Bestandsaufnahme", "subtitle": subtitle, "rooms": rooms }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Detail, DetailArrow, Overview, OverviewArrow, Surface};
    use image::{Rgb, RgbImage};

    fn jpg(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        RgbImage::from_fn(60, 40, |x, y| Rgb([(x * 4) as u8, (y * 6) as u8, 120]))
            .save(p)
            .unwrap();
    }

    #[test]
    fn stamp_formats_utc() {
        assert_eq!(stamp(0), "1970-01-01_0000");
        assert_eq!(stamp(1_000_000_000), "2001-09-09_0146");
    }

    #[tokio::test]
    async fn exports_a_pdf_with_numbers_and_missing_wall() {
        if std::process::Command::new("typst")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("typst not installed, skipping");
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let room_dir = t.path().join("originals/R01_Flur");
        for f in ["o.jpg", "d.jpg"] {
            jpg(&room_dir.join("W1").join(f));
        }
        fs::create_dir_all(room_dir.join("W2")).unwrap();
        let store = Arc::new(Store::new(t.path().to_path_buf()));
        let cache = Arc::new(Cache::new(t.path(), 2000, 3000));
        let mut room = store.load("R01_Flur").unwrap();
        let oa = OverviewArrow {
            stale: false,
            area: false,
            id: "a".into(),
            from: [0.2, 0.3],
            to: [0.5, 0.6],
            details: vec!["d.jpg".into()],
            detail: None,
            label: String::new(),
        };
        let da = DetailArrow {
            stale: false,
            area: false,
            id: "b".into(),
            from: [0.4, 0.4],
            to: [0.7, 0.2],
            label: "Setzriss, 40 cm äöü".into(),
        };
        room.surfaces.insert(
            "W1".into(),
            Surface {
                overviews: vec![Overview {
                    file: "o.jpg".into(),
                    arrows: vec![oa],
                }],
                details: [(
                    "d.jpg".to_string(),
                    Detail {
                        arrows: vec![da],
                        note: String::new(),
                    },
                )]
                .into(),
                ..Default::default()
            },
        );
        room.surfaces.insert(
            "W2".into(),
            Surface {
                missing: true,
                missing_text: "Wand wurde abgebrochen\nsiehe Plan".into(),
                note: "Hier steht\nein Kommentar".into(),
                ..Default::default()
            },
        );
        room.surfaces.insert(
            "B".into(),
            Surface {
                disabled: true,
                ..Default::default()
            },
        );
        // a beam: no overview needed, the detail photo just gets the next number
        jpg(&room_dir.join("W3").join("p.jpg"));
        let beam = DetailArrow {
            stale: true,
            area: false,
            id: "z".into(),
            from: [0.3, 0.3],
            to: [0.6, 0.6],
            label: "Unterzug".into(),
        };
        room.surfaces.insert(
            "W3".into(),
            Surface {
                no_overview: true,
                details: [(
                    "p.jpg".to_string(),
                    Detail {
                        arrows: vec![beam],
                        note: String::new(),
                    },
                )]
                .into(),
                ..Default::default()
            },
        );
        room.axes = Some(crate::domain::Axes {
            num: Some([1, 2]),
            letter: Some(['A', 'C']),
        });
        store.save("R01_Flur", 0, room).unwrap();

        let report = build_report(&store, &cache, &["R01_Flur".into()], &{
            let w = t.path().join("w0");
            fs::create_dir_all(w.join("images")).unwrap();
            w
        })
        .await
        .unwrap();
        let w1 = &report["rooms"][0]["surfaces"][0];
        assert_eq!(w1["overviews"][0]["arrows"][0]["targets"][0]["text"], "Detail 1");
        assert_eq!(w1["details"][0]["arrows"][0]["no"], "1.1");
        assert_eq!(
            w1["overviews"][0]["arrows"][0]["targets"][0]["id"],
            w1["details"][0]["id"]
        );
        assert_eq!(report["rooms"][0]["axes"], "1-2 x A-C");
        assert_eq!(report["rooms"][0]["surfaces"][1]["missing"], true);
        assert_eq!(
            report["rooms"][0]["surfaces"][1]["missing_text"],
            "Wand wurde abgebrochen\nsiehe Plan"
        );
        assert_eq!(report["rooms"][0]["surfaces"][2]["details"][0]["no"], "1");
        assert_eq!(
            report["rooms"][0]["surfaces"][2]["details"][0]["arrows"][0]["no"],
            "1.1"
        );
        assert_eq!(
            report["rooms"][0]["surfaces"][1]["note"],
            "Hier steht\nein Kommentar"
        );
        assert_eq!(
            report["rooms"][0]["surfaces"].as_array().unwrap().len(),
            3,
            "disabled surface B is left out"
        );

        // intro: text page plus a two-page uploaded PDF
        let ip = t.path().join("i");
        fs::create_dir_all(&ip).unwrap();
        fs::write(ip.join("i.typ"), "A #pagebreak() B").unwrap();
        assert!(
            std::process::Command::new("typst")
                .args(["compile", "i.typ", "i.pdf"])
                .current_dir(&ip)
                .status()
                .unwrap()
                .success()
        );
        let pdf = fs::read(ip.join("i.pdf")).unwrap();
        assert_eq!(pdf_pages(&store, &pdf).await.unwrap(), 2);
        assert!(pdf_pages(&store, b"no pdf").await.is_err());
        store.set_intro_pdf(&pdf, 2).unwrap();
        store.set_intro_text("Hallo\nWelt".into()).unwrap();

        let jobs = Arc::new(Jobs::default());
        let id = jobs.start(store.clone(), cache.clone(), vec!["R01_Flur".into()]);
        for _ in 0..200 {
            if jobs.get(&id).unwrap().state != "running" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let job = jobs.get(&id).unwrap();
        assert_eq!(job.state, "done", "{:?}", job.error);
        assert!(
            fs::read(pdf_path(&store, &id))
                .unwrap()
                .starts_with(b"%PDF")
        );
        // survives a restart: a fresh Jobs finds it on disk and it shows up in the list
        let again = Jobs::default().find(&store, &id).unwrap();
        assert_eq!(
            (again.state, again.filename),
            ("done", job.filename.clone())
        );
        assert_eq!(list(&store)[0].rooms, ["R01_Flur"]);
        assert!(Jobs::default().find(&store, "../../etc/passwd").is_none());
        assert!(!t.path().join(format!("exports/.work-{id}")).exists());
    }
}
