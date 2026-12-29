//! What a posted pace looks like: the card or embed, and the cleanup edit
//! five seconds later that drops the summary line and runner-role mentions.

use serde_json::Value;

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        fixture, World, CONFIG_LOADED,
    },
};

/// `lastUpdated` of the 1.7.10 fixtures this file sends, in seconds.
const TOWER_UPDATED: u64 = 1798547268;
const STATS: &str = "https://paceman.gg/stats/player/e2e_runner/";
const TWITCH_FIELD: &str = "<:twitch:1322180525083066369> https://twitch.tv/e2e_runner";

fn field_names(message: &Value) -> Vec<String> {
    message["embeds"][0]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect()
}

fn patches(world: &World, message: &Value) -> usize {
    let id = message["id"].as_str().unwrap();
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == "PATCH" && r.path.ends_with(&format!("/messages/{id}")))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn cards_show_stats_alt_text_and_the_split() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0", "*17EE1:0"])).await;
    // S8: two paces within the five seconds before the first cleanup.
    world
        .paceman
        .send(&live_pace(TOWER, ms(0, 10), "e2e_runner"));
    world.paceman.send(&live_pace(END, ms(0, 20), "e2e_runner"));

    // R8: an end enter is a card too.
    let end = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(
        end["content"],
        format!(
            "🔴 0:20 - Enter End e2eˍrunner\n-# {}",
            mention(&world, "*17EE1:0")
        ),
        "R8"
    );
    let uploads = world.discord.uploads(end["id"].as_str().unwrap());
    assert_eq!(uploads.len(), 1, "R8");
    assert_eq!(uploads[0].filename, "pace.png", "R8");

    for (n, alt) in [
        (1, "e2e_runner. Tower Start in 0 minutes 10 seconds."),
        (2, "e2e_runner. Enter End in 0 minutes 20 seconds."),
    ] {
        let card = final_card(&world, n).await;
        let parts = components(&card["components"]);
        // R6 and R8: alt text names the runner, the stage and the time.
        let gallery = parts.iter().find(|c| c["type"] == 12).expect("gallery");
        assert_eq!(gallery["items"][0]["description"], alt, "R6");
        // R5: relative time and a stats link in the section.
        let section = parts.iter().find(|c| c["type"] == 9).expect("section");
        assert_eq!(
            section["components"][0]["content"],
            format!("<t:{TOWER_UPDATED}:R>  ·  **[Stats](<{STATS}>)**"),
            "R5"
        );
    }
    // S8: each pace got its own single cleanup edit.
    let messages = world.discord.messages(PACE_CHANNEL);
    for m in &messages {
        assert_eq!(patches(&world, m), 1, "S8: {}", m["id"]);
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn embeds_show_the_head_icon_and_finishes_are_never_edited() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0", "*17EE1:0"])
            .without_attach_files(),
    )
    .await;
    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
        "e2e_runner",
    ));
    // R10: the author icon is the feed texture's head on UserService.
    let tower = world.wait_for_message(PACE_CHANNEL, 1).await;
    let texture = fixture("1.7.10/01-tower_start.json")["texture"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        tower["embeds"][0]["author"]["icon_url"],
        format!("{}/api/us/heads/{texture}.png", world.paceman.url()),
        "R10"
    );

    // R15: a finish is one embed with no content.
    world
        .paceman
        .send(&live_pace(CREDITS, ms(0, 30), "e2e_runner"));
    let finish = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(finish["content"], "", "R15");
    assert!(world
        .discord
        .uploads(finish["id"].as_str().unwrap())
        .is_empty());
    assert_eq!(
        field_names(&finish),
        [
            "<:credits:1322180477582446604>  0:30 - Finish",
            TWITCH_FIELD,
            "Stats",
            "Time"
        ],
        "R15"
    );
    let fields = &finish["embeds"][0]["fields"];
    assert_eq!(fields[2]["value"], format!("[Player]({STATS})"));
    assert_eq!(fields[3]["value"], format!("<t:{TOWER_UPDATED}:R>"));
    // A pace sent after the finish has had its cleanup edit, so the finish
    // would have had one by now.
    world.paceman.send(&live_pace(END, ms(0, 20), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 3).await;
    edited(&world, 3).await;
    edited(&world, 1).await;
    let finish = &world.discord.messages(PACE_CHANNEL)[1];
    assert!(finish["edited_timestamp"].is_null(), "R15: never edited");
    assert_eq!(patches(&world, finish), 0, "R15");

    // C7: the bot's own posts and edits in #other-versions reload nothing.
    world
        .wait_for_log(
            "Skipping message delete because it was not sent in #pacemanbot-runner-names-17.",
            5,
        )
        .await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1, "C7");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG R11: the offline embed has an empty author url, which Discord rejects"]
async fn offline_embed_says_offline() {
    // R12, in a private guild without ATTACH_FILES.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        field_names(&message),
        [
            "<:portal:1322180371298779200>  0:10 - Tower Start",
            "<:offline:1322180578681946184>  Offline",
            "Stats",
            "Time"
        ]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG R11: the embed author links to Twitch only when there is no Twitch link"]
async fn embed_author_links_to_the_stream_when_live() {
    let public = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .without_attach_files(),
    )
    .await;
    public
        .paceman
        .send(&live_pace(TOWER, ms(0, 10), "e2e_runner"));
    let live = public.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        live["embeds"][0]["author"]["url"], "https://twitch.tv/e2e_runner",
        "(a) live"
    );
    public.assert_discord_contract();

    let private = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    private.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let offline = private.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        offline["embeds"][0]["author"].get("url").is_none(),
        "(b) offline: {offline}"
    );
    private.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cleanup_drops_runner_role_mentions_and_keeps_the_rest() {
    // S3. The bot lists mentions in an order it does not choose, and S4 keeps
    // a runner mention that comes last, so retry in a fresh process until
    // the runner mention is not last; with 31 roles that is rarely needed.
    let subs: Vec<String> = (1..=15)
        .flat_map(|m| [format!("*17T{m}:0"), format!("*17T{m}:3")])
        .collect();
    let mut roles: Vec<&str> = subs.iter().map(String::as_str).collect();
    roles.push("*17T20:0+runner");
    for attempt in 1..=3 {
        let world = World::start(GuildSpec::public().roles(&roles)).await;
        world.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
        let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
        let mut all: Vec<&str> = subs.iter().map(String::as_str).collect();
        all.push("*17T20:0+runner");
        assert_eq!(pinged(&ping), ids(&world, &all));
        let content = ping["content"].as_str().unwrap();
        let mentions = content.split_once("\n-# ").expect("mention line").1;
        let runner = mention(&world, "*17T20:0+runner");
        if mentions.ends_with(&runner) && attempt < 3 {
            continue;
        }
        let kept: Vec<&str> = mentions.split(' ').filter(|m| *m != runner).collect();
        let card = final_card(&world, 1).await;
        let texts = text_displays(&card);
        assert_eq!(
            texts[0],
            format!("-# {}", kept.join(" ")),
            "attempt {attempt}"
        );
        assert!(texts.iter().all(|t| !t.contains(&runner)), "{texts:?}");
        assert_eq!(
            pinged(&card),
            ids(&world, &subs.iter().map(String::as_str).collect::<Vec<_>>())
        );
        world.assert_discord_contract();
        return;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG S4: the cleanup keeps a runner-role mention when it is the last one"]
async fn cleanup_drops_a_last_runner_role_mention() {
    let world = World::start(GuildSpec::public().roles(&["*17T5:0+runner"])).await;
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let card = final_card(&world, 1).await;
    let runner = mention(&world, "*17T5:0+runner");
    for text in text_displays(&card) {
        assert!(!text.contains(&runner), "{text:?}");
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG S4: with only runner roles pinged, the cleanup keeps their mention"]
async fn cleanup_with_only_runner_roles_leaves_no_mentions() {
    // S5: the card has no mention line left, the embed only "-# ".
    let card = World::start(GuildSpec::public().roles(&["*17T5:0+runner"])).await;
    card.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let message = final_card(&card, 1).await;
    let texts = text_displays(&message);
    assert!(
        texts.iter().all(|t| !t.starts_with("-#")),
        "card: no mention line left: {texts:?}"
    );
    card.assert_discord_contract();

    let embed = World::start(
        GuildSpec::public()
            .roles(&["*17T5:0+runner"])
            .without_attach_files(),
    )
    .await;
    embed.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let message = edited(&embed, 1).await;
    assert_eq!(message["content"], "-# ", "embed");
    embed.assert_discord_contract();
}
