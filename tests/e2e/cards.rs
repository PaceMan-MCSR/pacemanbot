//! What a posted pace looks like: the card and its final Components V2 layout,
//! and the embed used when the bot cannot upload files.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    paceman::{face_color, TEXTURE},
    World, CONFIG_LOADED,
};
use crate::util::{
    at, by, components, edited, final_card, next_pace, pace, pinged, role_ids, streamed,
    FIXTURE_TEXTURE, SHOWN_NAME, V2,
};

const WARMED_UP: &str = "Finished head warm-up for 1 active players";
/// `lastUpdated / 1000` of the Enter Fortress fixture.
const FORTRESS_TIME: u64 = 1_798_547_262;

fn fortress() -> Value {
    pace("02-fortress.json")
}

/// The embed fields of the Enter Fortress fixture; `twitch` is the second one.
fn fortress_fields(twitch: &str) -> Value {
    json!([
        {"name": "<:fortress:1321840167648100362>  0:20 - Enter Fortress", "value": "", "inline": false},
        {"name": twitch, "value": "", "inline": false},
        {"name": "Splits", "value": "[Link](https://paceman.gg/stats/run/test-id)", "inline": true},
        {"name": "Stats", "value": "[Player](https://paceman.gg/stats/player/e2e_runner/)", "inline": true},
        {"name": "Time", "value": format!("<t:{FORTRESS_TIME}:R>"), "inline": true},
    ])
}

fn gallery_description(card: &Value) -> Value {
    components(&card["components"])
        .into_iter()
        .find(|c| c["type"] == 12)
        .expect("media gallery")["items"][0]["description"]
        .clone()
}

/// Contents of the card's text displays, in order.
fn texts(card: &Value) -> Vec<String> {
    components(&card["components"])
        .into_iter()
        .filter(|c| c["type"] == 10)
        .map(|c| c["content"].as_str().unwrap().to_owned())
        .collect()
}

fn links(nickname_path: &str) -> String {
    format!(
        "<t:{FORTRESS_TIME}:R>  ·  **[Splits](<https://paceman.gg/stats/run/test-id>)**  ·  **[Stats](<https://paceman.gg/stats/player/{nickname_path}/>)**"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn uploaded_cards_have_split_textures_accents_and_framed_icons() {
    let world =
        World::start(GuildSpec::public().roles(&["*115F1:0", "*115B1:0", "*115E1:0", "*115EE1:0"]))
            .await;
    // Sample the accent and the unobstructed bottom-right texture pixel of
    // each approved card, independently of the renderer's palette.
    let stages = [
        ("02-fortress.json", [0xff, 0x78, 0x4a], [0x38, 0x18, 0x1e]),
        (
            "03-nether_exit.json",
            [0x83, 0x50, 0xb7],
            [0x38, 0x01, 0x92],
        ),
        ("04-stronghold.json", [0x52, 0xdf, 0x97], [0x4f, 0x60, 0x39]),
        ("05-end.json", [0xe3, 0x81, 0xff], [0x6f, 0x73, 0x52]),
        ("06-completion.json", [0x57, 0x57, 0x57], [0x04, 0x09, 0x13]),
    ];
    for (i, (stage, accent, background)) in stages.into_iter().enumerate() {
        let mut frame = streamed(pace(stage));
        if stage == "05-end.json" {
            // The recorded End fixture lacks the crafted pearls required for an alert.
            frame["itemData"] =
                json!({"estimatedCounts": {}, "crafted": {"minecraft:ender_pearl": 10}});
        }
        world.paceman.send(&frame);
        let message = next_pace(&world, i + 1, stage).await;
        let uploads = world.discord.uploads(message["id"].as_str().unwrap());
        assert_eq!(uploads.len(), 1, "{stage} upload");
        assert_eq!(uploads[0].filename, "pace.png");
        let png = image::load_from_memory(&uploads[0].bytes)
            .expect("pace card")
            .into_rgb8();
        assert_eq!(png.dimensions(), (1200, 240));
        assert_eq!(png[(0, 120)].0, accent, "{stage} accent");
        assert_eq!(png[(1199, 239)].0, background, "{stage} background");
        assert!(
            (14..1199).any(|x| png[(x, 239)].0 != background),
            "{stage} flat background"
        );
        assert_eq!(png[(977, 27)].0, [0x74, 0x74, 0x7d], "{stage} border");
        let fill = [0x14, 0x15, 0x1b];
        assert_eq!(png[(982, 32)].0, fill, "{stage} padding");
        assert!(
            (990..1150).any(|x| (40..200).any(|y| png[(x, y)].0 != fill)),
            "{stage} missing icon"
        );
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn final_card_layout_head_and_alt_text() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0", "*115F0:3"])).await;
    // The card uses the face warmed up at start-up.
    world.wait_for_log(WARMED_UP, 1).await;

    let mut frame = streamed(fortress());
    frame["texture"] = TEXTURE.into();
    world.paceman.send(&frame);
    let ping = next_pace(&world, 1, "fortress").await;
    let uploads = world.discord.uploads(ping["id"].as_str().unwrap());
    let png = image::load_from_memory(&uploads[0].bytes)
        .unwrap()
        .into_rgb8();
    assert_eq!(png.dimensions(), (1200, 240));
    // O06: the 8x8 face is scaled to 168x168 at (48, 36): 21 pixels per face
    // pixel, a dark border around the texture's distinct colour.
    assert_eq!(
        png.get_pixel(48 + 10, 36 + 10).0,
        [20, 40, 40],
        "O06 border"
    );
    assert_eq!(
        png.get_pixel(48 + 84, 36 + 84).0,
        face_color(TEXTURE),
        "O06 inside"
    );
    assert_eq!(
        png.get_pixel(48 + 167, 36 + 167).0,
        [20, 40, 40],
        "O06 bottom-right corner"
    );

    let card = final_card(&world, 1).await;
    // O03: alt text names the runner and spells out the time.
    assert_eq!(
        gallery_description(&card),
        "e2e_runner. Enter Fortress in 0 minutes 20 seconds.",
        "O03"
    );
    let shown = texts(&card);
    assert_eq!(
        shown.len(),
        2,
        "O05: mentions, then the link line: {shown:?}"
    );
    // O05: the mentions stay, without the summary line.
    let mut mentioned: Vec<String> = shown[0]
        .strip_prefix("-# ")
        .unwrap_or_else(|| panic!("O05: {:?}", shown[0]))
        .split(' ')
        .map(|m| m.trim_start_matches("<@&").trim_end_matches('>').to_owned())
        .collect();
    mentioned.sort();
    assert_eq!(
        mentioned,
        role_ids(&world, &["*115F1:0", "*115F0:3"]),
        "O05"
    );
    assert_eq!(
        pinged(&card),
        role_ids(&world, &["*115F1:0", "*115F0:3"]),
        "O05"
    );
    // O04: the link line.
    assert_eq!(shown[1], links("e2e_runner"), "O04");

    // O03: finishes spell out singular units.
    for (n, igt, alt) in [
        (2, 60_000, "e2e_runner. Finish in 1 minute 0 seconds."),
        (3, 61_000, "e2e_runner. Finish in 1 minute 1 second."),
    ] {
        world
            .paceman
            .send(&streamed(at(pace("06-completion.json"), igt)));
        let finish = next_pace(&world, n, alt).await;
        assert_eq!(gallery_description(&finish), alt, "O03");
    }

    // O17: the Stats link escapes the nickname as one path segment.
    world.paceman.send(&streamed(by(fortress(), "a/b c")));
    next_pace(&world, 4, "O17").await;
    let card = final_card(&world, 4).await;
    assert_eq!(texts(&card).last().unwrap(), &links("a%2Fb%20c"), "O17");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn embed_fields_icons_and_finishes() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F1:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    let loads = world.log_count(CONFIG_LOADED);
    world.wait_for_log(WARMED_UP, 1).await;
    let head = |texture: &str| format!("{}/api/us/heads/{texture}.png", world.paceman.url());
    let mut posted = 0;

    // R03 and R04: without a usable feed texture the icon is the face the bot
    // already has, from UserService at start-up. R06: no icon for a bad uuid.
    let mut uppercase = streamed(fortress());
    uppercase["texture"] = FIXTURE_TEXTURE.to_uppercase().into();
    let mut short = streamed(fortress());
    short["texture"] = "abc123".into();
    let mut missing = streamed(fortress());
    missing.as_object_mut().unwrap().remove("texture");
    let mut bad_uuid = streamed(fortress());
    bad_uuid["user"]["uuid"] = "bad".into();
    for (case, frame, icon) in [
        ("R03 uppercase texture", uppercase, Some(head(TEXTURE))),
        ("R03 short texture", short, Some(head(TEXTURE))),
        ("R04 no texture", missing, Some(head(TEXTURE))),
        ("R06 malformed uuid", bad_uuid, None),
    ] {
        world.paceman.send(&frame);
        posted += 1;
        let message = next_pace(&world, posted, case).await;
        assert_eq!(
            message["embeds"][0]["author"]["icon_url"]
                .as_str()
                .map(str::to_owned),
            icon,
            "{case}"
        );
    }

    // O08 and O09: the live embed, with the feed's texture as its icon.
    world.paceman.send(&streamed(fortress()));
    posted += 1;
    let message = next_pace(&world, posted, "O08 live").await;
    let role = world.discord.role_id("*115F1:0").unwrap();
    assert_eq!(
        message["content"],
        format!("🔴 0:20 - Enter Fortress {SHOWN_NAME}\n-# <@&{role}>"),
        "O08"
    );
    let embed = &message["embeds"][0];
    assert_eq!(embed["author"]["name"], SHOWN_NAME, "O08");
    assert_eq!(embed["author"]["icon_url"], head(FIXTURE_TEXTURE), "O09");
    assert_eq!(
        embed["fields"],
        fortress_fields("<:twitch:1321840437870198824> https://twitch.tv/e2e_runner"),
        "O08 live fields"
    );

    // O13: a finish is an embed with no content, and is never edited.
    world.paceman.send(&streamed(pace("06-completion.json")));
    posted += 1;
    let finish = next_pace(&world, posted, "O13 finish").await;
    assert_eq!(finish["content"], "", "O13");
    assert!(pinged(&finish).is_empty(), "O13");
    assert_eq!(finish["flags"].as_u64().unwrap() & V2, 0, "O13");
    assert_eq!(
        finish["embeds"][0]["fields"][0]["name"], "<:credits:1321840385814823034>  1:00 - Finish",
        "O13"
    );
    // A later pace's cleanup runs after the finish would have been edited.
    world.paceman.send(&streamed(fortress()));
    posted += 1;
    next_pace(&world, posted, "after the finish").await;
    edited(&world, PACE_CHANNEL, posted).await;
    let finish_now = &world.discord.messages(PACE_CHANNEL)[posted - 2];
    assert!(
        finish_now["edited_timestamp"].is_null(),
        "O13: the finish was edited: {finish_now:#}"
    );

    // B16, changed: the bot ignores message events, so its own posts in
    // #other-versions neither reload the config nor log anything.
    assert_eq!(world.log_count(CONFIG_LOADED), loads, "B16: no reload");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG O10: the embed author links the stream only when the runner is offline"]
async fn embed_author_links_the_stream_only_when_live() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F1:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.paceman.send(&streamed(fortress()));
    let live = next_pace(&world, 1, "live").await;
    world.paceman.send(&fortress());
    let offline = next_pace(&world, 2, "offline").await;
    // O08 offline: the second field says so. Checked here because the
    // offline embed carries the O10 author URL.
    assert_eq!(
        offline["embeds"][0]["fields"],
        fortress_fields("<:offline:1321840725448724691>  Offline"),
        "O08 offline fields"
    );
    assert_eq!(
        live["embeds"][0]["author"].get("url"),
        Some(&json!("https://twitch.tv/e2e_runner")),
        "live author: {:#}",
        live["embeds"][0]["author"]
    );
    assert_eq!(
        offline["embeds"][0]["author"].get("url"),
        None,
        "offline author: {:#}",
        offline["embeds"][0]["author"]
    );
    world.assert_discord_contract();
}
