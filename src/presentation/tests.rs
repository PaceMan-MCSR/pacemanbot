use super::*;
use crate::render::{Card, Stage};
use serde_json::{json, Value};
use serenity::http::HttpBuilder;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const LIVE: &str = "https://twitch.tv/speckner";
const SPLITS: &str = "https://paceman.gg/stats/run/fixture";

#[test]
fn profile_uses_the_unmodified_nickname() {
    assert_eq!(
        player_stats_url("Test_Runner"),
        "https://paceman.gg/stats/player/Test_Runner/"
    );
    assert_eq!(
        player_stats_url("A/B"),
        "https://paceman.gg/stats/player/A%2FB/"
    );
}

#[test]
fn offline_has_no_twitch_destination() {
    let layout = Layout::new("", SPLITS, "Speckner", 123, &sample().description());
    let row = &layout.payload("")["components"][1];
    assert_eq!(row["accessory"]["disabled"], true);
    assert_eq!(row["accessory"]["label"], "Offline");
    assert!(row["accessory"].get("url").is_none());
    assert!(row["components"][0]["content"]
        .as_str()
        .unwrap()
        .contains(SPLITS));
}

#[test]
fn no_empty_metadata_row_after_cleanup() {
    let layout = Layout::new(LIVE, SPLITS, "Speckner", 123, &sample().description());
    for content in ["", "-# "] {
        let parts = &layout.payload(content)["components"];
        assert_eq!(parts.as_array().unwrap().len(), 2);
        assert_eq!(parts[0]["type"], 12);
        assert_eq!(parts[1]["type"], 9);
    }
}

fn sample() -> Card<'static> {
    Card {
        stage: Stage::Stronghold,
        time: "7:02",
        player: "Speckner",
        items: Some(("7", "11")),
        bastionless: false,
        head: None,
    }
}

// Stand in for Discord so the actual Serenity multipart serializer and attachment
// retention logic are exercised without a token, gateway connection or outbound request.
async fn receive(server: &TcpListener, method: &str) -> Value {
    let (mut stream, _) = server.accept().await.unwrap();
    let mut buf = Vec::new();
    loop {
        assert_ne!(stream.read_buf(&mut buf).await.unwrap(), 0);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let h = String::from_utf8_lossy(&buf[..i]).to_lowercase();
            let n: usize = h
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            if buf.len() >= i + 4 + n {
                break;
            }
        }
    }
    let request = String::from_utf8_lossy(&buf);
    assert!(request.starts_with(method));
    assert!(request.contains("/channels/123/messages"));
    assert_eq!(request.contains("filename=\"pace.png\""), method == "POST");
    let raw = if method == "PATCH" {
        request.split_once("\r\n\r\n").unwrap().1
    } else {
        request
            .split("name=\"payload_json\"")
            .nth(1)
            .unwrap()
            .split("\r\n\r\n")
            .nth(1)
            .unwrap()
            .split("\r\n")
            .next()
            .unwrap()
    };
    let payload: Value = serde_json::from_str(raw).unwrap();
    let response = if method == "POST" {
        json!({"id":"456","channel_id":"123","components":[],
               "attachments":[{"id":"789","filename":"pace.png"}]})
    } else {
        assert!(request.lines().next().unwrap().contains("/messages/456 "));
        json!({"id":"456","channel_id":"123","components":payload["components"],"attachments":[]})
    }
    .to_string();
    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",response.len(),response).as_bytes()).await.unwrap();
    payload
}

#[tokio::test]
async fn create_and_cleanup_use_one_upload_and_keep_links() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = HttpBuilder::new("offline-test")
        .ratelimiter_disabled(true)
        .proxy(format!("http://{}", server.local_addr().unwrap()))
        .unwrap()
        .build();
    let task = tokio::spawn(async move {
        (
            receive(&server, "POST").await,
            receive(&server, "PATCH").await,
        )
    });
    let png = sample().png().unwrap();
    let content = "🔴 7:02 - Enter Stronghold Speckner\n-# <@&42>";
    let layout = Layout::new(LIVE, SPLITS, "Speckner", 123, &sample().description());
    let msg = layout
        .send(&http, ChannelId(123), &png, content)
        .await
        .unwrap();
    layout.cleanup(&http, &msg, "-# <@&42>").await.unwrap();
    let (create, edit) = task.await.unwrap();
    assert_eq!(create["content"], content);
    assert_eq!(create["allowed_mentions"], json!({"parse":["roles"]}));
    assert!(create.get("flags").is_none());
    assert!(create.get("components").is_none());
    assert_eq!(create["attachments"][0]["id"], 0);
    assert_eq!(
        create["attachments"][0]["description"],
        sample().description()
    );
    assert_eq!(edit["flags"], 32768);
    assert_eq!(edit.get("content"), Some(&Value::Null));
    assert_eq!(edit["allowed_mentions"], json!({"parse":[]}));
    let parts = &edit["components"];
    assert_eq!(parts[0]["content"], "-# <@&42>");
    assert_eq!(parts[1]["items"][0]["description"], "Speckner. Enter Stronghold in 7 minutes 2 seconds. Estimated inventory of 7 blaze rods and 11 ender pearls.");
    assert_eq!(
        parts[1]["items"][0]["media"]["url"],
        "attachment://pace.png"
    );
    assert_eq!(
        parts[2]["components"][0]["content"],
        format!("<t:123:R>  ·  **[Splits](<{SPLITS}>)**  ·  **[Stats](<https://paceman.gg/stats/player/Speckner/>)**")
    );
    assert_eq!(parts[2]["accessory"]["url"], LIVE);
    assert_eq!(parts[2]["accessory"]["style"], 5);
    assert_eq!(parts[2]["accessory"]["emoji"]["id"], "1306295796932808804");
    assert_eq!(edit["attachments"][0]["id"], "789");
}

#[test]
fn finish_sends_complete_card_without_cleanup() {
    let finish = Card {
        stage: Stage::Finish,
        time: "1:01",
        ..sample()
    };
    let layout = Layout::new(LIVE, SPLITS, "Speckner", 123, &finish.description());
    let create = layout.create_payload("");
    assert_eq!(create["flags"], 32768);
    assert!(create.get("content").is_none());
    assert_eq!(
        create["components"][0]["items"][0]["description"],
        finish.description()
    );
    assert_eq!(create["components"][1]["accessory"]["url"], LIVE);
    assert_eq!(
        finish.description(),
        "Speckner. Finish in 1 minute 1 second."
    );
}

#[test]
fn describe_only_visible_estimates() {
    let mut card = Card {
        stage: Stage::Bastion,
        items: Some(("1+", "1")),
        ..sample()
    };
    assert_eq!(card.description(),"Speckner. Enter Bastion in 7 minutes 2 seconds. Estimated inventory of at least 1 blaze rod and 1 ender pearl.");
    card.items = None;
    card.stage = Stage::Portal;
    card.bastionless = true;
    assert_eq!(
        card.description(),
        "Speckner. First Portal in 7 minutes 2 seconds. Bastionless."
    );
}
