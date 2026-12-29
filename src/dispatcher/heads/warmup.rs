//! Warm the active 1.7.10 roster once, without delaying dispatch.
use super::*;
use serenity::futures::{stream, StreamExt};
use std::collections::HashSet;

#[derive(serde::Deserialize)]
struct Run {
    #[serde(rename = "gameVersion")]
    version: Option<String>,
    user: Player,
}

#[derive(serde::Deserialize)]
struct Player {
    uuid: String,
}

async fn active(url: &str) -> Option<Vec<String>> {
    let bytes = download(url, "application/json").await?;
    let runs: Vec<Run> = serde_json::from_slice(&bytes).ok()?;
    let mut seen = HashSet::new();
    Some(
        runs.into_iter()
            .filter(|run| super::super::matches_version(run.version.as_deref()))
            .filter_map(|run| normalized_id(&run.user.uuid))
            .filter(|id| seen.insert(id.clone()))
            .take(CACHE_CAPACITY)
            .collect(),
    )
}

async fn warm_one(base: &str, profile: Profile, started: Instant) {
    let id = profile.id;
    let texture = profile.texture;
    if texture.as_deref().is_some_and(|t| !valid_texture(t))
        || (texture.is_none() && profile.pending)
    {
        return;
    }
    // At most two warm-up jobs compete for the four download permits.
    let Ok(_permit) = DOWNLOADS.acquire().await else {
        return;
    };
    let deadline = Instant::now() + RETRY_DELAY;
    let previous = {
        let Ok(mut cache) = CACHE.lock() else { return };
        // A split or refresh since this request began takes precedence.
        if cache
            .get(&id)
            .is_some_and(|entry| entry.refresh_at > started)
        {
            return;
        }
        let entry = reserve(&mut cache, &id, texture.clone(), deadline);
        entry.texture.clone()
    };
    apply(
        base,
        &id,
        texture.clone(),
        previous,
        deadline,
        texture,
        profile.pending,
    )
    .await;
}

pub(super) async fn warm(base: &str, url: &str) {
    let Some(ids) = active(url).await else {
        eprintln!("Could not read live runs for head warm-up");
        return;
    };
    let count = ids.len();
    let mut wanted = ids;
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        let mut retry = Vec::new();
        for batch in wanted.chunks(50) {
            let started = Instant::now();
            let Some(profiles) = lookup_many(base, batch).await else {
                eprintln!("Could not load profiles for head warm-up");
                return;
            };
            retry.extend(profiles.iter().filter(|p| p.pending).map(|p| p.id.clone()));
            stream::iter(profiles)
                .for_each_concurrent(2, |p| warm_one(base, p, started))
                .await;
        }
        if retry.is_empty() {
            break;
        }
        wanted = retry;
    }
    eprintln!("Finished head warm-up for {count} active players");
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    #[tokio::test]
    async fn warm_active_players_in_batches_and_reuse_cached_pixels() {
        let ids: Vec<_> = (1..=51).map(|n| format!("{n:032x}")).collect();
        let mut roster: Vec<_> = ids
            .iter()
            .map(|id| serde_json::json!({"gameVersion": GAME_VERSION, "user":{"uuid":id}}))
            .collect();
        roster.push(roster[0].clone());
        roster.push(serde_json::json!({"gameVersion":GAME_VERSION,"user":{"uuid":"invalid"}}));
        roster.insert(
            0,
            serde_json::json!({"gameVersion":"other","user":{"uuid":"f".repeat(32)}}),
        );
        roster.insert(0, serde_json::json!({"user":{"uuid":"e".repeat(32)}}));
        let texture = "d".repeat(64);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let url = format!("{base}/active");
        let server = async {
            let png = include_bytes!("../../../assets/splits/end.png");
            for pass in 0..2 {
                let mut responses = vec![
                    (
                        "/active".into(),
                        "application/json",
                        serde_json::to_vec(&roster).unwrap(),
                    ),
                    (
                        format!("/profiles?ids={}&live=1", ids[..50].join(",")),
                        "application/json",
                        serde_json::to_vec(&serde_json::json!([
                            {"id":"unrequested","texture":texture,"pending":false},
                            {"id":ids[0],"texture":texture,"pending":false}
                        ]))
                        .unwrap(),
                    ),
                ];
                if pass == 0 {
                    responses.push((format!("/heads/{texture}.png"), "image/png", png.to_vec()));
                }
                responses.push((
                    format!("/profiles?ids={}&live=1", ids[50]),
                    "application/json",
                    b"[]".to_vec(),
                ));
                for (route, mime, body) in responses {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut request = vec![];
                    loop {
                        let mut buf = [0; 4096];
                        let n = socket.read(&mut buf).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buf[..n]);
                        if request.ends_with(b"\r\n\r\n") {
                            break;
                        }
                    }
                    assert!(String::from_utf8_lossy(&request).starts_with(&format!("GET {route} ")));
                    let headers=format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                    socket.write_all(headers.as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                }
            }
        };
        let client = async {
            let id = &ids[0];
            warm(&base, &url).await;
            let first = face(id).unwrap();
            assert_eq!(first.dimensions(), (8, 8));
            CACHE.lock().unwrap().get_mut(id).unwrap().refresh_at = Instant::now();
            warm(&base, &url).await;
            assert!(Arc::ptr_eq(&first, &face(id).unwrap()));
            // A delayed roster response cannot undo a newer live update.
            warm_one(
                &base,
                Profile {
                    id: id.clone(),
                    texture: None,
                    pending: false,
                },
                Instant::now(),
            )
            .await;
            assert!(face(id).is_some());
            CACHE.lock().unwrap().remove(id);
        };
        timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(server, client);
        })
        .await
        .unwrap();
    }
}
