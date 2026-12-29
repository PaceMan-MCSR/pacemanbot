//! Which roles a pace pings. A sub role `*17T<m>:<d>` pings when the split is
//! strictly under m minutes and d tens of seconds; PB roles ping in private
//! guilds when the split is under the runner's PB in whole minutes.

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        World,
    },
};

const NO_ROLES: &str =
    "Skipping split: 'Tower Start' because there are no roles to ping in guild name: PaceMan E2E.";

#[tokio::test(flavor = "multi_thread")]
async fn sub_roles_ping_strictly_under_their_time() {
    // "*17T0:9" is 0 minutes and 90 seconds; "*17 T 3:0" is read without
    // its spaces as 3:00.
    let world = World::start(GuildSpec::public().roles(&[
        "*17T0:1",
        "*17T0:9",
        "*17T1:0",
        "*17T2:0",
        "*17 T 3:0",
        "*17TPB",
    ]))
    .await;
    let cases: [(u64, u64, &[&str]); 2] = [
        // Q4, D12, D18; Q8: PB roles never ping in a public guild.
        (0, 59, &["*17T0:9", "*17T1:0", "*17T2:0", "*17 T 3:0"]),
        // Q4: 1:00 is not under 1:00; D12: 90 seconds only counts at 0:xx.
        (1, 0, &["*17T2:0", "*17 T 3:0"]),
    ];
    for (n, (m, s, expected)) in cases.into_iter().enumerate() {
        world.paceman.send(&live_pace(TOWER, ms(m, s), "runner"));
        let ping = world.wait_for_message(PACE_CHANNEL, n + 1).await;
        assert_eq!(pinged(&ping), ids(&world, expected), "{m}:{s:02}");
    }
    // Q5, D18: nothing is under 3:00, so nothing is posted.
    world.paceman.send(&live_pace(TOWER, ms(3, 0), "runner"));
    world.wait_for_log(NO_ROLES, 1).await;
    flush_feed(&world).await;
    assert_posts(&world, 2, "Q5");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn pb_roles_compare_whole_minutes_of_each_split() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17TPB", "*17EEPB"])
            .runner_names("```\ne2e_runner:10/1\nzero:0/0\n```"),
    )
    .await;
    // Q7: 10:30 is not under a 10 minute PB; nothing is under a PB of 0.
    world
        .paceman
        .send(&pace(TOWER, ms(10, 30), "e2e_runner", None));
    world.paceman.send(&pace(TOWER, ms(0, 10), "zero", None));
    // Q9: the end PB (1) is used for end enter, so 0:20 pings *17EEPB.
    world
        .paceman
        .send(&pace(END, ms(0, 20), "e2e_runner", None));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17EEPB"]), "Q9");
    assert!(
        ping["content"]
            .as_str()
            .unwrap()
            .starts_with("⚪ 0:20 - Enter End e2eˍrunner\n"),
        "{ping}"
    );
    world.wait_for_log(NO_ROLES, 2).await;
    assert_posts(&world, 1, "Q7");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG Q10: in-game minutes >= 256 wrap in u8, so a 256:10 split pings sub-minute roles"]
async fn very_long_splits_do_not_wrap() {
    let world = World::start(GuildSpec::public().roles(&["*17T0:3"])).await;
    world.paceman.send(&live_pace(TOWER, ms(256, 10), "runner"));
    flush_feed(&world).await;
    assert_posts(&world, 0, "256:10 is not under 0:30");
    world.wait_for_log(NO_ROLES, 1).await;
    world.assert_discord_contract();
}
