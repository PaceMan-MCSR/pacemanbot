//! The role picker from /send_message_17, clicked by a member without admin rights.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, World,
};

const EPHEMERAL: u64 = 1 << 6;
const DEFERRED_CHANNEL_MESSAGE: u64 = 5;
/// One time role per split, so /send_message fills every menu.
const PICKER_ROLES: [&str; 2] = ["*17T5:0", "*17EE9:0"];

/// Runs /send_message_17; both menus and the remove button share one message.
async fn post_picker(world: &World) -> Value {
    let token = world.discord.run_command("send_message_17", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    world.wait_for_message(PACE_CHANNEL, 1).await
}

fn id(message: &Value) -> &str {
    message["id"].as_str().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_replaces_the_members_other_roles_of_that_split() {
    // N2: the member follows tower starts under 4:30 and
    // picks 5:00 instead.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*17T4:3"])
            .member("runner_fan", &["*17T4:3", "*17EE9:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let menus = post_picker(&world).await;
    let sub_five = world.discord.role_id("*17T5:0").unwrap();

    let token = world
        .discord
        .select(&fan, id(&menus), "select_tower_start_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(reply["content"], "Roles updated");
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );
    // Other splits are untouched.
    assert_eq!(world.discord.member_roles(&fan), ["*17EE9:0", "*17T5:0"]);
    // No assert_discord_contract: serenity 0.11's Member::add_roles sends the
    // role ids of Modify Guild Member as JSON numbers, which Discord's spec
    // types as strings, and the mock records that.
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_removes_runner_roles_of_that_split() {
    // N5, confirmed as intended: runner-specific roles of the split go too.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*17T4:0", "*17T5:0+bob"])
            .member("runner_fan", &["*17T5:0+bob"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let menus = post_picker(&world).await;
    let sub_four = world.discord.role_id("*17T4:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_tower_start_role", &[&sub_four]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Roles updated"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*17T4:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_an_end_enter_role_keeps_tower_start_roles() {
    // N3: the main bot's Eye Spy/End prefix collision does not exist in 1.7.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*17T5:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let menus = post_picker(&world).await;
    let end = world.discord.role_id("*17EE9:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_end_enter_role", &[&end]);
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    assert_eq!(world.discord.member_roles(&fan), ["*17EE9:0", "*17T5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_button_drops_every_role_of_this_bot_only() {
    // N1: PB and runner roles go; another version's *115 role stays.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*17TPB", "*17T5:0+bob", "*115SS5:0"])
            .member(
                "runner_fan",
                &["*17T5:0", "*17TPB", "*17T5:0+bob", "*115SS5:0"],
            ),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let button = post_picker(&world).await;
    let token = world.discord.click(&fan, id(&button), "remove_pmb_roles");
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "PaceManBot roles removed"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*115SS5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_above_the_bot_cannot_be_given() {
    // N9: Discord refuses to let the bot grant a role above its own.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17EE9:0"])
            .roles_above_bot(&["*17T5:0"])
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let menus = post_picker(&world).await;
    let sub_five = world.discord.role_id("*17T5:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_tower_start_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle message component interaction:")
            && content.contains("Missing Permissions"),
        "{content:?}"
    );
    assert!(world.discord.member_roles(&fan).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[should_panic(expected = "pace_offline is disabled")]
async fn the_offline_button_on_a_private_pace_cannot_be_clicked() {
    // R4: the Offline badge is a disabled button; Discord's client
    // offers no click, and neither does the harness.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\ne2e_runner:10/10\n```")
            .member("runner_fan", &[]),
    )
    .await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let log = || world.report();
    let card = eventually("the final card", Duration::from_secs(15), &log, || {
        let m = world.discord.messages(PACE_CHANNEL).pop();
        async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await;
    let fan = world.discord.user_id("runner_fan");
    world.discord.click(&fan, id(&card), "pace_offline");
}
