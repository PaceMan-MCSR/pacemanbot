//! Keep a bounded snapshot of the latest usable faces, independent of Discord.
use super::{normalized_id, valid_texture, Entry, CACHE, CACHE_CAPACITY, FACE_SIDE};
use image::RgbImage;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

// Even at four JSON bytes per channel, each 8x8 RGB record fits in 1 KiB.
const MAX_BYTES: u64 = (CACHE_CAPACITY * 1024) as u64;
pub(super) static DIRTY: Notify = Notify::const_new();

#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    texture: String,
    pixels: Vec<u8>,
}

fn restore(path: &Path) -> io::Result<HashMap<String, Entry>> {
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "head cache too large",
        ));
    }
    let rows: Vec<Saved> = serde_json::from_slice(&data)?;
    let mut entries = HashMap::new();
    let now = Instant::now();
    for row in rows.into_iter().take(CACHE_CAPACITY) {
        if normalized_id(&row.id).as_ref() != Some(&row.id)
            || !valid_texture(&row.texture)
            || row.pixels.len() != (FACE_SIDE * FACE_SIDE * 3) as usize
        {
            continue;
        }
        if let Some(face) = RgbImage::from_raw(FACE_SIDE, FACE_SIDE, row.pixels) {
            entries.insert(
                row.id,
                Entry {
                    texture: Some(row.texture),
                    face: Some(Arc::new(face)),
                    requested: None,
                    // Serve immediately, but allow the first profile lookup to refresh it.
                    refresh_at: now,
                },
            );
        }
    }
    Ok(entries)
}

fn save(path: &Path, rows: &[Saved]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let data = serde_json::to_vec(rows)?;
    let mut file = fs::File::create(&tmp)?;
    file.write_all(&data)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)
}

fn snapshot() -> io::Result<Vec<Saved>> {
    let cache = CACHE
        .lock()
        .map_err(|_| io::Error::other("head cache unavailable"))?;
    Ok(cache
        .iter()
        .filter_map(|(id, entry)| {
            Some(Saved {
                id: id.clone(),
                texture: entry.texture.clone()?,
                pixels: entry.face.as_ref()?.as_raw().clone(),
            })
        })
        .collect())
}

pub(super) fn start(dir: &Path) {
    let path = dir.join("faces-v1.json");
    match restore(&path) {
        Ok(entries) => {
            eprintln!("Restored {} cached player heads", entries.len());
            if let Ok(mut cache) = CACHE.lock() {
                *cache = entries;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("Ignoring unreadable head cache: {e}"),
    }
    if let Err(e) = fs::create_dir_all(dir) {
        eprintln!("Using memory-only head cache: {e}");
        return;
    }
    // One writer coalesces bursts. Never serialize or do I/O under the cache lock.
    tokio::spawn(async move {
        loop {
            DIRTY.notified().await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let path = path.clone();
            match tokio::task::spawn_blocking(move || save(&path, &snapshot()?)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("Could not persist player heads: {e}"),
                Err(e) => eprintln!("Head cache writer failed: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_snapshot_restores_pixels_and_rejects_corruption() {
        let dir = std::env::temp_dir().join(format!("paceman-heads-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("faces-v1.json");
        let id = "a".repeat(32);
        let valid = Saved {
            id: id.clone(),
            texture: "b".repeat(64),
            pixels: vec![255; 192],
        };
        save(&path, &[]).unwrap();
        save(
            &path,
            &[
                valid,
                Saved {
                    id: "c".repeat(32),
                    texture: "d".repeat(64),
                    pixels: vec![1],
                },
            ],
        )
        .unwrap();
        let restored = restore(&path).unwrap();
        assert_eq!(restored.len(), 1);
        let entry = &restored[&id];
        assert_eq!(entry.texture, Some("b".repeat(64)));
        assert_eq!(entry.face.as_ref().unwrap().as_raw(), &vec![255; 192]);
        assert!(entry.refresh_at <= Instant::now());
        fs::write(&path, b"[").unwrap();
        assert!(restore(&path).is_err());
        fs::write(&path, vec![0; MAX_BYTES as usize + 1]).unwrap();
        assert!(restore(&path).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
