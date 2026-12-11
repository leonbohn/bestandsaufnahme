//! PDF export: build `report.json` (numbers derived, photos in export size), compile `typst/report.typ`.
use crate::{
    cache::Cache,
    domain::{Room, SURFACES},
    store::{Error, Store},
};
use serde::Serialize;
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

#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, Job>>,
    counter: AtomicU64,
}

impl Jobs {
    pub fn get(&self, id: &str) -> Option<Job> {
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

    /// Start an export in the background and return the job id.
    pub fn start(
        self: &Arc<Self>,
        store: Arc<Store>,
        cache: Arc<Cache>,
        ids: Vec<String>,
    ) -> String {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id = blake3::hash(format!("{n}-{nanos}").as_bytes()).to_hex()[..16].to_string();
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
            let name = download_name(&ids);
            let result = run(&store, &cache, &job_id, &ids).await;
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

pub fn pdf_path(store: &Store, job: &str) -> PathBuf {
    store.dir().join("exports").join(format!("{job}.pdf"))
}

fn download_name(ids: &[String]) -> String {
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
    match ids {
        [one] => format!("Bestandsaufnahme_{}.pdf", ascii(one)),
        _ => "Bestandsaufnahme.pdf".into(),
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

fn surface_title(key: &str) -> String {
    match key {
        "D" => "Decke".into(),
        "B" => "Boden".into(),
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
    let mut rooms = vec![];
    for id in ids {
        let room: Room = store.load(id)?;
        let files = store.files(id)?;
        let has = |s: &str, f: &str| files.get(s).is_some_and(|v| v.iter().any(|x| x == f));
        let mut surfaces = vec![];
        for key in SURFACES {
            let Some(sf) = room.surfaces.get(key) else {
                continue;
            };
            let mut overviews = vec![];
            let mut no = 0;
            for o in sf.overviews.iter().filter(|o| has(key, &o.file)) {
                let mut p = photo(cache, work, &mut n, id, key, &o.file).await?;
                let mut arrows = vec![];
                for a in &o.arrows {
                    no += 1;
                    let target = a
                        .detail
                        .as_deref()
                        .and_then(|d| sf.detail_number(d))
                        .map_or(String::new(), |d| format!("Detail {d}"));
                    arrows.push(json!({ "no": no.to_string(), "from": a.from, "to": a.to, "text": a.label, "target": target }));
                }
                p["arrows"] = Value::Array(arrows);
                overviews.push(p);
            }
            // details in number order; unreferenced ones last, marked "?"
            let mut details: Vec<_> = sf
                .details
                .iter()
                .filter(|(f, _)| has(key, f))
                .map(|(f, d)| (sf.detail_number(f), f, d))
                .collect();
            details.sort_by_key(|(no, f, _)| (no.unwrap_or(usize::MAX), (*f).clone()));
            let mut dv = vec![];
            for (dno, file, d) in details {
                let label = dno.map_or("?".to_string(), |x| x.to_string());
                let mut p = photo(cache, work, &mut n, id, key, file).await?;
                let arrows: Vec<_> = d.arrows.iter().enumerate()
                    .map(|(i, a)| json!({ "no": format!("{label}.{}", i + 1), "from": a.from, "to": a.to, "text": a.label }))
                    .collect();
                p["no"] = label.into();
                p["arrows"] = Value::Array(arrows);
                dv.push(p);
            }
            surfaces.push(json!({ "key": key, "title": surface_title(key), "missing": sf.missing, "overviews": overviews, "details": dv }));
        }
        rooms.push(json!({ "id": id, "name": room.name, "floor": room.floor, "note": room.note, "surfaces": surfaces }));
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
            id: "a".into(),
            from: [0.2, 0.3],
            to: [0.5, 0.6],
            detail: Some("d.jpg".into()),
            label: String::new(),
        };
        let da = DetailArrow {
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
                ..Default::default()
            },
        );
        store.save("R01_Flur", 0, room).unwrap();

        let report = build_report(&store, &cache, &["R01_Flur".into()], &{
            let w = t.path().join("w0");
            fs::create_dir_all(w.join("images")).unwrap();
            w
        })
        .await
        .unwrap();
        let w1 = &report["rooms"][0]["surfaces"][0];
        assert_eq!(w1["overviews"][0]["arrows"][0]["target"], "Detail 1");
        assert_eq!(w1["details"][0]["arrows"][0]["no"], "1.1");
        assert_eq!(report["rooms"][0]["surfaces"][1]["missing"], true);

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
        assert!(!t.path().join(format!("exports/.work-{id}")).exists());
    }
}
