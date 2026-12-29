//! Best-effort face refresh. Dispatch never awaits a skin service.
mod disk;
mod warmup;
use super::consts::*;
use image::{
    codecs::png::PngDecoder, imageops::FilterType::Nearest, io::Limits, DynamicImage, ImageDecoder,
    RgbImage,
};
use reqwest::{header::CONTENT_TYPE, redirect::Policy, Client, StatusCode};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{Arc, LazyLock, Mutex},
    time::Instant,
};
use tokio::{sync::Semaphore, task::spawn_blocking};

// Card::png scales the original pixels with nearest-neighbor sampling.
const FACE_SIDE: u32 = 8;

pub(crate) fn start() {
    let dir = std::env::var_os("BOT_HEAD_CACHE_DIR")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ".head-cache".into());
    disk::start(&std::path::Path::new(&dir).join(GAME_VERSION));
    let url = std::env::var("BOT_ACTIVE_RUNS_URL").unwrap_or_else(|_| {
        format!("https://paceman.gg/api/ars/liveruns?gameVersion={GAME_VERSION}&liveOnly=false")
    });
    tokio::spawn(async move { warmup::warm(&BASE, &url).await });
}

struct Entry {
    texture: Option<String>,
    requested: Option<String>,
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

static BASE: LazyLock<String> = LazyLock::new(|| {
    std::env::var("USER_SERVICE_PROFILE_API")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| PROFILE_API.into())
        .trim_end_matches('/')
        .to_string()
});

fn valid_texture(value: &str) -> bool {
    (40..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn face(uuid: &str) -> Option<Arc<RgbImage>> {
    CACHE.lock().ok()?.get(&normalized_id(uuid)?)?.face.clone()
}

// A websocket texture is enough for a Discord URL even before the card PNG loads.
// With older senders, return the last good URL while looking up the profile.
pub(super) fn cached(uuid: &str, texture: Option<&str>) -> Option<String> {
    let id = normalized_id(uuid)?;
    let hint = texture.filter(|v| valid_texture(v));
    let mut cache = CACHE.lock().ok()?;
    let now = Instant::now();
    let entry = cache.get_mut(&id);
    let previous = entry.as_ref().and_then(|e| e.texture.clone());
    let url = hint
        .or(previous.as_deref())
        .map(|t| format!("{}/heads/{t}.png", *BASE));
    if let Some(e) = entry {
        if hint.is_some() && hint == previous.as_deref() {
            e.requested = previous;
            e.refresh_at = now + HEAD_LIFETIME;
            return url;
        }
        if e.refresh_at > now && (hint.is_none() || hint == e.requested.as_deref()) {
            return url;
        }
    }
    let Ok(permit) = DOWNLOADS.try_acquire() else {
        return url;
    };
    let deadline = now + RETRY_DELAY;
    let hint = hint.map(str::to_owned);
    reserve(&mut cache, &id, hint.clone(), deadline);
    tokio::spawn(async move {
        let _permit = permit;
        refresh(&BASE, &id, hint, previous, deadline).await;
    });
    url
}

fn reserve<'a>(
    cache: &'a mut HashMap<String, Entry>,
    id: &str,
    hint: Option<String>,
    deadline: Instant,
) -> &'a mut Entry {
    if cache.len() >= CACHE_CAPACITY && !cache.contains_key(id) {
        if let Some(old) = cache
            .iter()
            .min_by_key(|(_, e)| e.refresh_at)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
            disk::DIRTY.notify_one();
        }
    }
    let entry = cache.entry(id.to_owned()).or_insert_with(|| Entry {
        face: None,
        texture: None,
        requested: None,
        refresh_at: deadline,
    });
    entry.refresh_at = deadline;
    entry.requested = hint;
    entry
}

#[derive(serde::Deserialize)]
struct Profile {
    id: String,
    texture: Option<String>,
    pending: bool,
}

async fn lookup_many(base: &str, ids: &[String]) -> Option<Vec<Profile>> {
    let url = format!("{base}/profiles?ids={}&live=1", ids.join(","));
    let bytes = download(&url, "application/json").await?;
    let mut profiles: Vec<Profile> = serde_json::from_slice(&bytes).ok()?;
    let mut wanted: std::collections::HashSet<_> = ids.iter().collect();
    profiles.retain(|p| wanted.remove(&p.id));
    Some(profiles)
}

async fn refresh(
    base: &str,
    id: &str,
    hint: Option<String>,
    previous: Option<String>,
    deadline: Instant,
) {
    let (texture, pending) = match &hint {
        Some(texture) => (Some(texture.clone()), false),
        None => {
            let Some(profile) = lookup_many(base, &[id.to_owned()])
                .await
                .and_then(|mut p| p.pop())
            else {
                return;
            };
            (profile.texture, profile.pending)
        }
    };
    apply(base, id, hint, previous, deadline, texture, pending).await;
}

async fn apply(
    base: &str,
    id: &str,
    hint: Option<String>,
    previous: Option<String>,
    deadline: Instant,
    texture: Option<String>,
    pending: bool,
) {
    let face = match texture.as_deref() {
        Some(t) if !valid_texture(t) => return,
        Some(t) if texture != previous => {
            let Some(image) = fetch(&format!("{base}/heads/{t}.png")).await else {
                return;
            };
            Some(Arc::new(image))
        }
        _ => None,
    };
    if let Ok(mut cache) = CACHE.lock() {
        if let Some(entry) = cache.get_mut(id) {
            // A newer websocket texture may have arrived during this download.
            if entry.refresh_at != deadline || entry.requested != hint {
                return;
            }
            if texture != previous && (!pending || texture.is_some()) {
                entry.face = face;
                entry.texture = texture;
                disk::DIRTY.notify_one();
            }
            entry.refresh_at = Instant::now()
                + if pending {
                    std::time::Duration::from_secs(5)
                } else {
                    HEAD_LIFETIME
                };
        }
    }
}

async fn fetch(url: &str) -> Option<RgbImage> {
    let bytes = download(url, "image/png").await?;
    spawn_blocking(move || decode(&bytes)).await.ok()?
}

async fn download(url: &str, expected: &str) -> Option<Vec<u8>> {
    let mut response = CLIENT.as_ref()?.get(url).send().await.ok()?;
    let mime = response.headers().get(CONTENT_TYPE)?.to_str().ok()?;
    if !accept_response(expected, response.status(), mime, response.content_length()) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        append_chunk(&mut bytes, &chunk)?;
    }
    Some(bytes)
}

fn accept_response(expected: &str, status: StatusCode, mime: &str, length: Option<u64>) -> bool {
    status == StatusCode::OK
        && mime
            .split(';')
            .next()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case(expected))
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
            .resize_exact(FACE_SIDE, FACE_SIDE, Nearest)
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
        assert!(cached("bad/uuid", None).is_none());
    }

    #[test]
    fn require_png_response_and_limit_even_unadvertised_chunks() {
        assert!(accept_response(
            "image/png",
            StatusCode::OK,
            "image/png",
            None
        ));
        assert!(!accept_response(
            "image/png",
            StatusCode::NOT_FOUND,
            "image/png",
            None
        ));
        assert!(!accept_response(
            "image/png",
            StatusCode::OK,
            "text/html",
            None
        ));
        assert!(!accept_response(
            "image/png",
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
                texture: Some("b".repeat(64)),
                requested: None,
                face: Some(face.clone()),
                refresh_at: deadline,
            },
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbad").await.unwrap();
        };
        timeout(HEAD_TIMEOUT, async {
            tokio::join!(
                server,
                refresh(
                    &url,
                    id,
                    Some("a".repeat(64)),
                    Some("b".repeat(64)),
                    deadline
                )
            );
        })
        .await
        .unwrap();
        let saved = CACHE.lock().unwrap().remove(id).unwrap();
        assert_eq!(saved.refresh_at, deadline);
        assert!(Arc::ptr_eq(&saved.face.unwrap(), &face));
    }

    #[tokio::test]
    async fn legacy_lookup_reuses_immutable_face_and_keeps_it_while_pending() {
        let id = "1123456789abcdef0123456789abcdef";
        let texture = "a".repeat(64);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/us", listener.local_addr().unwrap());
        let profile = format!(r#"[{{"id":"{id}","texture":"{texture}","pending":false}}]"#);
        let pending = format!(r#"[{{"id":"{id}","texture":null,"pending":true}}]"#);
        let path = format!("/api/us/profiles?ids={id}&live=1");
        let png = format!("/api/us/heads/{texture}.png");
        let server = async {
            for (route, mime, body) in [
                (&path, "application/json", profile.as_bytes()),
                (&png, "image/png", FACE),
                (&path, "application/json", profile.as_bytes()),
                (&path, "application/json", pending.as_bytes()),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 1024];
                let n = stream.read(&mut request).await.unwrap();
                assert!(
                    String::from_utf8_lossy(&request[..n]).starts_with(&format!("GET {route} "))
                );
                let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                stream.write_all(headers.as_bytes()).await.unwrap();
                stream.write_all(body).await.unwrap();
            }
        };
        let client = async {
            let deadline = Instant::now();
            CACHE.lock().unwrap().insert(
                id.into(),
                Entry {
                    texture: None,
                    requested: None,
                    face: None,
                    refresh_at: deadline,
                },
            );
            refresh(&base, id, None, None, deadline).await;
            let first = face(id).unwrap();
            for _ in 0..2 {
                let deadline = CACHE.lock().unwrap()[id].refresh_at;
                refresh(&base, id, None, Some(texture.clone()), deadline).await;
                assert!(Arc::ptr_eq(&first, &face(id).unwrap()));
            }
            assert!(
                CACHE.lock().unwrap()[id].refresh_at
                    <= Instant::now() + std::time::Duration::from_secs(5)
            );
            assert!(cached(id, Some(&texture))
                .unwrap()
                .ends_with(&format!("/heads/{texture}.png")));
            CACHE.lock().unwrap().remove(id);
        };
        timeout(HEAD_TIMEOUT, async {
            tokio::join!(server, client);
        })
        .await
        .unwrap();
    }

    #[test]
    fn accepts_only_texture_hashes() {
        assert!(valid_texture(&"a".repeat(40)));
        assert!(valid_texture(&"f".repeat(64)));
        assert!(!valid_texture(&"a".repeat(65)));
        assert!(!valid_texture(&"A".repeat(64)));
        assert!(!valid_texture(&format!("../{}", "a".repeat(40))));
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
        assert_eq!(decode(FACE).unwrap().dimensions(), (FACE_SIDE, FACE_SIDE));
    }
}
