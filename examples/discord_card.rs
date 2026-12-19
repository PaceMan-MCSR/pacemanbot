//! Explicit, mention-free channel test. Never connects to the live event stream.
use pacemanbot::{
    presentation,
    render::{Card, Stage},
};
use serenity::{http::Http, model::id::ChannelId};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Feinberg's archived 9:55 completion (stats/run/338296/). Inventory values
// are examples. Offsets in seconds use the run's real-time split differences.
const RUN: &str =
    "https://paceman.gg/stats/run/c2817cc4f3ba9841abf8479f12c892493fdd8daf7b86848407bbf6d8b3d7d2b0";
const PLAYER: &str = "Feinberg";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let one_plus = args.iter().any(|s| s == "--one-plus");
    args.retain(|s| s != "--one-plus");
    let no_estimates = args.iter().any(|s| s == "--no-estimates");
    args.retain(|s| s != "--no-estimates");
    let all = args.last().is_some_and(|s| s == "--all");
    if all {
        args.pop();
    }
    if !(2..=3).contains(&args.len())
        || args[0] != "--send-to"
        || (one_plus && (all || no_estimates))
    {
        return Err(
            "Usage: discord_card --send-to TEST_CHANNEL_ID [existing-face.png] [--one-plus | --all [--no-estimates]]".into(),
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
        (Stage::Bastion, "2:28", Some(("0", "4")), 469),
        (Stage::Fortress, "4:39", Some(("2", "16")), 334),
        (Stage::Portal, "5:41", Some(("7", "16")), 271),
        (Stage::Stronghold, "6:47", Some(("7", "11")), 193),
        (Stage::End, "7:09", Some(("7", "8")), 168),
        (Stage::Finish, "9:55", None, 0),
    ];
    let http = Http::new(&token);
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let rod_sample = [(Stage::Bastion, "2:28", Some(("1+", "4")), 0)];
    let selected = if one_plus {
        &rod_sample[..]
    } else if all {
        &samples[..]
    } else {
        &samples[3..4]
    };
    for &(stage, time, items, age) in selected {
        let bytes = Card {
            stage,
            time,
            player: PLAYER,
            items: if no_estimates { None } else { items },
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
        let expected=format!("<t:{timestamp}:R>  ·  **[Splits](<{RUN}>)**  ·  **[Stats](<https://paceman.gg/stats/player/Feinberg/>)**");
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
