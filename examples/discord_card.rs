//! Explicit, mention-free channel test. Never connects to the live event stream.
use pacemanbot::{
    presentation,
    render::{Card, Stage},
};
use serenity::{http::Http, model::id::ChannelId};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Synthetic display fixtures, not historical runs. Only 1.15 has a run link.
const RUN: Option<&str> = Some("https://paceman.gg/stats/run/338296/");
const PLAYER: &str = "Feinberg";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let all = args.last().is_some_and(|s| s == "--all");
    if all {
        args.pop();
    }
    if !(2..=3).contains(&args.len()) || args[0] != "--send-to" {
        return Err(
            "Usage: discord_card --send-to TEST_CHANNEL_ID [existing-face.png] [--all]".into(),
        );
    }
    let channel = ChannelId(args[1].parse()?);
    if channel.0 == 0 {
        return Err("Expected a nonzero test channel ID".into());
    }
    let token = std::env::var("BOT_TOKEN")?;
    let head = args
        .get(2)
        .map(|path| image::open(path).map(|img| img.into_rgb8()))
        .transpose()?;
    let samples = [
        (Stage::Nether, "3:08", 576),
        (Stage::Fortress, "4:32", 492),
        (Stage::Portal, "7:44", 300),
        (Stage::Stronghold, "9:56", 168),
        (Stage::End, "10:40", 124),
        (Stage::Finish, "12:44", 0),
    ];
    let http = Http::new(&token);
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let selected = if all { &samples[..] } else { &samples[..1] };
    for &(stage, time, age) in selected {
        let bytes = Card {
            stage,
            time,
            player: PLAYER,
            items: None,
            bastionless: false,
            head: head.as_ref(),
        }
        .png()?;
        let timestamp = if all { now - age } else { now };
        let layout =
            presentation::Layout::new("https://twitch.tv/feinberg", RUN, PLAYER, timestamp);
        let metadata = if stage == Stage::Finish {
            String::new()
        } else {
            format!("{time} - {} {PLAYER}", stage.label())
        };
        let msg = layout.send(&http, channel, &bytes, &metadata).await?;
        println!("{} {time} posted {}", stage.label(), msg.id);
        let original = msg
            .media()
            .and_then(|m| m["attachment_id"].as_str())
            .ok_or("Missing uploaded PNG")?;
        let edited;
        let result = if stage == Stage::Finish {
            &msg
        } else {
            tokio::time::sleep(Duration::from_secs(5)).await;
            edited = layout.cleanup(&http, &msg, "").await?;
            &edited
        };
        let parts = &result.components;
        let links = RUN
            .map(|run| format!("**[Splits](<{run}>)**  ·  "))
            .unwrap_or_default();
        let expected = format!(
            "<t:{timestamp}:R>  ·  {links}**[Stats](<https://paceman.gg/stats/player/Feinberg/>)**"
        );
        if parts.len() != 2
            || parts[0]["type"] != 12
            || parts[1]["type"] != 9
            || parts[1]["accessory"]["label"] != "Watch Live"
            || parts[1]["components"][0]["content"] != expected
            || result.media().and_then(|m| m["attachment_id"].as_str()) != Some(original)
        {
            return Err("Discord did not return the expected image and controls".into());
        }
        println!("Verified {} image and controls", stage.label());
    }
    Ok(())
}
