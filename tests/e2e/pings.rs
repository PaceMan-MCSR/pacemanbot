//! Which roles a split pings, and which paces and finishes a guild gets.

use serde_json::Value;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    World,
};
use crate::util::{
    at, by, components, final_card, next_pace, pace, pinged, role_ids, streamed, NO_ROLES,
    SHOWN_NAME, V2,
};

fn fortress() -> Value {
    pace("02-fortress.json")
}

fn finish(igt: u64) -> Value {
    at(pace("06-completion.json"), igt)
}

/// The button on a final card.
fn button(card: &Value) -> Value {
    components(&card["components"])
        .into_iter()
        .find(|c| c["type"] == 2)
        .expect("button")
}

#[tokio::test(flavor = "multi_thread")]
async fn public_guild_pings_roles_strictly_faster_than_the_split() {
    let world = World::start(GuildSpec::public().roles(&[
        "*115F1:0",
        "*115F0:2",
        "*115FPB",
        "*115F1:0+RuNNer",
        "*115F1:0+other",
    ]))
    .await;
    let mut posted = 0;

    // M02 and M08: 0:59 beats *115F1:0 but not *115F0:2. PB roles never ping
    // in a public guild, and runner roles only for their runner.
    world.paceman.send(&streamed(at(fortress(), 59_000)));
    posted += 1;
    let message = next_pace(&world, posted, "M02 0:59").await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with(&format!("🔴 0:59 - Enter Fortress {SHOWN_NAME}\n-# ")),
        "M02: {}",
        message["content"]
    );
    assert_eq!(pinged(&message), role_ids(&world, &["*115F1:0"]), "M02/M08");

    // M02 and M05: at 1:00 no role is faster, so nothing is posted.
    let skips = world.log_count(NO_ROLES);
    world.paceman.send(&streamed(at(fortress(), 60_000)));
    world
        .wait_for_log("Skipping split: 'Enter Fortress' because there are no roles to ping in guild name: PaceMan E2E.", skips + 1)
        .await;

    // M03: 19 999 ms counts as 0:19, which beats *115F0:2.
    world.paceman.send(&streamed(at(fortress(), 19_999)));
    posted += 1;
    let message = next_pace(&world, posted, "M03 0:19.999").await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with(&format!("🔴 0:19 - Enter Fortress {SHOWN_NAME}\n-# ")),
        "M03: {}",
        message["content"]
    );
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F1:0", "*115F0:2"]),
        "M03"
    );

    // G12: a runner role pings only its runner, whatever the name's case.
    world
        .paceman
        .send(&streamed(by(at(fortress(), 20_000), "runner")));
    posted += 1;
    let message = next_pace(&world, posted, "G12 runner at 0:20").await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with("🔴 0:20 - Enter Fortress runner\n-# "),
        "G12: {}",
        message["content"]
    );
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F1:0", "*115F1:0+RuNNer"]),
        "G12"
    );

    // G12: at 1:00 the runner role is not faster either.
    let skips = world.log_count(NO_ROLES);
    world
        .paceman
        .send(&streamed(by(at(fortress(), 60_000), "runner")));
    world.wait_for_log(NO_ROLES, skips + 1).await;

    // P02: public guilds get finishes under 15 minutes only.
    world.paceman.send(&streamed(finish(900_000)));
    world.paceman.send(&streamed(finish(899_000)));
    posted += 1;
    let message = next_pace(&world, posted, "P02 15:00 then 14:59").await;
    assert_ne!(message["flags"].as_u64().unwrap() & V2, 0, "P02 final card");
    let gallery = components(&message["components"])
        .into_iter()
        .find(|c| c["type"] == 12)
        .expect("media gallery");
    assert_eq!(
        gallery["items"][0]["description"], "e2e_runner. Finish in 14 minutes 59 seconds.",
        "P02: the posted finish is the 14:59 one"
    );
    world
        .wait_for_log(
            "Skipping guild name: PaceMan E2E because it is not a sub 15 completion and the guild is public.",
            1,
        )
        .await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), posted);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_follows_its_runner_list() {
    // I09: spaces, blank lines and the fence are ignored; a 6th value is the
    // finish limit. N05: names match case-insensitively.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115FPB", "*115F5:0"])
            .runner_names(
            "```\n\n  E2E_Runner : 10 / 1 / 10 / 10 / 10 / 2  \n\nslow_runner:10/10/10/10/10\n```",
        ),
    )
    .await;
    let mut posted = 0;

    // N04: an unlisted runner is skipped even when live.
    world.paceman.send(&streamed(by(fortress(), "stranger")));
    world
        .wait_for_log(
            "Skipping guild because player name: stranger is not in the runners channel for guild name: PaceMan E2E",
            1,
        )
        .await;

    // M07: the PB role pings while the split's minutes are below the PB
    // minutes (1), ignoring seconds.
    for (case, igt, roles) in [
        ("M07 0:59", 59_000, vec!["*115F5:0", "*115FPB"]),
        ("M07 1:00", 60_000, vec!["*115F5:0"]),
        ("M07 1:59", 119_000, vec!["*115F5:0"]),
    ] {
        world.paceman.send(&at(fortress(), igt));
        posted += 1;
        let message = next_pace(&world, posted, case).await;
        assert_eq!(pinged(&message), role_ids(&world, &roles), "{case}");
        let shown = format!(
            "⚪ {}:{:02} - Enter Fortress {SHOWN_NAME}\n",
            igt / 60_000,
            igt / 1000 % 60
        );
        assert!(
            message["content"].as_str().unwrap().starts_with(&shown),
            "{case}: {}",
            message["content"]
        );
    }

    // N06: a listed runner who is live gets the live indicator and a Watch
    // Live button.
    world.paceman.send(&streamed(fortress()));
    posted += 1;
    let message = next_pace(&world, posted, "N06 live").await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with(&format!("🔴 0:20 - Enter Fortress {SHOWN_NAME}\n")),
        "N06: {}",
        message["content"]
    );
    let card = final_card(&world, posted).await;
    let live = button(&card);
    assert_eq!(live["label"], "Watch Live", "N06");
    assert_eq!(live["url"], "https://twitch.tv/e2e_runner", "N06");

    // P04: the finish limit is 2 minutes, so 2:00 is skipped and 1:59 posted.
    world.paceman.send(&finish(120_000));
    world.paceman.send(&finish(119_000));
    posted += 1;
    let message = next_pace(&world, posted, "P04 2:00 then 1:59").await;
    let gallery = components(&message["components"])
        .into_iter()
        .find(|c| c["type"] == 12)
        .expect("media gallery");
    assert_eq!(
        gallery["items"][0]["description"], "e2e_runner. Finish in 1 minute 59 seconds.",
        "P04"
    );
    world
        .wait_for_log(
            "Skipping guild name: PaceMan E2E because finish time is above the defined amount.",
            1,
        )
        .await;

    // P03: without a finish limit any finish posts, even at 30:00 offline.
    world.paceman.send(&by(finish(1_800_000), "slow_runner"));
    posted += 1;
    let message = next_pace(&world, posted, "P03 30:00").await;
    assert_ne!(message["flags"].as_u64().unwrap() & V2, 0, "P03 final card");
    assert_eq!(message["content"], "", "P03");
    assert!(pinged(&message).is_empty(), "P03: finishes never ping");
    let offline = button(&message);
    assert_eq!(offline["label"], "Offline", "P03");
    assert_eq!(offline["disabled"], true, "P03");

    // P06: with no leaderboard channel, each posted finish logs a warning.
    world
        .wait_for_log(
            "Can't handle non pace event for guild name: PaceMan E2E because it is either a public server or does not have a leaderboard channel.",
            2,
        )
        .await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), posted);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG G13: the role parser stops the runner name at the first digit, so *115F1:0+e2e_runner never pings"]
async fn runner_role_for_a_name_with_digits_pings() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0+e2e_runner", "*115B1:0"])).await;
    world.paceman.send(&streamed(fortress()));
    // First Portal at 0:30 pings *115B1:0, so the bot has read the pace before.
    world.paceman.send(&streamed(pace("03-nether_exit.json")));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F1:0+e2e_runner"]),
        "the first message should ping the runner role for Enter Fortress, got {}\n{}",
        message["content"],
        world.bot.log()
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG G14: the cleanup edit keeps the last runner-specific mention in the final card"]
async fn final_card_drops_every_runner_role_mention() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0+runner"])).await;
    world.paceman.send(&streamed(by(fortress(), "runner")));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&message), role_ids(&world, &["*115F1:0+runner"]));
    let card = final_card(&world, 1).await;
    // The only text display left should be the section's link line.
    let texts: Vec<Value> = components(&card["components"])
        .into_iter()
        .filter(|c| c["type"] == 10)
        .map(|c| c["content"].clone())
        .collect();
    assert_eq!(
        texts.len(),
        1,
        "the runner mention should be removed with its text display: {texts:?}"
    );
    assert!(texts[0].as_str().unwrap().starts_with("<t:"), "{texts:?}");
    world.assert_discord_contract();
}
