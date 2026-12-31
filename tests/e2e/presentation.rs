//! Presentation details not exercised by the basic pace and Discord-error tests.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live,
    paceman::{card_shows_face, Endpoint, Fault, TEXTURE},
    World,
};

fn pace(name: &str) -> Value {
    live(fixture(&format!("1.16.1/{name}.json")), "e2e_runner")
}

fn field<'a>(message: &'a Value, name: &str) -> &'a Value {
    message["embeds"][0]["fields"]
        .as_array()
        .expect("embed fields")
        .iter()
        .find(|f| f["name"] == name)
        .unwrap_or_else(|| panic!("no {name:?} field in {message}"))
}

async fn cleaned(world: &World, n: usize) -> Value {
    let log = || world.report();
    eventually("the cleanup edit", Duration::from_secs(15), &log, || {
        let message = world.discord.messages(PACE_CHANNEL).get(n - 1).cloned();
        async move { message.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await
}

fn description(message: &Value) -> &str {
    message["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == 12)
        .expect("gallery")["items"][0]["description"]
        .as_str()
        .unwrap()
}

fn png(world: &World, message: &Value) -> image::RgbImage {
    let uploads = world.discord.uploads(message["id"].as_str().unwrap());
    image::load_from_memory(&uploads[0].bytes)
        .expect("uploaded PNG")
        .into_rgb8()
}

#[tokio::test(flavor = "multi_thread")]
async fn card_alt_text_and_section_describe_the_run() {
    // CARD-03, CARD-04, ITEM-02. The basic pace test checks the gallery's
    // media URL, but not its accessible description or the section text.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.paceman.send(&pace("02-bastion"));
    let card = cleaned(&world, 1).await;
    assert_eq!(description(&card), "e2e_runner. Enter Bastion in 0 minutes 20 seconds. Estimated inventory of at least 1 blaze rod and 0 ender pearls.");
    let section = card["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == 9)
        .expect("section");
    assert_eq!(section["components"][0]["content"], "<t:1798547255:R>  ·  **[Splits](<https://paceman.gg/stats/run/test-id>)**  ·  **[Stats](<https://paceman.gg/stats/player/e2e_runner/>)**");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn embed_metadata_uses_live_links_counts_and_the_head_service() {
    // EMB-02, EMB-03, ITEM-01 (embed), ITEM-02 (embed).
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0", "*B2:0"])
            .without_attach_files(),
    )
    .await;
    let mut bastion = pace("02-bastion");
    bastion["texture"] = TEXTURE.into();
    world.paceman.send(&bastion);
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        field(&message, "Stats")["value"],
        "[Player](https://paceman.gg/stats/player/e2e_runner/)"
    );
    assert_eq!(field(&message, "Time")["value"], "<t:1798547255:R>");
    assert_eq!(
        field(
            &message,
            "<:twitch:1306295796932808804> https://twitch.tv/e2e_runner"
        )["value"],
        ""
    );
    assert_eq!(
        field(&message, "Items")["value"],
        " <:blazerod:1306297336070406196> 1+ <:pearl:1306295843766403133> 0"
    );
    assert_eq!(
        message["embeds"][0]["author"]["icon_url"],
        format!("{}/api/us/heads/{TEXTURE}.png", world.paceman.url())
    );

    world.paceman.send(&pace("04-blind"));
    let blind = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(
        field(&blind, "Items")["value"],
        " <:blazerod:1306297336070406196> 6 <:pearl:1306295843766403133> 20"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_first_texture_has_no_embed_icon_and_starts_a_profile_lookup() {
    // EMB-04: use a new UUID so warm-up cannot supply a previous texture.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_attach_files(),
    )
    .await;
    world
        .paceman
        .set_fault(Endpoint::Profiles, Some(Fault::Status(503)));
    let mut payload = pace("02-bastion");
    let uuid = "11111111111111111111111111111111";
    payload["user"]["uuid"] = uuid.into();
    payload["texture"] = "ABC".into();
    world.paceman.send(&payload);
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(message["embeds"][0]["author"].get("icon_url").is_none());
    let log = || world.report();
    eventually(
        "the fallback profile lookup",
        Duration::from_secs(10),
        &log,
        || {
            let asked = world
                .paceman
                .requests_to("/api/us/profiles")
                .iter()
                .any(|r| r.query.contains(uuid));
            async move { asked.then_some(()) }
        },
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG EMB-05: B1 inverted author-url condition omits the live stream URL"]
async fn a_live_embed_author_links_to_the_stream() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_attach_files(),
    )
    .await;
    world.paceman.send(&pace("02-bastion"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        message["embeds"][0]["author"]["url"],
        "https://twitch.tv/e2e_runner"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG EMB-07: B1 invalid empty author URL blocks the offline field (EMB-06)"]
async fn an_offline_embed_has_an_offline_field_and_no_author_url() {
    // EMB-06 itself is already tested in discord_errors.rs. This covers the
    // offline field's intended representation once that shared bug is fixed.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        field(&message, "<:offline:1306296099312631858>  Offline")["value"],
        ""
    );
    assert!(message["embeds"][0]["author"].get("url").is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn bastionless_blind_has_an_explicit_embed_field() {
    // EMB-08.
    let world = World::start(GuildSpec::public().roles(&["*B2:0"]).without_attach_files()).await;
    let mut payload = pace("04-blind");
    payload["eventList"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["eventId"] != "rsg.enter_bastion");
    world.paceman.send(&payload);
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(field(&message, "Bastionless")["value"], "Yes");
    assert_eq!(field(&message, "Bastionless")["inline"], true);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn zero_rods_at_a_fortress_do_not_get_the_bastion_lower_bound() {
    // ITEM-03, ITEM-04: the captured fortress omits the blaze_rod key;
    // adding a second bastion-context hit makes it a second structure.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*FS2:0", "*SS2:0"])
            .without_attach_files(),
    )
    .await;
    let mut payload = pace("03-fortress");
    world.paceman.send(&payload);
    let first = world.wait_for_message(PACE_CHANNEL, 1).await;
    let expected = " <:blazerod:1306297336070406196> 0 <:pearl:1306295843766403133> 23";
    assert_eq!(field(&first, "Items")["value"], expected);
    payload["contextEventList"]
        .as_array_mut()
        .unwrap()
        .push(json!({"eventId":"rsg.loot_bastion","igt":20002,"rta":20002}));
    payload["itemData"]["estimatedCounts"]["minecraft:blaze_rod"] = 0.into();
    world.paceman.send(&payload);
    let second = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(field(&second, "Items")["value"], expected);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn card_inventory_description_uses_estimates_and_singular_units() {
    // ITEM-01 (card), ITEM-06. Send both before waiting for cleanup.
    let world = World::start(GuildSpec::public().roles(&["*B2:0"])).await;
    world.paceman.send(&pace("04-blind"));
    let mut singular = pace("04-blind");
    singular["itemData"]["estimatedCounts"] =
        json!({"minecraft:blaze_rod":1,"minecraft:ender_pearl":1});
    world.paceman.send(&singular);
    let plural = cleaned(&world, 1).await;
    let singular = cleaned(&world, 2).await;
    assert_eq!(description(&plural), "e2e_runner. First Portal in 0 minutes 40 seconds. Estimated inventory of 6 blaze rods and 20 ender pearls.");
    assert_eq!(description(&singular), "e2e_runner. First Portal in 0 minutes 40 seconds. Estimated inventory of 1 blaze rod and 1 ender pearl.");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn null_item_data_omits_card_slots_and_inventory_but_embeds_show_zero() {
    // ITEM-05: compare the exact slot-edge pixel with a populated card.
    for attach in [true, false] {
        let mut spec = GuildSpec::public().roles(&["*B2:0"]);
        if !attach {
            spec = spec.without_attach_files();
        }
        let world = World::start(spec).await;
        let mut payload = pace("04-blind");
        world.paceman.send(&payload);
        payload["itemData"] = Value::Null;
        world.paceman.send(&payload);
        if attach {
            let with_items = cleaned(&world, 1).await;
            let without_items = cleaned(&world, 2).await;
            assert_eq!(
                png(&world, &with_items).get_pixel(860, 22).0,
                [0x74, 0x74, 0x7d]
            );
            assert_eq!(
                png(&world, &without_items).get_pixel(860, 22).0,
                [0x3e, 0x02, 0x96]
            );
            assert_eq!(
                description(&without_items),
                "e2e_runner. First Portal in 0 minutes 40 seconds."
            );
        } else {
            let message = world.wait_for_message(PACE_CHANNEL, 2).await;
            assert_eq!(
                field(&message, "Items")["value"],
                " <:blazerod:1306297336070406196> 0 <:pearl:1306295843766403133> 0"
            );
        }
        world.assert_discord_contract();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uncached_runner_still_gets_a_card_without_a_face() {
    // CARD-08: no warm-up face, no usable feed texture, failing UserService.
    let world = World::build(GuildSpec::public().roles(&["*SS2:0"]))
        .setup(|_, paceman| {
            for endpoint in [Endpoint::LiveRuns, Endpoint::Profiles, Endpoint::Heads] {
                paceman.set_fault(endpoint, Some(Fault::Status(503)));
            }
        })
        .start()
        .await;
    let mut payload = pace("02-bastion");
    payload["user"]["uuid"] = "22222222222222222222222222222222".into();
    payload["texture"] = Value::Null;
    world.paceman.send(&payload);
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    let uploads = world.discord.uploads(message["id"].as_str().unwrap());
    assert!(!card_shows_face(&uploads[0].bytes, TEXTURE));
    let card = png(&world, &message);
    assert_eq!(card.get_pixel(48, 36).0, [0x27, 0x22, 0x1c]);
    assert!(
        (48..216).any(|x| (50..110).any(|y| card.get_pixel(x, y).0 == [255; 3])),
        "time text occupies the column a cached face would otherwise use"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cards_have_stage_colours_and_a_separate_bastionless_note() {
    // CARD-09: pixel assertions include all six stages and the extra note.
    let world =
        World::start(GuildSpec::public().roles(&["*FS2:0", "*SS2:0", "*B2:0", "*E2:0", "*EE2:0"]))
            .await;
    let stages = [
        ("02-bastion", [0x31, 0x2c, 0x36], [0xf5, 0xa6, 0x2d]),
        ("03-fortress", [0x38, 0x18, 0x1e], [0xff, 0x78, 0x4a]),
        ("04-blind", [0x38, 0x01, 0x92], [0x83, 0x50, 0xb7]),
        ("05-stronghold", [0x4f, 0x60, 0x39], [0x52, 0xdf, 0x97]),
        ("06-end", [0x6f, 0x73, 0x52], [0xe3, 0x81, 0xff]),
        ("07-completion", [0x04, 0x09, 0x13], [0x57, 0x57, 0x57]),
    ];
    for (n, (name, background, accent)) in stages.iter().enumerate() {
        world.paceman.send(&pace(name));
        let message = world.wait_for_message(PACE_CHANNEL, n + 1).await;
        let card = png(&world, &message);
        assert_eq!(card.get_pixel(0, 120).0, *accent, "{name} accent");
        assert_eq!(
            card.get_pixel(1199, 239).0,
            *background,
            "{name} background"
        );
    }
    let mut blind = pace("04-blind");
    blind["eventList"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["eventId"] != "rsg.enter_bastion");
    world.paceman.send(&blind);
    let bastionless = cleaned(&world, 7).await;
    assert!(description(&bastionless).contains(" Bastionless."));
    let card = png(&world, &bastionless);
    assert!(
        (48..830).any(|x| (170..207).any(|y| card.get_pixel(x, y).0 == [0x83, 0x50, 0xb7])),
        "accent-coloured Bastionless note below the split label"
    );
    let modern = png(&world, &world.discord.messages(PACE_CHANNEL)[2]);
    assert!(!(48..830).any(|x| (170..207).any(|y| modern.get_pixel(x, y).0 == [0x83, 0x50, 0xb7])));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn long_names_and_double_digit_times_stay_inside_the_text_column() {
    // CARD-10: max-length names and a 10-minute time, with a cached head
    // (the narrowest available text column) and both inventory slots.
    let world = World::start(GuildSpec::public().roles(&["*SS20:0"])).await;
    world
        .wait_for_log("Finished head warm-up for 1 active players", 1)
        .await;
    let mut payload = pace("02-bastion");
    payload["texture"] = TEXTURE.into();
    payload["nickname"] = "WWWWWWWWWWWWWWWW".into();
    payload["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = 601000.into();
    world.paceman.send(&payload);
    let message = cleaned(&world, 1).await;
    assert!(description(&message)
        .starts_with("WWWWWWWWWWWWWWWW. Enter Bastion in 10 minutes 1 second."));
    let uploads = world.discord.uploads(message["id"].as_str().unwrap());
    assert!(card_shows_face(&uploads[0].bytes, TEXTURE));
    let card = png(&world, &message);
    assert!(
        (500..830).any(|x| (40..110).any(|y| card.get_pixel(x, y).0 == [255; 3])),
        "the fitted runner name is visible"
    );
    // Compare the gap to the same pair of tiles on a card with a short name.
    payload["nickname"] = "Test".into();
    world.paceman.send(&payload);
    let reference = png(&world, &cleaned(&world, 2).await);
    assert!(
        (832..860).all(|x| (40..110).all(|y| card.get_pixel(x, y) == reference.get_pixel(x, y))),
        "name must not spill into the item slots"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cleanup_preserves_standard_roles_and_conditionally_removes_runner_role() {
    // CLN-03 is partial: role order is not controlled by this interface, so
    // the runner role might be last. CLN-04 separately tracks that known bug.
    // Different matching thresholds give the runner many chances to be non-last;
    // an alphabetic nickname avoids the separate B4 digit-parser bug.
    let standard = [
        "*SS1:0", "*SS2:0", "*SS3:0", "*SS4:0", "*SS5:0", "*SS6:0", "*SS7:0", "*SS8:0",
    ];
    let runner = "*SS2:0+runner";
    for attach in [true, false] {
        let mut spec = GuildSpec::public().roles(&standard).roles(&[runner]);
        if !attach {
            spec = spec.without_attach_files();
        }
        let world = World::start(spec).await;
        let mut payload = pace("02-bastion");
        payload["nickname"] = "runner".into();
        world.paceman.send(&payload);
        let initial = world.wait_for_message(PACE_CHANNEL, 1).await;
        let mentions = initial["content"]
            .as_str()
            .unwrap()
            .split_once("\n-# ")
            .unwrap()
            .1
            .split_whitespace()
            .collect::<Vec<_>>();
        let runner_mention = format!("<@&{}>", world.discord.role_id(runner).unwrap());
        let standard_mentions: Vec<_> = standard
            .iter()
            .map(|role| format!("<@&{}>", world.discord.role_id(role).unwrap()))
            .collect();
        assert_eq!(mentions.len(), standard.len() + 1);
        for mention in standard_mentions
            .iter()
            .chain(std::iter::once(&runner_mention))
        {
            assert_eq!(mentions.iter().filter(|m| **m == mention).count(), 1);
        }
        let runner_is_last = mentions.last() == Some(&runner_mention.as_str());
        let edited = cleaned(&world, 1).await;
        let remaining = if attach {
            edited["components"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["type"] == 10)
                .map(|c| c["content"].as_str().unwrap())
                .collect::<String>()
        } else {
            edited["content"].as_str().unwrap().to_owned()
        };
        for mention in &standard_mentions {
            assert!(
                remaining.contains(mention),
                "standard role {mention} is retained"
            );
        }
        assert_eq!(remaining.contains(&runner_mention), runner_is_last,
            "runner role is removed when non-last; the last role is retained by the known CLN-04 bug");
        world.assert_discord_contract();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG CLN-04: B7 cleanup requires a trailing space and leaves the final runner-specific mention"]
async fn cleanup_removes_the_last_runner_mention_and_its_empty_text_display() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0+runner"])).await;
    let mut payload = pace("02-bastion");
    payload["nickname"] = "runner".into();
    world.paceman.send(&payload);
    let edited = cleaned(&world, 1).await;
    assert!(edited["mention_roles"].as_array().unwrap().is_empty());
    assert!(!edited["components"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["type"] == 10));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn finishes_have_no_cleanup_even_after_a_later_pace_is_cleaned() {
    // CLN-07: the later pace's cleanup is a positive timing control, so a
    // missing finish PATCH is checked beyond the five-second edit delay.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.paceman.send(&pace("07-completion"));
    let finish = world.wait_for_message(PACE_CHANNEL, 1).await;
    world.paceman.send(&pace("02-bastion"));
    cleaned(&world, 2).await;
    let path = format!("/messages/{}", finish["id"].as_str().unwrap());
    assert!(!world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "PATCH" && r.path.ends_with(&path)));
    assert!(world.discord.messages(PACE_CHANNEL)[0]["edited_timestamp"].is_null());
    world.assert_discord_contract();
}
