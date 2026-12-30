mod cache;
mod domain;
mod export;
mod store;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use cache::{Cache, ImageInfo};
use clap::Parser;
use domain::{Issue, Room, valid_name, validate};
use export::{Job, Jobs};
use rust_embed::RustEmbed;
use serde::Serialize;
use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf, sync::Arc};
use store::{Error, Store};

#[derive(Parser)]
struct Config {
    #[arg(long, env = "DATA_DIR")]
    data_dir: PathBuf,
    /// Bind to loopback only; auth is nginx's job.
    #[arg(long, env = "LISTEN", default_value = "127.0.0.1:3000")]
    listen: SocketAddr,
    #[arg(long, env = "PREVIEW_MAX_EDGE", default_value_t = 2000)]
    preview_max_edge: u32,
    #[arg(long, env = "EXPORT_MAX_EDGE", default_value_t = 3000)]
    export_max_edge: u32,
}

#[derive(Clone)]
struct App {
    store: Arc<Store>,
    cache: Arc<Cache>,
    jobs: Arc<Jobs>,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let code = match &self {
            Error::NotFound => StatusCode::NOT_FOUND,
            Error::BadName => StatusCode::BAD_REQUEST,
            Error::Conflict(_) | Error::Exists => StatusCode::CONFLICT,
            _ => {
                tracing::error!("{self}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        (code, self.to_string()).into_response()
    }
}

#[derive(Serialize)]
struct RoomInfo {
    id: String,
    name: String,
    floor: String,
    axes: String,
    surfaces_done: usize,
    surfaces_missing: usize,
    surfaces_disabled: usize,
    /// Photo count of a `photos_only` room, which has no surfaces to count.
    photos: Option<usize>,
    issues: usize,
}

#[derive(Serialize)]
struct RoomView {
    room: Room,
    files: BTreeMap<String, Vec<String>>,
    images: BTreeMap<String, Vec<ImageInfo>>,
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(std::io::Error::other)?
}

async fn rooms(State(s): State<App>) -> Result<Json<Vec<RoomInfo>>, Error> {
    blocking(move || {
        s.store
            .list_rooms()?
            .into_iter()
            .map(|id| {
                let room = s.store.load(&id)?;
                let files = s.store.files(&id)?;
                let issues = validate(&room, &files).len();
                let photos = room
                    .photos_only
                    .then(|| files.get(domain::PHOTOS).map_or(0, Vec::len));
                let surfaces_done = room
                    .surfaces
                    .values()
                    .filter(|x| {
                        !x.disabled
                            && !x.missing
                            && (!x.overviews.is_empty() || (x.no_overview && !x.details.is_empty()))
                    })
                    .count();
                let surfaces_missing = room
                    .surfaces
                    .values()
                    .filter(|x| x.missing && !x.disabled)
                    .count();
                let surfaces_disabled = room.surfaces.values().filter(|x| x.disabled).count();
                Ok(RoomInfo {
                    surfaces_missing,
                    surfaces_disabled,
                    axes: room
                        .axes
                        .as_ref()
                        .map(domain::Axes::label)
                        .unwrap_or_default(),
                    floor: room.floor,
                    name: room.name,
                    id,
                    surfaces_done,
                    photos,
                    issues,
                })
            })
            .collect::<Result<_, Error>>()
            .map(Json)
    })
    .await
}

async fn room(State(s): State<App>, Path(id): Path<String>) -> Result<Json<RoomView>, Error> {
    blocking(move || {
        let files = s.store.files(&id)?;
        Ok(Json(RoomView {
            room: s.store.load(&id)?,
            images: images_of(&s, &id, &files),
            files,
        }))
    })
    .await
}

/// Info for every readable image; a broken file is logged and left out instead of failing the room.
fn images_of(
    s: &App,
    room: &str,
    files: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<ImageInfo>> {
    let mut out = BTreeMap::new();
    for (surface, names) in files {
        let infos = names
            .iter()
            .filter_map(|f| {
                s.cache
                    .info(room, surface, f)
                    .inspect_err(|e| tracing::warn!("{room}/{surface}/{f}: {e}"))
                    .ok()
            })
            .collect();
        out.insert(surface.clone(), infos);
    }
    out
}

async fn img(
    State(s): State<App>,
    Path((variant, key)): Path<(String, String)>,
) -> Result<Response, Error> {
    let key = key.strip_suffix(".jpg").ok_or(Error::NotFound)?;
    let bytes = tokio::fs::read(s.cache.get(&variant, key).await?).await?;
    Ok((
        [
            (CONTENT_TYPE, "image/jpeg"),
            (CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        bytes,
    )
        .into_response())
}

/// Arrow texts of all rooms (`room id -> texts`): the corpus for the autocomplete in the editor.
async fn labels(State(s): State<App>) -> Result<Json<BTreeMap<String, Vec<String>>>, Error> {
    blocking(move || {
        let mut out = BTreeMap::new();
        for id in s.store.list_rooms()? {
            let room = s.store.load(&id)?;
            let l: Vec<String> = room.arrow_labels().into_iter().map(String::from).collect();
            if !l.is_empty() {
                out.insert(id, l);
            }
        }
        Ok(Json(out))
    })
    .await
}

async fn get_config(State(s): State<App>) -> Result<Json<store::Config>, Error> {
    blocking(move || s.store.config().map(Json)).await
}

async fn put_config(
    State(s): State<App>,
    Json(c): Json<store::Config>,
) -> Result<Json<store::Config>, Error> {
    blocking(move || s.store.set_config(c).map(Json)).await
}

async fn get_intro(State(s): State<App>) -> Result<Json<store::Intro>, Error> {
    blocking(move || s.store.intro().map(Json)).await
}

#[derive(serde::Deserialize)]
struct IntroText {
    text: String,
}

async fn put_intro(
    State(s): State<App>,
    Json(t): Json<IntroText>,
) -> Result<Json<store::Intro>, Error> {
    blocking(move || s.store.set_intro_text(t.text).map(Json)).await
}

async fn put_intro_pdf(
    State(s): State<App>,
    body: axum::body::Bytes,
) -> Result<Json<store::Intro>, Error> {
    let pages = export::pdf_pages(&s.store, &body).await.map_err(|e| {
        tracing::warn!("intro pdf rejected: {e}");
        Error::BadName
    })?;
    blocking(move || s.store.set_intro_pdf(&body, pages).map(Json)).await
}

async fn delete_intro_pdf(State(s): State<App>) -> Result<Json<store::Intro>, Error> {
    blocking(move || s.store.clear_intro_pdf().map(Json)).await
}

async fn get_intro_pdf(State(s): State<App>) -> Result<Response, Error> {
    let bytes = tokio::fs::read(s.store.dir().join("intro.pdf"))
        .await
        .map_err(|_| Error::NotFound)?;
    Ok(([(CONTENT_TYPE, "application/pdf"), (CACHE_CONTROL, "no-store")], bytes).into_response())
}

fn if_match(h: &HeaderMap) -> Result<u64, Error> {
    h.get("if-match")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim_matches('"').parse().ok())
        .ok_or(Error::BadName)
}

async fn put_room(
    State(s): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(r): Json<Room>,
) -> Result<Json<Room>, Error> {
    let expected = if_match(&h)?;
    blocking(move || s.store.save(&id, expected, r).map(Json)).await
}

#[derive(serde::Deserialize)]
struct MoveReq {
    file: String,
    from: String,
    to: String,
}

async fn move_photo(
    State(s): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(r): Json<MoveReq>,
) -> Result<Json<Room>, Error> {
    let expected = if_match(&h)?;
    blocking(move || {
        s.store
            .move_photo(&id, expected, &r.from, &r.to, &r.file)
            .map(Json)
    })
    .await
}

async fn delete_photo(
    State(s): State<App>,
    Path((id, surface, file)): Path<(String, String, String)>,
    h: HeaderMap,
) -> Result<Json<Room>, Error> {
    let expected = if_match(&h)?;
    blocking(move || {
        s.store
            .delete_photo(&id, expected, &surface, &file)
            .map(Json)
    })
    .await
}

/// Multipart with one file; its file name becomes the new photo's name.
async fn replace_photo(
    State(s): State<App>,
    Path((id, surface, file)): Path<(String, String, String)>,
    h: HeaderMap,
    mut mp: Multipart,
) -> Result<Json<Room>, Error> {
    use tokio::io::AsyncWriteExt;
    let expected = if_match(&h)?;
    let bad = |_| Error::BadName;
    let mut field = mp.next_field().await.map_err(bad)?.ok_or(Error::BadName)?;
    let new_name = field.file_name().ok_or(Error::BadName)?.to_string();
    if !valid_name(&new_name) || !is_image(&new_name) {
        return Err(Error::BadName);
    }
    let dir = s.store.upload_dir(&id, &surface)?;
    let tmp = dir.join(format!(".{new_name}.replace.part"));
    let written: Result<(), Error> = async {
        let mut f = tokio::fs::File::create(&tmp).await?;
        while let Some(chunk) = field.chunk().await.map_err(bad)? {
            f.write_all(&chunk).await?;
        }
        Ok(f.sync_all().await?)
    }
    .await;
    let result = match written {
        Ok(()) => {
            let (store, tmp2, name) = (s.store.clone(), tmp.clone(), new_name.clone());
            blocking(move || store.replace_photo(&id, expected, &surface, &file, &tmp2, &name))
                .await
        }
        Err(e) => Err(e),
    };
    let _ = tokio::fs::remove_file(&tmp).await; // gone already after a successful same-name swap
    result.map(Json)
}

async fn delete_room(State(s): State<App>, Path(id): Path<String>) -> Result<StatusCode, Error> {
    blocking(move || s.store.delete_room(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
struct Rename {
    id: String,
}

async fn rename_room(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(r): Json<Rename>,
) -> Result<StatusCode, Error> {
    blocking(move || s.store.rename_room(&id, &r.id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn issues(State(s): State<App>) -> Result<Json<BTreeMap<String, Vec<Issue>>>, Error> {
    blocking(move || {
        let mut out = BTreeMap::new();
        for id in s.store.list_rooms()? {
            let v = validate(&s.store.load(&id)?, &s.store.files(&id)?);
            if !v.is_empty() {
                out.insert(id, v);
            }
        }
        Ok(Json(out))
    })
    .await
}

#[derive(RustEmbed)]
#[folder = "web/"]
struct Web;

/// Frontend: embedded in release builds, read from `web/` in debug builds.
async fn frontend(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(f) = Web::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ct = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        _ => "application/octet-stream",
    };
    ([(CONTENT_TYPE, ct), (CACHE_CONTROL, "no-cache")], f.data).into_response()
}

#[derive(serde::Deserialize)]
struct NewRoom {
    id: String,
}

async fn create_room(State(s): State<App>, Json(r): Json<NewRoom>) -> Result<StatusCode, Error> {
    blocking(move || s.store.create_room(r.id.trim())).await?;
    Ok(StatusCode::CREATED)
}

#[derive(serde::Deserialize, Default)]
struct ExportReq {
    /// Empty = all rooms.
    #[serde(default)]
    rooms: Vec<String>,
}

async fn start_export(
    State(s): State<App>,
    Json(r): Json<ExportReq>,
) -> Result<Json<serde_json::Value>, Error> {
    let jobs = s.jobs.clone();
    let (store, cache) = (s.store.clone(), s.cache.clone());
    let ids = blocking(move || {
        let ids = if r.rooms.is_empty() {
            store.list_rooms()?
        } else {
            r.rooms
        };
        for id in &ids {
            store.load(id)?; // validates the name and that the room exists
        }
        if ids.is_empty() {
            Err(Error::NotFound)
        } else {
            Ok(ids)
        }
    })
    .await?;
    let job = jobs.start(s.store.clone(), cache, ids);
    Ok(Json(serde_json::json!({ "job": job })))
}

async fn export_status(State(s): State<App>, Path(job): Path<String>) -> Result<Json<Job>, Error> {
    s.jobs.find(&s.store, &job).map(Json).ok_or(Error::NotFound)
}

async fn export_list(State(s): State<App>) -> Result<Json<Vec<export::Past>>, Error> {
    blocking(move || Ok(Json(export::list(&s.store)))).await
}

async fn export_file(State(s): State<App>, Path(job): Path<String>) -> Result<Response, Error> {
    // `find` only accepts known jobs or 16 hex digits, so `job` is never a user-chosen path
    let j = s
        .jobs
        .find(&s.store, &job)
        .filter(|j| j.state == "done")
        .ok_or(Error::NotFound)?;
    let bytes = tokio::fs::read(export::pdf_path(&s.store, &job)).await?;
    let disposition = format!(
        "attachment; filename=\"{}\"",
        j.filename.unwrap_or_default()
    );
    Ok((
        [
            (CONTENT_TYPE, "application/pdf".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}

fn is_image(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png"].iter().any(|e| l.ends_with(e))
}

/// Multipart upload; field name = `W1/IMG_1.jpg`. Streams to a temp file, never overwrites.
async fn upload(
    State(s): State<App>,
    Path(room): Path<String>,
    mut mp: Multipart,
) -> Result<StatusCode, Error> {
    use tokio::io::AsyncWriteExt;
    let bad = |_| Error::BadName;
    while let Some(mut field) = mp.next_field().await.map_err(bad)? {
        let name = field.name().unwrap_or_default().to_string();
        let (surface, file) = name.split_once('/').ok_or(Error::BadName)?;
        if !valid_name(file) || !is_image(file) {
            return Err(Error::BadName);
        }
        let dir = s.store.upload_dir(&room, surface)?;
        let dst = dir.join(file);
        if tokio::fs::try_exists(&dst).await? {
            return Err(Error::Exists);
        }
        // leading dot: ignored by the file listing while incomplete
        let tmp = dir.join(format!(".{file}.part"));
        let written: Result<(), Error> = async {
            let mut f = tokio::fs::File::create(&tmp).await?;
            while let Some(chunk) = field.chunk().await.map_err(bad)? {
                f.write_all(&chunk).await?;
            }
            f.sync_all().await?;
            // hard_link fails if dst appeared meanwhile, so originals are never overwritten
            match tokio::fs::hard_link(&tmp, &dst).await {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Exists),
                r => Ok(r?),
            }
        }
        .await;
        let _ = tokio::fs::remove_file(&tmp).await;
        written?;
        if let Ok(info) = s.cache.info(&room, surface, file) {
            let c = s.cache.clone();
            tokio::spawn(async move { c.warm(vec![info]).await });
        }
    }
    Ok(StatusCode::CREATED)
}

fn router(s: App) -> Router {
    Router::new()
        .route("/api/rooms", get(rooms).post(create_room))
        .route(
            "/api/rooms/{room}",
            get(room).put(put_room).delete(delete_room),
        )
        .route("/api/rooms/{room}/move", post(move_photo))
        .route("/api/rooms/{room}/rename", post(rename_room))
        .route(
            "/api/rooms/{room}/photos/{surface}/{file}",
            axum::routing::delete(delete_photo),
        )
        .route(
            "/api/rooms/{room}/photos/{surface}/{file}/replace",
            post(replace_photo).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/validate", get(issues))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/intro", get(get_intro).put(put_intro))
        .route(
            "/api/intro/pdf",
            get(get_intro_pdf)
                .put(put_intro_pdf)
                .delete(delete_intro_pdf)
                .layer(DefaultBodyLimit::max(100 << 20)),
        )
        .route("/api/labels", get(labels))
        .route("/api/export", post(start_export).get(export_list))
        .route("/api/export/{job}", get(export_status))
        .route("/api/export/{job}/file", get(export_file))
        .route("/img/{variant}/{key}", get(img))
        .route(
            "/api/rooms/{room}/upload",
            post(upload).layer(DefaultBodyLimit::disable()),
        )
        .fallback(frontend)
        .with_state(s)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let c = Config::parse();
    let state = App {
        cache: Arc::new(Cache::new(
            &c.data_dir,
            c.preview_max_edge,
            c.export_max_edge,
        )),
        store: Arc::new(Store::new(c.data_dir)),
        jobs: Arc::default(),
    };
    // Warm the cache in the background; GET /api/rooms/{room} registers keys on demand either way.
    let s2 = state.clone();
    let s3 = state.clone();
    tokio::spawn(async move {
        let infos = tokio::task::spawn_blocking(move || {
            let mut all = vec![];
            for id in s2.store.list_rooms().unwrap_or_default() {
                if let Ok(files) = s2.store.files(&id) {
                    all.extend(images_of(&s2, &id, &files).into_values().flatten());
                }
            }
            all
        })
        .await
        .unwrap_or_default();
        tracing::info!("warming cache for {} images", infos.len());
        state.cache.warm(infos).await;
    });
    let app = router(s3);
    let l = tokio::net::TcpListener::bind(c.listen).await?;
    tracing::info!("listening on {}", c.listen);
    axum::serve(l, app).await?;
    Ok(())
}
