//! Best-effort face refresh. Dispatch never awaits a skin service.
use super::MC_HEAD_URL_PREFIX;
use image::{imageops, RgbImage};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

struct Entry {
    face: Option<Arc<RgbImage>>,
    refresh_at: Instant,
}
static CACHE: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);
static DOWNLOADS: Semaphore = Semaphore::const_new(4);
static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
});

pub(super) fn cached(uuid: &str) -> Option<Arc<RgbImage>> {
    let id = uuid.replace('-', "");
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut cache = CACHE.lock().ok()?;
    let now = Instant::now();
    let face = cache.get(&id).and_then(|entry| entry.face.clone());
    if cache.get(&id).is_some_and(|e| e.refresh_at > now) {
        return face;
    }
    let Ok(permit) = DOWNLOADS.try_acquire() else {
        return face;
    };
    if cache.len() >= 2048 && !cache.contains_key(&id) {
        if let Some(old) = cache
            .iter()
            .min_by_key(|(_, e)| e.refresh_at)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
        }
    }
    // Deduplicate in-flight requests and back off on failure.
    cache.insert(
        id.clone(),
        Entry {
            face: face.clone(),
            refresh_at: now + Duration::from_secs(60),
        },
    );
    let url = format!("{MC_HEAD_URL_PREFIX}{uuid}");
    tokio::spawn(async move {
        let _permit = permit;
        if let Some(image) = fetch(&url).await {
            if let Ok(mut cache) = CACHE.lock() {
                if let Some(entry) = cache.get_mut(&id) {
                    entry.face = Some(Arc::new(image));
                    entry.refresh_at = Instant::now() + Duration::from_secs(3600);
                }
            }
        }
    });
    face
}

async fn fetch(url: &str) -> Option<RgbImage> {
    let mut response = CLIENT
        .as_ref()?
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 262144 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> Option<RgbImage> {
    let mut reader =
        image::io::Reader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::io::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() != image.height() {
        return None;
    }
    Some(
        image
            .resize_exact(168, 168, imageops::FilterType::Nearest)
            .into_rgb8(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_faces_are_ignored() {
        assert!(cached("bad/uuid").is_none());
        assert!(decode(b"not a png").is_none());
        let banner = pacemanbot::render::Card {
            stage: pacemanbot::render::Stage::Tower,
            time: "7:02",
            player: "Speckner",
            items: None,
            bastionless: false,
            head: None,
        }
        .png()
        .unwrap();
        assert!(decode(&banner).is_none());
        let square = decode(include_bytes!("../../assets/splits/end.png")).unwrap();
        assert_eq!(square.dimensions(), (168, 168));
    }
}
