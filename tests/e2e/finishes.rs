//! Finishes (rsg.credits): public guilds post sub-20 runs, private guilds
//! post listed runners under their finish limit.

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        World,
    },
};

const PUBLIC_SKIP: &str = "Skipping guild name: PaceMan E2E because it is not a sub 20 completion and the guild is public.";
const LIMIT_SKIP: &str =
    "Skipping guild name: PaceMan E2E because finish time is above the defined amount.";
const NO_LEADERBOARD: &str = "Can't handle non pace event for guild name: PaceMan E2E because it is either a public server or does not have a leaderboard channel.";

/// Whether a message is a finish card with this alt text.
fn is_finish_card(message: &serde_json::Value, alt: &str) -> bool {
    message["flags"].as_u64().unwrap() & V2 != 0
        && message["content"] == ""
        && components(&message["components"])
            .iter()
            .any(|c| c["type"] == 12 && c["items"][0]["description"] == alt)
}

#[tokio::test(flavor = "multi_thread")]
async fn public_guilds_post_only_sub_20_finishes() {
    let world = World::start(GuildSpec::public()).await;
    // U3: 19:59 is sub 20.
    world
        .paceman
        .send(&live_pace(CREDITS, ms(19, 59), "runner"));
    let posted = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        is_finish_card(&posted, "runner. Finish in 19 minutes 59 seconds."),
        "{posted}"
    );
    // U3 and U2: 20:00 and 25:00 are not.
    for (n, (m, s)) in [(20, 0), (25, 0)].into_iter().enumerate() {
        world.paceman.send(&live_pace(CREDITS, ms(m, s), "runner"));
        world.wait_for_log(PUBLIC_SKIP, n + 1).await;
    }
    flush_feed(&world).await;
    assert_posts(&world, 1, "U2 and U3");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guilds_post_finishes_under_each_runners_limit() {
    // D3: "limited" has a 15 minute finish limit; e2e_runner has none.
    let world = World::start(
        GuildSpec::public().runner_names("```\ne2e_runner:10/10\nlimited:10/10/15\n```"),
    )
    .await;
    // U4: no limit, so even an offline 45:00 is posted.
    world
        .paceman
        .send(&pace(CREDITS, ms(45, 0), "e2e_runner", None));
    let first = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        is_finish_card(&first, "e2e_runner. Finish in 45 minutes 0 seconds."),
        "U4: {first}"
    );
    // U6: without a leaderboard channel the bot says so.
    world.wait_for_log(NO_LEADERBOARD, 1).await;

    // U5: 14:59 is under 15, 15:00 is not.
    world
        .paceman
        .send(&pace(CREDITS, ms(14, 59), "limited", None));
    let second = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert!(
        is_finish_card(&second, "limited. Finish in 14 minutes 59 seconds."),
        "U5: {second}"
    );
    world
        .paceman
        .send(&pace(CREDITS, ms(15, 0), "limited", None));
    world.wait_for_log(LIMIT_SKIP, 1).await;
    flush_feed(&world).await;
    assert_posts(&world, 2, "U5");
    world.assert_discord_contract();
}
