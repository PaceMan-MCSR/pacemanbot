//! `/setup_pings_115`: roles that ping one member for one runner's splits.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, GUILD_ID, OWNER_ID},
    string_option, subcommand, World,
};
use crate::util::{command, command_error, options, pace_roles, request_count};

fn pings(action: &str, ign: &str, split: &str, time: Option<i64>) -> Value {
    let mut pairs = vec![
        ("action", json!(action)),
        ("ign", json!(ign)),
        ("split", json!(split)),
    ];
    if let Some(time) = time {
        pairs.push(("time", json!(time)));
    }
    options(&pairs)
}

fn added(ign: &str, split: &str, time: i64) -> String {
    format!("Added/Updated pings for runner with ign: '{ign}' for split: '{split}' with time: '{time}m'")
}

fn role_posts(world: &World) -> usize {
    request_count(world, "POST", &format!("/api/v10/guilds/{GUILD_ID}/roles"))
}

fn member_role(world: &World, method: &str, role: &str) -> usize {
    let id = world.discord.role_id(role).unwrap();
    request_count(
        world,
        method,
        &format!("/api/v10/guilds/{GUILD_ID}/members/{OWNER_ID}/roles/{id}"),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_pings_adds_updates_and_removes_runner_roles() {
    let world = World::start(GuildSpec::public()).await;

    // G10: nothing to remove yet.
    let reply = command(
        &world,
        "setup_pings_115",
        pings("remove", "runner", "F", None),
    )
    .await;
    assert_eq!(
        reply,
        command_error("failed to setup pings: get role name for 'remove' action."),
        "G10"
    );
    // G04 and G05: add_or_update needs a time above 0.
    for (case, time) in [("G04 no time", None), ("G05 time 0", Some(0))] {
        let reply = command(
            &world,
            "setup_pings_115",
            pings("add_or_update", "runner", "F", time),
        )
        .await;
        assert_eq!(
            reply,
            command_error(
                "failed to setup pings: Parameter 'time' is undefined for 'add_or_update'."
            ),
            "{case}"
        );
    }
    assert!(pace_roles(&world).is_empty(), "G04/G05/G10 create nothing");

    // G01: creates the runner role and gives it to the member who asked.
    let reply = command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "F", Some(5)),
    )
    .await;
    assert_eq!(reply, added("runner", "Enter Fortress", 5), "G01");
    assert_eq!(pace_roles(&world), ["*115F5:0+runner"], "G01");
    assert_eq!(member_role(&world, "PUT", "*115F5:0+runner"), 1, "G01");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115F5:0+runner", "Admin"],
        "G01"
    );

    // G03: the same ping again reuses the role.
    let posts = role_posts(&world);
    let reply = command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "F", Some(5)),
    )
    .await;
    assert_eq!(reply, added("runner", "Enter Fortress", 5), "G03");
    assert_eq!(role_posts(&world), posts, "G03: no second create");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115F5:0+runner", "Admin"],
        "G03"
    );

    // G09: remove takes the role from the member and deletes it from the
    // guild, for every member who followed it.
    let reply = command(
        &world,
        "setup_pings_115",
        pings("remove", "runner", "F", None),
    )
    .await;
    assert_eq!(
        reply, "Removed pings for runner with ign: 'runner' for split: 'Enter Fortress'",
        "G09"
    );
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["Admin"],
        "G09 member"
    );
    assert!(pace_roles(&world).is_empty(), "G09 guild role deleted");

    // G02: an update swaps the member's role for that runner and split.
    command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "F", Some(5)),
    )
    .await;
    let reply = command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "F", Some(4)),
    )
    .await;
    assert_eq!(reply, added("runner", "Enter Fortress", 4), "G02");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115F4:0+runner", "Admin"],
        "G02"
    );
    assert_eq!(member_role(&world, "DELETE", "*115F5:0+runner"), 1, "G02");
    assert_eq!(
        pace_roles(&world),
        ["*115F4:0+runner", "*115F5:0+runner"],
        "G02: the old role stays in the guild"
    );

    // C02 and H06: a failing command replaces the reply with its error, and
    // the bot logs it.
    // The guild has no runners, so there is nothing to remove.
    let token = world.discord.run_command(
        "whitelist_115",
        subcommand("remove", vec![string_option("ign", "x")]),
    );
    let reply = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    let error = command_error(&format!(
        "failed to remove names from in guild id: {GUILD_ID}"
    ));
    assert_eq!(reply, error, "C02/H06");
    world.wait_for_log(&format!("[ERROR] {error}"), 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG G06: a time above 255 wraps around (300 becomes 44) instead of being rejected"]
async fn setup_pings_rejects_times_above_255() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "F", Some(300)),
    )
    .await;
    assert!(
        reply.starts_with("Failed to handle application command interaction: "),
        "expected an error reply, got {reply:?}; roles: {:?}",
        pace_roles(&world)
    );
    assert!(pace_roles(&world).is_empty(), "no role is created");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG G11: an Eye Spy update also removes the member's End Enter role for that runner (substring match)"]
async fn setup_pings_update_keeps_other_splits() {
    let world = World::start(GuildSpec::public()).await;
    command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "EE", Some(5)),
    )
    .await;
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115EE5:0+runner", "Admin"]
    );
    let reply = command(
        &world,
        "setup_pings_115",
        pings("add_or_update", "runner", "E", Some(4)),
    )
    .await;
    assert_eq!(reply, added("runner", "Enter Stronghold", 4));
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115E4:0+runner", "*115EE5:0+runner", "Admin"],
        "the End Enter ping should stay"
    );
    world.assert_discord_contract();
}
