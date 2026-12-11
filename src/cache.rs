//! Derived images (thumb/preview/export): EXIF orientation baked into the pixels, keyed by file identity.
use crate::{domain::valid_name, store::Error};
use image::{
    DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType,
    metadata::Orientation,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Variant {
    Thumb,
    Preview,
    Export,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Variant::Thumb => "thumb",
            Variant::Preview => "preview",
            Variant::Export => "export",
        }
    }
    fn quality(self) -> u8 {
        if self == Variant::Export { 92 } else { 85 }
    }
}

#[derive(Clone)]
struct Source {
    path: PathBuf,
    variant: Variant,
    edge: u32,
}

/// What the frontend needs per image: size of the *oriented* original and the URL keys.
#[derive(Serialize, Clone)]
pub struct ImageInfo {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub thumb: String,
    pub preview: String,
    pub export: String,
}

pub struct Cache {
    originals: PathBuf,
    cache: PathBuf,
    edges: [u32; 3],
    sem: Semaphore,
    index: Mutex<HashMap<String, Source>>,
    // shortcut: in-flight locks are never removed; a few hundred small entries, clean up if that ever matters.
    inflight: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

fn orientation_of(dec: &mut impl ImageDecoder) -> Orientation {
    dec.orientation().unwrap_or(Orientation::NoTransforms)
}

fn open(p: &Path) -> Result<impl ImageDecoder, Error> {
    Ok(ImageReader::open(p)?
        .with_guessed_format()?
        .into_decoder()
        .map_err(std::io::Error::other)?)
}

/// Size after applying EXIF orientation, read from the header only.
pub fn oriented_dimensions(p: &Path) -> Result<(u32, u32), Error> {
    let mut d = open(p)?;
    let (w, h) = d.dimensions();
    Ok(match orientation_of(&mut d) {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    })
}

fn generate(src: &Path, dst: &Path, edge: u32, variant: Variant) -> Result<(), Error> {
    let mut dec = open(src)?;
    let o = orientation_of(&mut dec);
    let mut img = DynamicImage::from_decoder(dec).map_err(std::io::Error::other)?;
    img.apply_orientation(o);
    if img.width().max(img.height()) > edge {
        let f = if variant == Variant::Thumb {
            FilterType::Triangle
        } else {
            FilterType::Lanczos3
        };
        img = img.resize(edge, edge, f);
    }
    fs::create_dir_all(dst.parent().unwrap())?;
    let tmp = dst.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    JpegEncoder::new_with_quality(&mut f, variant.quality())
        .encode_image(&img.to_rgb8())
        .map_err(std::io::Error::other)?;
    f.sync_all()?;
    fs::rename(&tmp, dst)?;
    Ok(())
}

impl Cache {
    pub fn new(data_dir: &Path, preview_edge: u32, export_edge: u32) -> Self {
        Cache {
            originals: data_dir.join("originals"),
            cache: data_dir.join("cache"),
            edges: [400, preview_edge, export_edge],
            sem: Semaphore::new(std::thread::available_parallelism().map_or(2, |n| n.get())),
            index: Mutex::default(),
            inflight: Mutex::default(),
        }
    }

    /// Key = hash(relative path, size, mtime, variant, target edge): a changed original gets new keys.
    fn key(rel: &str, meta: &fs::Metadata, v: Variant, edge: u32) -> String {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let mut h = blake3::Hasher::new();
        h.update(rel.as_bytes())
            .update(&[0])
            .update(&meta.len().to_le_bytes())
            .update(&mtime.to_le_bytes());
        h.update(v.name().as_bytes()).update(&edge.to_le_bytes());
        h.finalize().to_hex()[..32].to_string()
    }

    /// Register the three variants of an original and return its info (keys, oriented size).
    pub fn info(&self, room: &str, surface: &str, file: &str) -> Result<ImageInfo, Error> {
        if ![room, surface, file].iter().all(|n| valid_name(n)) {
            return Err(Error::BadName);
        }
        let path = self.originals.join(room).join(surface).join(file);
        let meta = fs::metadata(&path)?;
        let (width, height) = oriented_dimensions(&path)?;
        let rel = format!("{room}/{surface}/{file}");
        let mut keys = [String::new(), String::new(), String::new()];
        let mut idx = self.index.lock().unwrap_or_else(|p| p.into_inner());
        for (i, variant) in [Variant::Thumb, Variant::Preview, Variant::Export]
            .into_iter()
            .enumerate()
        {
            keys[i] = Self::key(&rel, &meta, variant, self.edges[i]);
            idx.insert(
                keys[i].clone(),
                Source {
                    path: path.clone(),
                    variant,
                    edge: self.edges[i],
                },
            );
        }
        let [thumb, preview, export] = keys;
        Ok(ImageInfo {
            file: file.into(),
            width,
            height,
            thumb,
            preview,
            export,
        })
    }

    /// Path of the cached file, generating it on first request (once per key, bounded parallelism).
    pub async fn get(&self, variant: &str, key: &str) -> Result<PathBuf, Error> {
        let src = self
            .index
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(key)
            .cloned()
            .filter(|s| s.variant.name() == variant)
            .ok_or(Error::NotFound)?;
        let dst = self.cache.join(variant).join(format!("{key}.jpg"));
        if dst.exists() {
            return Ok(dst);
        }
        let lock = self
            .inflight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(key.to_string())
            .or_default()
            .clone();
        let _g = lock.lock().await;
        if dst.exists() {
            return Ok(dst);
        }
        let _permit = self.sem.acquire().await.map_err(std::io::Error::other)?;
        let d = dst.clone();
        tokio::task::spawn_blocking(move || generate(&src.path, &d, src.edge, src.variant))
            .await
            .map_err(std::io::Error::other)??;
        Ok(dst)
    }

    /// Pre-generate thumb and preview for a list of infos (background scan).
    pub async fn warm(self: &Arc<Self>, infos: Vec<ImageInfo>) {
        let mut set = tokio::task::JoinSet::new();
        for i in infos {
            for (v, k) in [("thumb", i.thumb), ("preview", i.preview)] {
                let c = self.clone();
                set.spawn(async move {
                    if let Err(e) = c.get(v, &k).await {
                        tracing::warn!("cache {v} {k}: {e}");
                    }
                });
            }
        }
        while set.join_next().await.is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// 40x20 JPEG, left half red, right half blue, with EXIF orientation 6 (rotate 90° cw).
    fn rotated_jpeg() -> Vec<u8> {
        let img = RgbImage::from_fn(40, 20, |x, _| {
            if x < 20 {
                Rgb([255, 0, 0])
            } else {
                Rgb([0, 0, 255])
            }
        });
        let mut jpg = vec![];
        JpegEncoder::new_with_quality(&mut jpg, 95)
            .encode_image(&img)
            .unwrap();
        let tiff: &[u8] = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut app1 = vec![0xFF, 0xE1];
        app1.extend(((2 + 6 + tiff.len()) as u16).to_be_bytes());
        app1.extend(b"Exif\0\0");
        app1.extend(tiff);
        [&jpg[..2], &app1, &jpg[2..]].concat()
    }

    #[test]
    fn exif_rotation_is_baked_into_derived_images() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("originals/R01/W1")).unwrap();
        fs::write(t.path().join("originals/R01/W1/a.jpg"), rotated_jpeg()).unwrap();
        let c = Cache::new(t.path(), 2000, 3000);
        let i = c.info("R01", "W1", "a.jpg").unwrap();
        assert_eq!((i.width, i.height), (20, 40));

        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let out = rt.block_on(c.get("preview", &i.preview)).unwrap();
        let img = image::open(out).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (20, 40));
        assert!(
            img.get_pixel(10, 2)[0] > 200,
            "left half must end up on top"
        );
        assert!(img.get_pixel(10, 37)[2] > 200);

        let thumb = image::open(rt.block_on(c.get("thumb", &i.thumb)).unwrap()).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (20, 40)); // never upscaled
        assert!(matches!(
            rt.block_on(c.get("thumb", &i.preview)),
            Err(Error::NotFound)
        ));
        assert!(matches!(c.info("R01", "W1", "../x"), Err(Error::BadName)));
    }
}
