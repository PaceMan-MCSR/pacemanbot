//! Best-effort face refresh. Dispatch never awaits a skin service.
use super::consts::*;
use image::{
    codecs::png::PngDecoder, imageops::FilterType::Nearest, io::Limits, DynamicImage, ImageDecoder,
    RgbImage,
};
use pacemanbot::render::HEAD_SIZE;
use reqwest::{header::CONTENT_TYPE, redirect::Policy, Client, StatusCode};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{Arc, LazyLock, Mutex},
    time::Instant,
};
use tokio::{sync::Semaphore, task::spawn_blocking};

struct Entry {
    face: Option<Arc<RgbImage>>,
    refresh_at: Instant,
}
static CACHE: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);
static DOWNLOADS: Semaphore = Semaphore::const_new(MAX_DOWNLOADS);
static CLIENT: LazyLock<Option<Client>> = LazyLock::new(|| {
    Client::builder()
        .timeout(HEAD_TIMEOUT)
        .redirect(Policy::none())
        .build()
        .ok()
});

fn normalized_id(uuid: &str) -> Option<String> {
    if !matches!(uuid.len(), 32 | 36) {
        return None;
    }
    if uuid.len() == 36 && ![8, 13, 18, 23].iter().all(|&i| uuid.as_bytes()[i] == b'-') {
        return None;
    }
    let id = uuid.replace('-', "");
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

pub(super) fn cached(uuid: &str) -> Option<Arc<RgbImage>> {
    let id = normalized_id(uuid)?;
    let mut cache = CACHE.lock().ok()?;
    let now = Instant::now();
    let face = cache.get(&id).and_then(|entry| entry.face.clone());
    if cache.get(&id).is_some_and(|e| e.refresh_at > now) {
        return face;
    }
    let Ok(permit) = DOWNLOADS.try_acquire() else {
        return face;
    };
    if cache.len() >= CACHE_CAPACITY && !cache.contains_key(&id) {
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
            refresh_at: now + RETRY_DELAY,
        },
    );
    let url = format!("{MC_HEAD_URL_PREFIX}{id}");
    tokio::spawn(async move {
        let _permit = permit;
        refresh(&id, &url).await;
    });
    face
}

async fn refresh(id: &str, url: &str) {
    if let Some(image) = fetch(url).await {
        if let Ok(mut cache) = CACHE.lock() {
            if let Some(entry) = cache.get_mut(id) {
                entry.face = Some(Arc::new(image));
                entry.refresh_at = Instant::now() + HEAD_LIFETIME;
            }
        }
    }
}

async fn fetch(url: &str) -> Option<RgbImage> {
    let mut response = CLIENT.as_ref()?.get(url).send().await.ok()?;
    let mime = response.headers().get(CONTENT_TYPE)?.to_str().ok()?;
    if !accept_response(response.status(), mime, response.content_length()) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        append_chunk(&mut bytes, &chunk)?;
    }
    // Hold the download permit until decoding finishes. Never block the gateway.
    spawn_blocking(move || decode(&bytes)).await.ok()?
}

fn accept_response(status: StatusCode, mime: &str, length: Option<u64>) -> bool {
    status == StatusCode::OK
        && mime
            .split(';')
            .next()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("image/png"))
        && !length.is_some_and(|n| n == 0 || n > MAX_HEAD_BYTES as u64)
}

fn append_chunk(bytes: &mut Vec<u8>, chunk: &[u8]) -> Option<()> {
    if bytes.len().checked_add(chunk.len())? > MAX_HEAD_BYTES {
        return None;
    }
    bytes.extend_from_slice(chunk);
    Some(())
}

fn decode(bytes: &[u8]) -> Option<RgbImage> {
    // Read the PNG header with the same limits as the full decoder. Reject
    // non-square faces before allocating the pixel buffer.
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_HEAD_SIDE);
    limits.max_image_height = Some(MAX_HEAD_SIDE);
    limits.max_alloc = Some(DECODE_BUDGET);
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits).ok()?;
    let (w, h) = decoder.dimensions();
    if w != h {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder).ok()?;
    Some(
        image
            .resize_exact(HEAD_SIZE, HEAD_SIZE, Nearest)
            .into_rgb8(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };
    const FACE: &[u8] = include_bytes!("../../assets/splits/end.png");

    #[test]
    fn normalize_only_valid_player_ids() {
        assert_eq!(
            normalized_id("9A8E24DF-4C85-49D6-96A6-951DA84FA5C4"),
            normalized_id("9a8e24df4c8549d696a6951da84fa5c4")
        );
        assert!(normalized_id("9a8e24df4c8549d696a6951da84fa5c4").is_some());
        assert!(normalized_id("----9a8e24df4c8549d696a6951da84fa5c4").is_none());
        assert!(cached("bad/uuid").is_none());
    }

    #[test]
    fn require_png_response_and_limit_even_unadvertised_chunks() {
        assert!(accept_response(StatusCode::OK, "image/png", None));
        assert!(!accept_response(StatusCode::NOT_FOUND, "image/png", None));
        assert!(!accept_response(StatusCode::OK, "text/html", None));
        assert!(!accept_response(
            StatusCode::OK,
            "image/png",
            Some(MAX_HEAD_BYTES as u64 + 1)
        ));
        let mut bytes = vec![0; MAX_HEAD_BYTES - 1];
        assert!(append_chunk(&mut bytes, &[0]).is_some());
        assert!(append_chunk(&mut bytes, &[0]).is_none());
        assert_eq!(bytes.len(), MAX_HEAD_BYTES);
    }

    #[tokio::test]
    async fn invalid_refresh_preserves_cached_face_and_retry_deadline() {
        let id = "0123456789abcdef0123456789abcdef";
        let face = Arc::new(decode(FACE).unwrap());
        let deadline = Instant::now() + RETRY_DELAY;
        CACHE.lock().unwrap().insert(
            id.into(),
            Entry {
                face: Some(face.clone()),
                refresh_at: deadline,
            },
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/face", listener.local_addr().unwrap());
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbad").await.unwrap();
        };
        timeout(HEAD_TIMEOUT, async {
            tokio::join!(server, refresh(id, &url));
        })
        .await
        .unwrap();
        let saved = CACHE.lock().unwrap().remove(id).unwrap();
        assert_eq!(saved.refresh_at, deadline);
        assert!(Arc::ptr_eq(&saved.face.unwrap(), &face));
    }

    #[test]
    fn decode_only_bounded_square_pngs() {
        assert!(decode(b"not a png").is_none());
        assert!(decode(&FACE[..FACE.len() / 2]).is_none());
        for (w, h) in [(16, 32), (MAX_HEAD_SIDE + 1, MAX_HEAD_SIDE + 1)] {
            let mut bytes = Cursor::new(Vec::new());
            RgbImage::new(w, h)
                .write_to(&mut bytes, ImageFormat::Png)
                .unwrap();
            assert!(decode(bytes.get_ref()).is_none());
        }
        assert_eq!(decode(FACE).unwrap().dimensions(), (HEAD_SIZE, HEAD_SIZE));
    }
}
